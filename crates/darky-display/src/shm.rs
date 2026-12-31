//! Audited Unix boundary for shared-memory pools and `SCM_RIGHTS` fd passing.
//!
//! Everything that touches `mmap`, `fstat`, `recvmsg`/`sendmsg` or
//! `memfd_create` lives in this module. The compositor treats the rest of the
//! crate as safe Rust and only consumes validated slices.

use std::fs::OpenOptions as StdOpenOptions;
use std::io::{IoSlice, Read, Seek, SeekFrom, Write};
use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd, OwnedFd, RawFd};
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicU64, Ordering};

/// Hard cap on a single `wl_shm` pool mapping. Foot requests a 512 MiB pool
/// by default (mostly untouched sparse pages), so the cap matches that.
pub const MAX_SHM_BYTES: usize = 512 * 1024 * 1024;
/// Hard cap on a single buffer dimension. The compositor clamps this further
/// to the GPU's `max_texture_dimension_2d`.
pub const MAX_BUFFER_DIMENSION: u32 = 8192;
/// `wl_shm::format` values we support.
pub const FORMAT_ARGB8888: u32 = 0;
pub const FORMAT_XRGB8888: u32 = 1;

static FALLBACK_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Take ownership of a valid raw descriptor. Used by the server's client fd
/// queue to avoid scattering raw-fd cleanup.
pub fn own_fd(fd: RawFd) -> OwnedFd {
    // SAFETY: `fd` is a valid descriptor whose ownership is transferred to
    // the returned `OwnedFd`; callers never use the raw value afterwards.
    unsafe { OwnedFd::from_raw_fd(fd) }
}

/// Result of validating a `wl_shm_pool.create_buffer` request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BufferGeometry {
    pub width: u32,
    pub height: u32,
    pub stride: usize,
    pub offset: usize,
    pub format: u32,
    pub byte_len: usize,
}

/// Validate `wl_shm.create_pool` size argument.
pub fn validate_pool_size(size: i32) -> Result<usize, String> {
    if size <= 0 {
        return Err(format!("invalid shm pool size {size}"));
    }
    let size = size as usize;
    if size > MAX_SHM_BYTES {
        return Err(format!(
            "shm pool size {size} exceeds maximum {MAX_SHM_BYTES} bytes"
        ));
    }
    Ok(size)
}

/// Validate a buffer geometry against pool bounds, overflow and GPU limits.
pub fn validate_buffer(
    width: i32,
    height: i32,
    stride: i32,
    offset: i32,
    format: u32,
    pool_size: usize,
    max_dimension: u32,
) -> Result<BufferGeometry, String> {
    if !matches!(format, FORMAT_ARGB8888 | FORMAT_XRGB8888) {
        return Err(format!("unsupported wl_shm format {format}"));
    }
    if width <= 0 || height <= 0 {
        return Err(format!("invalid buffer dimensions {width}x{height}"));
    }
    let width_u = width as u32;
    let height_u = height as u32;
    let limit = max_dimension.clamp(1, MAX_BUFFER_DIMENSION);
    if width_u > limit || height_u > limit {
        return Err(format!(
            "buffer dimensions {width_u}x{height_u} exceed limit {limit}"
        ));
    }
    if pool_size == 0 || pool_size > MAX_SHM_BYTES {
        return Err(format!("invalid shm pool size {pool_size}"));
    }
    if stride <= 0 {
        return Err(format!("invalid buffer stride {stride}"));
    }
    let stride_u = stride as usize;
    if !stride_u.is_multiple_of(4) {
        return Err(format!("buffer stride {stride_u} is not 4-byte aligned"));
    }
    let min_stride = (width_u as usize)
        .checked_mul(4)
        .ok_or_else(|| "buffer stride overflow".to_string())?;
    if stride_u < min_stride {
        return Err(format!(
            "buffer stride {stride_u} is smaller than row width {min_stride}"
        ));
    }
    if offset < 0 || !(offset as usize).is_multiple_of(4) {
        return Err(format!("invalid buffer offset {offset}"));
    }
    let offset_u = offset as usize;
    let byte_len = stride_u
        .checked_mul(height_u as usize)
        .ok_or_else(|| "buffer size overflow".to_string())?;
    let end = offset_u
        .checked_add(byte_len)
        .ok_or_else(|| "buffer offset overflow".to_string())?;
    if end > pool_size {
        return Err(format!(
            "buffer range {offset_u}..{end} exceeds pool size {pool_size}"
        ));
    }
    Ok(BufferGeometry {
        width: width_u,
        height: height_u,
        stride: stride_u,
        offset: offset_u,
        format,
        byte_len,
    })
}

fn fstat_fd(fd: RawFd) -> Result<libc::stat, String> {
    // SAFETY: `stat` is a zeroed POD output buffer and `fd` is an open
    // descriptor owned by the caller for the duration of this call.
    let mut stat: libc::stat = unsafe { std::mem::zeroed() };
    // SAFETY: `fd` is a valid open descriptor and `stat` is writable.
    let rc = unsafe { libc::fstat(fd, &mut stat) };
    if rc != 0 {
        return Err(format!(
            "fstat failed: {}",
            std::io::Error::last_os_error()
        ));
    }
    Ok(stat)
}

fn verify_file_size(fd: RawFd, required: usize) -> Result<(), String> {
    let stat = fstat_fd(fd)?;
    if stat.st_size < 0 || (stat.st_size as u128) < required as u128 {
        return Err(format!(
            "shm backing fd is truncated: size {} < required {required}",
            stat.st_size
        ));
    }
    Ok(())
}

fn write_all_fd(fd: RawFd, mut data: &[u8]) -> std::io::Result<()> {
    while !data.is_empty() {
        // SAFETY: `fd` is an open writable descriptor and `data` is a valid
        // readable slice of the supplied length.
        let written = unsafe { libc::write(fd, data.as_ptr().cast(), data.len()) };
        if written < 0 {
            let err = std::io::Error::last_os_error();
            if err.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return Err(err);
        }
        if written == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::WriteZero,
                "short write to shm fd",
            ));
        }
        data = &data[written as usize..];
    }
    Ok(())
}

/// How an anonymous shared-memory fd was created.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShmFdKind {
    Memfd,
    FileBacked(PathBuf),
}

fn create_memfd(name: &str) -> Result<RawFd, String> {
    let cname = std::ffi::CString::new(name).map_err(|_| "invalid memfd name".to_string())?;
    // SAFETY: `cname` is a valid NUL-terminated C string and the flags are
    // valid for memfd_create. The returned descriptor is owned by us.
    let fd = unsafe { libc::memfd_create(cname.as_ptr(), libc::MFD_CLOEXEC) };
    if fd < 0 {
        return Err(format!(
            "memfd_create failed: {}",
            std::io::Error::last_os_error()
        ));
    }
    Ok(fd)
}

/// Create an anonymous shared-memory fd initialized with `data`.
///
/// Tries `memfd_create` first. Under some restricted `proot`/seccomp
/// configurations `memfd_create` is blocked; the documented fallback is a
/// mode-0600 file in `/dev/shm` (bound to `<tmp>/shm` by `pty.rs`) or
/// `DARKY_SHM_FALLBACK_DIR` / `/tmp`, unlinked immediately after opening.
pub fn create_shm_fd(name: &str, data: &[u8]) -> Result<(RawFd, ShmFdKind), String> {
    let len = data.len();
    if len == 0 {
        return Err("cannot create empty shm fd".to_string());
    }
    if len > MAX_SHM_BYTES {
        return Err("shm fd data exceeds cap".to_string());
    }
    if let Ok(fd) = create_memfd(name) {
        // SAFETY: `fd` is a fresh owned memfd.
        let truncated = unsafe { libc::ftruncate(fd, len as libc::off_t) };
        if truncated == 0 {
            if let Err(err) = write_all_fd(fd, data) {
                // SAFETY: `fd` is owned and not used after this close.
                unsafe { libc::close(fd) };
                return Err(format!("could not initialize memfd: {err}"));
            }
            // SAFETY: `fd` is a valid descriptor and SEEK_SET is valid.
            unsafe { libc::lseek(fd, 0, libc::SEEK_SET) };
            return Ok((fd, ShmFdKind::Memfd));
        }
        // SAFETY: `fd` is owned and not used after this close.
        unsafe { libc::close(fd) };
    }
    create_file_backed_shm(name, data)
}

fn create_file_backed_shm(name: &str, data: &[u8]) -> Result<(RawFd, ShmFdKind), String> {
    let dir = std::env::var_os("DARKY_SHM_FALLBACK_DIR")
        .map(PathBuf::from)
        .filter(|dir| dir.is_dir())
        .or_else(|| {
            let dev_shm = PathBuf::from("/dev/shm");
            dev_shm.is_dir().then_some(dev_shm)
        })
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    let sequence = FALLBACK_COUNTER.fetch_add(1, Ordering::Relaxed);
    let path = dir.join(format!(
        ".darky-{name}-{}-{sequence}.shm",
        std::process::id()
    ));
    let mut file = StdOpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)
        .map_err(|err| format!("could not create file-backed shm {}: {err}", path.display()))?;
    if let Err(err) = file
        .write_all(data)
        .and_then(|_| file.flush())
        .and_then(|_| file.seek(SeekFrom::Start(0)).map(|_| ()))
    {
        drop(file);
        let _ = std::fs::remove_file(&path);
        return Err(format!("could not initialize file-backed shm: {err}"));
    }
    let _ = std::fs::remove_file(&path);
    let fd = file.into_raw_fd();
    Ok((fd, ShmFdKind::FileBacked(dir)))
}

/// A read-only `mmap` of a validated SHM pool plus its backing descriptor.
pub struct ShmMapping {
    fd: OwnedFd,
    ptr: NonNull<u8>,
    len: usize,
}

// The mapping is only read from the dedicated compositor thread; sending the
// pointer wrapper between threads is sound because it is immutable after map.
// SAFETY: `ShmMapping` owns an immutable mapping and the backing fd.
unsafe impl Send for ShmMapping {}

impl ShmMapping {
    /// Take ownership of `fd` and map `size` bytes read-only.
    pub fn from_fd(fd: RawFd, size: usize) -> Result<Self, String> {
        // SAFETY: The caller transfers ownership of a valid descriptor (for
        // example from SCM_RIGHTS) to this mapping.
        let owned = unsafe { OwnedFd::from_raw_fd(fd) };
        Self::from_owned(owned, size)
    }

    pub fn from_owned(fd: OwnedFd, size: usize) -> Result<Self, String> {
        if size == 0 || size > MAX_SHM_BYTES {
            return Err(format!("invalid shm mapping size {size}"));
        }
        verify_file_size(fd.as_raw_fd(), size)?;
        // SAFETY: `fd` is a valid open descriptor; size is validated and
        // nonzero, and mmap returns MAP_FAILED on error.
        let raw = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                size,
                libc::PROT_READ,
                libc::MAP_SHARED,
                fd.as_raw_fd(),
                0,
            )
        };
        if raw == libc::MAP_FAILED {
            return Err(format!(
                "mmap failed: {}",
                std::io::Error::last_os_error()
            ));
        }
        let ptr = NonNull::new(raw.cast::<u8>()).ok_or_else(|| "mmap returned null".to_string())?;
        Ok(Self {
            fd,
            ptr,
            len: size,
        })
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Re-check that the backing file was not truncated since mapping.
    pub fn verify_not_truncated(&self) -> Result<(), String> {
        verify_file_size(self.fd.as_raw_fd(), self.len)
    }

    /// Borrow the mapped bytes. Callers must have validated `verify_not_truncated`
    /// before copying pixel data out; the mapping is read-only and immutable.
    fn as_slice(&self) -> &[u8] {
        // SAFETY: The mapping is valid for `self.len` bytes and lives as long
        // as `self`; it is never written through this pointer.
        unsafe { std::slice::from_raw_parts(self.ptr.as_ptr(), self.len) }
    }
}

impl Drop for ShmMapping {
    fn drop(&mut self) {
        // SAFETY: `self.ptr` and `self.len` are the exact values returned by
        // a successful mmap above and are unmapped exactly once.
        unsafe {
            libc::munmap(self.ptr.as_ptr().cast(), self.len);
        }
    }
}

/// A mapped `wl_shm_pool`.
pub struct ShmPool {
    mapping: ShmMapping,
    size: usize,
}

impl ShmPool {
    /// Create a pool from an owned fd. The fd is closed when the pool drops.
    pub fn from_fd(fd: RawFd, size: usize) -> Result<Self, String> {
        Self::from_owned_fd(own_fd(fd), size)
    }

    pub fn from_owned_fd(fd: OwnedFd, size: usize) -> Result<Self, String> {
        let mapping = ShmMapping::from_owned(fd, size)?;
        Ok(Self { mapping, size })
    }

    pub fn size(&self) -> usize {
        self.size
    }

    pub fn resize(&mut self, new_size: usize) -> Result<(), String> {
        if new_size == 0 || new_size > MAX_SHM_BYTES {
            return Err(format!("invalid shm pool resize {new_size}"));
        }
        // Check the backing file before accepting a larger logical size.
        verify_file_size(self.mapping.fd.as_raw_fd(), new_size)?;
        if new_size <= self.size {
            self.size = new_size;
            return Ok(());
        }
        // Re-map a larger view; old mapping is dropped safely.
        let fd = self
            .mapping
            .fd
            .try_clone()
            .map_err(|err| format!("could not dup shm pool fd: {err}"))?;
        let mapping = ShmMapping::from_owned(fd, new_size)?;
        self.mapping = mapping;
        self.size = new_size;
        Ok(())
    }

    /// Validate and return the pixels for a buffer inside this pool.
    pub fn buffer_pixels(&self, geom: &BufferGeometry) -> Result<&[u8], String> {
        let end = geom
            .offset
            .checked_add(geom.byte_len)
            .ok_or_else(|| "buffer offset overflow".to_string())?;
        if end > self.size {
            return Err("buffer range outside pool".to_string());
        }
        self.mapping.verify_not_truncated()?;
        Ok(&self.mapping.as_slice()[geom.offset..end])
    }
}

fn close_fds(fds: &[RawFd]) {
    for &fd in fds {
        // SAFETY: each fd was received from SCM_RIGHTS or opened here and is
        // owned by the caller until closed at this point.
        unsafe {
            libc::close(fd);
        }
    }
}

/// Write `data` into an owned descriptor (used for `wl_data_offer.receive`).
pub fn write_owned_fd(fd: &OwnedFd, data: &[u8]) -> std::io::Result<()> {
    write_all_fd(fd.as_raw_fd(), data)
}

/// Write all of `data` to a non-blocking fd, waiting at most `timeout` for
/// writability so a client that stops reading cannot pin a writer slot.
pub fn write_owned_fd_timeout(
    fd: &OwnedFd,
    data: &[u8],
    timeout: std::time::Duration,
) -> std::io::Result<()> {
    let raw = fd.as_raw_fd();
    // SAFETY: `fcntl(F_GETFL)` only queries flags on our owned descriptor.
    let flags = unsafe { libc::fcntl(raw, libc::F_GETFL) };
    if flags < 0 { return Err(std::io::Error::last_os_error()); }
    // SAFETY: `fcntl(F_SETFL)` updates status flags on the same live fd.
    if unsafe { libc::fcntl(raw, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
        return Err(std::io::Error::last_os_error());
    }
    let deadline = std::time::Instant::now() + timeout;
    let timed_out = || std::io::Error::new(
        std::io::ErrorKind::TimedOut, "timed out writing clipboard data");
    let mut written = 0usize;
    while written < data.len() {
        let chunk = &data[written..];
        // SAFETY: `raw` is a valid owned fd and `chunk` is a readable buffer.
        let n = unsafe { libc::write(raw, chunk.as_ptr().cast(), chunk.len()) };
        if n > 0 {
            written += n as usize;
            continue;
        }
        if n == 0 {
            return Err(std::io::Error::new(std::io::ErrorKind::WriteZero, "short write"));
        }
        let err = std::io::Error::last_os_error();
        if err.kind() == std::io::ErrorKind::Interrupted { continue; }
        if err.kind() != std::io::ErrorKind::WouldBlock { return Err(err); }
        let now = std::time::Instant::now();
        if now >= deadline { return Err(timed_out()); }
        let remaining = deadline.saturating_duration_since(now);
        let remaining_ms = remaining.as_millis().min(i32::MAX as u128) as i32;
        let mut pfd = libc::pollfd { fd: raw, events: libc::POLLOUT, revents: 0 };
        // SAFETY: `pfd` is one valid pollfd and `remaining_ms` is non-negative.
        let ready = unsafe { libc::poll(&mut pfd, 1, remaining_ms) };
        if ready < 0 {
            let err = std::io::Error::last_os_error();
            if err.kind() == std::io::ErrorKind::Interrupted { continue; }
            return Err(err);
        }
        if ready == 0 { return Err(timed_out()); }
        if pfd.revents & (libc::POLLERR | libc::POLLNVAL) != 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe, "clipboard target closed"));
        }
    }
    Ok(())
}

/// Receive bytes plus any `SCM_RIGHTS` file descriptors.
///
/// Returns `Ok((0, vec![]))` on orderly EOF. Any received fds are owned by the
/// caller and must be closed or transferred.
pub fn recv_with_fds(
    fd: RawFd,
    buf: &mut [u8],
    flags: i32,
) -> std::io::Result<(usize, Vec<RawFd>)> {
    // 512 bytes of control buffer is enough for well over a dozen fds.
    let mut control = [0u64; 64];
    let mut iov = libc::iovec {
        iov_base: buf.as_mut_ptr().cast(),
        iov_len: buf.len(),
    };
    // SAFETY: msghdr is a plain C struct with no invalid bit patterns.
    let mut msg: libc::msghdr = unsafe { std::mem::zeroed() };
    msg.msg_iov = &mut iov;
    msg.msg_iovlen = 1;
    msg.msg_control = control.as_mut_ptr().cast();
    msg.msg_controllen = std::mem::size_of_val(&control) as _;
    // SAFETY: all pointers in `msg` are valid for the duration of recvmsg and
    // the control buffer is writable with the advertised length.
    let n = unsafe { libc::recvmsg(fd, &mut msg, flags) };
    if n < 0 {
        return Err(std::io::Error::last_os_error());
    }
    let mut fds = Vec::new();
    // SAFETY: `msg` was initialized and filled by recvmsg; CMSG_FIRSTHDR and
    // CMSG_NXTHDR validate the control buffer bounds.
    unsafe {
        let mut cmsg = libc::CMSG_FIRSTHDR(&msg);
        while !cmsg.is_null() {
            if (*cmsg).cmsg_level == libc::SOL_SOCKET && (*cmsg).cmsg_type == libc::SCM_RIGHTS {
                let header_len = libc::CMSG_LEN(0) as usize;
                let cmsg_len = (*cmsg).cmsg_len as usize;
                if cmsg_len >= header_len {
                    let payload_len = cmsg_len - header_len;
                    let count = payload_len / std::mem::size_of::<RawFd>();
                    let data = libc::CMSG_DATA(cmsg);
                    for index in 0..count {
                        let offset = index * std::mem::size_of::<RawFd>();
                        let mut bytes = [0u8; std::mem::size_of::<RawFd>()];
                        std::ptr::copy_nonoverlapping(data.add(offset), bytes.as_mut_ptr(), bytes.len());
                        fds.push(RawFd::from_ne_bytes(bytes));
                    }
                }
            }
            cmsg = libc::CMSG_NXTHDR(&msg, cmsg);
        }
    }
    if msg.msg_flags & libc::MSG_CTRUNC != 0 {
        close_fds(&fds);
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "SCM_RIGHTS control data truncated",
        ));
    }
    if n == 0 {
        close_fds(&fds);
        return Ok((0, Vec::new()));
    }
    Ok((n as usize, fds))
}

/// Send bytes optionally attached to `fds` with `SCM_RIGHTS`.
///
/// The caller retains ownership of `fds`; on Linux the kernel duplicates the
/// descriptors into the receiving process.
pub fn send_with_fds(fd: RawFd, bytes: &[u8], fds: &[RawFd], flags: i32) -> std::io::Result<usize> {
    let mut control = [0u64; 64];
    let mut iov = libc::iovec {
        iov_base: bytes.as_ptr().cast_mut().cast(),
        iov_len: bytes.len(),
    };
    // SAFETY: msghdr is a plain C struct with no invalid bit patterns.
    let mut msg: libc::msghdr = unsafe { std::mem::zeroed() };
    msg.msg_iov = &mut iov;
    msg.msg_iovlen = 1;
    if !fds.is_empty() {
        let payload_len = std::mem::size_of_val(fds);
        // SAFETY: CMSG_SPACE is a pure size computation over the payload size.
        let space = unsafe { libc::CMSG_SPACE(payload_len as u32) as usize };
        if space > std::mem::size_of_val(&control) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "too many fds for SCM_RIGHTS control buffer",
            ));
        }
        msg.msg_control = control.as_mut_ptr().cast();
        msg.msg_controllen = space as _;
        // SAFETY: `msg.msg_control` points to a zeroed buffer large enough for
        // one SCM_RIGHTS cmsghdr and `fds.len()` descriptors.
        unsafe {
            let cmsg = libc::CMSG_FIRSTHDR(&msg);
            if cmsg.is_null() {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "could not build SCM_RIGHTS cmsg",
                ));
            }
            (*cmsg).cmsg_level = libc::SOL_SOCKET;
            (*cmsg).cmsg_type = libc::SCM_RIGHTS;
            (*cmsg).cmsg_len = libc::CMSG_LEN(payload_len as u32) as _;
            let dest = libc::CMSG_DATA(cmsg);
            for (index, &raw_fd) in fds.iter().enumerate() {
                let offset = index * std::mem::size_of::<RawFd>();
                let bytes = raw_fd.to_ne_bytes();
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), dest.add(offset), bytes.len());
            }
        }
    }
    // SAFETY: `msg` references valid iovec and control buffers for this call.
    let n = unsafe { libc::sendmsg(fd, &msg, flags) };
    if n < 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(n as usize)
    }
}

/// Read all bytes from a (possibly file-backed) descriptor into a Vec. Used by
/// tests and the keymap fd sanity helpers.
pub fn read_fd_all(fd: RawFd) -> std::io::Result<Vec<u8>> {
    let mut file = {
        // SAFETY: duplicate the descriptor so dropping `file` does not close
        // the caller's original descriptor.
        let dup = unsafe { libc::dup(fd) };
        if dup < 0 {
            return Err(std::io::Error::last_os_error());
        }
        // SAFETY: `dup` is a fresh owned descriptor returned by dup().
        unsafe { std::fs::File::from_raw_fd(dup) }
    };
    let mut out = Vec::new();
    file.read_to_end(&mut out)?;
    Ok(out)
}

/// Write `data` to a descriptor from offset 0 without changing ownership.
pub fn write_fd_all(fd: RawFd, data: &[u8]) -> std::io::Result<()> {
    // SAFETY: `fd` is a valid open descriptor owned by the caller and `data`
    // is a readable slice.
    let rc = unsafe { libc::lseek(fd, 0, libc::SEEK_SET) };
    if rc < 0 {
        return Err(std::io::Error::last_os_error());
    }
    write_all_fd(fd, data)
}

// Keep `IoSlice` imported for platforms that inspect send buffers; avoids
// dead-code lints on older libc builds.
#[allow(dead_code)]
fn _io_slice_marker(bytes: &[u8]) -> IoSlice<'_> {
    IoSlice::new(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "darky-display-{tag}-{}-{}",
            std::process::id(),
            FALLBACK_COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn pool_size_limits_are_enforced() {
        assert!(validate_pool_size(0).is_err());
        assert!(validate_pool_size(-1).is_err());
        assert_eq!(validate_pool_size(16).unwrap(), 16);
        assert!(validate_pool_size((MAX_SHM_BYTES as i32) + 1).is_err());
    }

    #[test]
    fn buffer_geometry_rejects_overflow_and_bad_formats() {
        let geom = validate_buffer(4, 4, 16, 0, FORMAT_ARGB8888, 64, 8192).unwrap();
        assert_eq!(geom.byte_len, 64);
        assert_eq!(geom.width, 4);

        // Unsupported format.
        assert!(validate_buffer(4, 4, 16, 0, 99, 64, 8192).is_err());
        // Zero / negative dimensions.
        assert!(validate_buffer(0, 4, 16, 0, FORMAT_ARGB8888, 64, 8192).is_err());
        assert!(validate_buffer(4, -1, 16, 0, FORMAT_ARGB8888, 64, 8192).is_err());
        // Too large for the GPU dimension cap.
        assert!(validate_buffer(8193, 1, 8193 * 4, 0, FORMAT_ARGB8888, MAX_SHM_BYTES, 8192).is_err());
        // Stride smaller than row, negative, or unaligned.
        assert!(validate_buffer(4, 4, 12, 0, FORMAT_ARGB8888, 64, 8192).is_err());
        assert!(validate_buffer(4, 4, -16, 0, FORMAT_ARGB8888, 64, 8192).is_err());
        assert!(validate_buffer(4, 4, 18, 0, FORMAT_ARGB8888, 64, 8192).is_err());
        // Negative/unaligned offset and out-of-pool ranges.
        assert!(validate_buffer(4, 4, 16, -4, FORMAT_ARGB8888, 64, 8192).is_err());
        assert!(validate_buffer(4, 4, 16, 2, FORMAT_ARGB8888, 64, 8192).is_err());
        assert!(validate_buffer(4, 4, 16, 4, FORMAT_ARGB8888, 64, 8192).is_err());
        // Stride * height overflow on 64-bit is still caught by pool cap.
        assert!(validate_buffer(
            1_000_000,
            1_000_000,
            i32::MAX & !3,
            0,
            FORMAT_ARGB8888,
            MAX_SHM_BYTES,
            10_000_000
        )
        .is_err());
        // Offset + byte_len overflow.
        assert!(validate_buffer(
            2,
            1,
            8,
            i32::MAX & !3,
            FORMAT_XRGB8888,
            MAX_SHM_BYTES,
            8192
        )
        .is_err());
        assert_eq!(
            validate_buffer(2, 1, 8, 0, FORMAT_XRGB8888, 8, 8192)
                .unwrap()
                .format,
            FORMAT_XRGB8888
        );
    }

    #[test]
    fn truncated_backing_file_is_rejected_before_and_after_map() {
        let dir = temp_dir("truncated");
        let path = dir.join("pool");
        std::fs::write(&path, [0u8; 32]).unwrap();
        let file = StdOpenOptions::new()
            .read(true)
            .write(true)
            .open(&path)
            .unwrap();
        let fd = file.into_raw_fd();
        assert!(ShmPool::from_fd(fd, 64).is_err());

        let file = StdOpenOptions::new()
            .read(true)
            .write(true)
            .open(&path)
            .unwrap();
        let fd = file.into_raw_fd();
        let pool = ShmPool::from_fd(fd, 32).unwrap();
        let geom = validate_buffer(2, 4, 8, 0, FORMAT_ARGB8888, 32, 8192).unwrap();
        assert!(pool.buffer_pixels(&geom).is_ok());
        // Simulate a client truncating the file after create_buffer.
        let trunc = StdOpenOptions::new().write(true).open(&path).unwrap();
        trunc.set_len(8).unwrap();
        assert!(pool.buffer_pixels(&geom).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn memfd_and_file_backed_fds_survive_scm_rights() {
        use std::os::unix::net::UnixStream;
        let dir = temp_dir("scm");
        // Exercise both the memfd path and the file-backed fallback path.
        for (data, label) in [
            (vec![1u8, 2, 3, 4, 5, 6, 7, 8], "memfd"),
            (vec![9u8, 8, 7, 6, 5, 4, 3, 2], "file"),
        ] {
            let (fd, kind) = if label == "memfd" {
                let raw = create_memfd("darky-test").unwrap();
                write_fd_all(raw, &data).unwrap();
                (raw, ShmFdKind::Memfd)
            } else {
                // Force a file-backed descriptor through the fallback helper.
                let path = dir.join("backing.shm");
                let mut file = StdOpenOptions::new()
                    .read(true)
                    .write(true)
                    .create(true)
                    .truncate(true)
                    .mode(0o600)
                    .open(&path)
                    .unwrap();
                file.write_all(&data).unwrap();
                (file.into_raw_fd(), ShmFdKind::FileBacked(dir.clone()))
            };
            let (a, b) = UnixStream::pair().unwrap();
            // SAFETY: `a` owns its raw fd for the duration of the call.
            let sent = send_with_fds(
                a.as_raw_fd(),
                b"X",
                std::slice::from_ref(&fd),
                libc::MSG_NOSIGNAL,
            )
            .unwrap();
            assert_eq!(sent, 1);
            let mut buf = [0u8; 8];
            // SAFETY: `b` owns its raw fd; `buf` is a writable buffer.
            let (n, mut fds) = recv_with_fds(b.as_raw_fd(), &mut buf, 0).unwrap();
            assert_eq!(n, 1);
            assert_eq!(buf[0], b'X');
            assert_eq!(fds.len(), 1);
            let received = fds.pop().unwrap();
            // SAFETY: `received` is an owned fd delivered by SCM_RIGHTS.
            unsafe { libc::close(fd) };
            let pool = ShmPool::from_fd(received, data.len()).unwrap();
            let geom = validate_buffer(2, 1, 8, 0, FORMAT_ARGB8888, data.len(), 8192).unwrap();
            assert_eq!(pool.buffer_pixels(&geom).unwrap(), data.as_slice());
            assert!(matches!(kind, ShmFdKind::Memfd | ShmFdKind::FileBacked(_)));
        }

        // The fallback helper itself produces a readable fd even if memfd is
        // blocked by the environment.
        let (fd, kind) = create_shm_fd("fallback", b"hello").unwrap();
        assert_eq!(read_fd_all(fd).unwrap(), b"hello");
        // SAFETY: `fd` is owned and no longer needed.
        unsafe { libc::close(fd) };
        assert!(matches!(kind, ShmFdKind::Memfd | ShmFdKind::FileBacked(_)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn file_backed_shm_starts_reading_from_offset_zero() {
        let data = b"file-backed-payload";
        let (fd, kind) = create_file_backed_shm("offset", data).unwrap();
        assert!(matches!(kind, ShmFdKind::FileBacked(_)));
        assert_eq!(read_fd_all(fd).unwrap(), data);
        // SAFETY: `fd` is owned and no longer needed.
        unsafe { libc::close(fd) };
    }

    #[test]
    fn write_owned_fd_timeout_times_out_on_unread_pipe() {
        use std::os::fd::FromRawFd;
        use std::time::{Duration, Instant};
        let mut fds = [0 as libc::c_int; 2];
        // SAFETY: `fds` is a valid two-element array for `pipe`.
        assert_eq!(unsafe { libc::pipe(fds.as_mut_ptr()) }, 0);
        // SAFETY: both descriptors are fresh and uniquely owned here.
        let read_end = unsafe { OwnedFd::from_raw_fd(fds[0]) };
        // SAFETY: `fds[1]` is the matching write end.
        let write_end = unsafe { OwnedFd::from_raw_fd(fds[1]) };
        let data = vec![0u8; 1024 * 1024];
        let started = Instant::now();
        let err = write_owned_fd_timeout(&write_end, &data, Duration::from_millis(100))
            .expect_err("unread pipe must time out");
        assert_eq!(err.kind(), std::io::ErrorKind::TimedOut);
        assert!(started.elapsed() < Duration::from_secs(2));
        drop(read_end);
    }

    #[test]
    fn pool_resize_rejects_truncation_and_grows_valid_mapping() {
        let (fd, _) = create_shm_fd("resize", &[0u8; 64]).unwrap();
        let mut pool = ShmPool::from_fd(fd, 32).unwrap();
        assert_eq!(pool.size(), 32);
        pool.resize(64).unwrap();
        assert_eq!(pool.size(), 64);
        assert!(pool.resize(MAX_SHM_BYTES + 1).is_err());
        assert!(pool.resize(0).is_err());
    }
}
