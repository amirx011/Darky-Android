//! Guest ALSA configuration used to bridge app audio to the Android host.
//!
//! Guest ALSA clients use the Darky PCM plugin, which streams raw 48 kHz
//! stereo S16_LE PCM into `/run/darky/audio.fifo`, reports real-time paced
//! delay plus downstream AudioTrack latency, and never blocks on FIFO
//! backpressure. On Android that path is the host binding for
//! `<files>/apps/audio.fifo`, where `DarkyAudioBridge` feeds an AudioTrack.
#![cfg_attr(not(any(test, target_os = "android")), allow(dead_code))]

use std::fs;
use std::io;
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::path::{Path, PathBuf};

pub(crate) const AUDIO_FIFO_NAME: &str = "audio.fifo";
pub(crate) const AUDIO_PLUGIN_RUNTIME_PATH: &str = "libexec/darky/libasound_module_pcm_darky.so";
pub(crate) const AUDIO_PLUGIN_ROOTFS_PATH: &str = "usr/lib/darky/libasound_module_pcm_darky.so";
pub(crate) const AUDIO_CONF_MARKER: &str = "# Darky Android audio output (managed by Darky)";

/// Managed ALSA default PCM. The `plug` layer converts arbitrary client
/// formats/rates/channels to the fixed PCM stream consumed by AudioTrack,
/// while the Darky ioplug handles non-blocking FIFO I/O and delay reporting.
pub(crate) const AUDIO_ASOUND_CONF: &str =
    include_str!("../../../packaging/android-audio/asound.conf");

/// Install the guest ALSA PCM plugin from the extracted runtime tree.
///
/// The runtime zip carries the plugin at `libexec/darky/`; the guest ALSA
/// config loads it from `/usr/lib/darky/` so the path is architecture-neutral.
pub(crate) fn install_alsa_plugin(rootfs: &Path, runtime: &Path) -> io::Result<bool> {
    let source = runtime.join(AUDIO_PLUGIN_RUNTIME_PATH);
    let content = fs::read(&source)?;
    let dest = rootfs.join(AUDIO_PLUGIN_ROOTFS_PATH);
    if let (Ok(existing), Ok(meta)) = (fs::read(&dest), fs::metadata(&dest)) {
        if existing == content && meta.permissions().mode() & 0o777 == 0o755 {
            return Ok(false);
        }
    }
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = dest.with_extension("new");
    fs::write(&tmp, &content)?;
    fs::set_permissions(&tmp, fs::Permissions::from_mode(0o755))?;
    fs::rename(&tmp, &dest)?;
    Ok(true)
}

/// Ensure the guest rootfs has the Darky ALSA config. A missing or empty file
/// and a file previously managed by Darky are (re)written; any other user
/// configuration is preserved untouched.
pub(crate) fn ensure_alsa_config(rootfs: &Path) -> io::Result<bool> {
    let path = rootfs.join("etc").join("asound.conf");
    match fs::read(&path) {
        Ok(existing) => {
            let text = String::from_utf8_lossy(&existing);
            if text == AUDIO_ASOUND_CONF {
                return Ok(false);
            }
            if !text.trim().is_empty() && !text.contains(AUDIO_CONF_MARKER) {
                return Ok(false);
            }
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
        Err(err) => return Err(err),
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(&path, AUDIO_ASOUND_CONF)?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644))?;
    Ok(true)
}

/// Create (or repair) the guest-visible audio FIFO at `<apps>/audio.fifo`.
/// The guest sees `<apps>` as `/run/darky`, matching `GUEST_AUDIO_FIFO`.
pub(crate) fn ensure_audio_fifo(apps: &Path) -> io::Result<PathBuf> {
    let path = apps.join(AUDIO_FIFO_NAME);
    if let Ok(meta) = fs::symlink_metadata(&path) {
        if meta.file_type().is_fifo() {
            let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
            return Ok(path);
        }
        fs::remove_file(&path)?;
    }
    create_fifo(&path)?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
    Ok(path)
}

#[cfg(target_os = "android")]
fn create_fifo(path: &Path) -> io::Result<()> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let cpath = CString::new(path.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "invalid FIFO path"))?;
    // SAFETY: `cpath` is a valid NUL-terminated path string for the duration
    // of the call; mkfifo only reads it and returns an int status.
    let rc = unsafe { libc::mkfifo(cpath.as_ptr(), 0o600) };
    if rc == 0 {
        Ok(())
    } else {
        let err = io::Error::last_os_error();
        if err.kind() == io::ErrorKind::AlreadyExists {
            Ok(())
        } else {
            Err(err)
        }
    }
}

#[cfg(all(test, not(target_os = "android")))]
fn create_fifo(path: &Path) -> io::Result<()> {
    let status = std::process::Command::new("mkfifo").arg(path).status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!("mkfifo exited with {status}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_rootfs(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "darky-audio-conf-{tag}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn alsa_config_routes_default_through_darky_plugin_pcm() {
        let conf = AUDIO_ASOUND_CONF;
        assert!(conf.contains(AUDIO_CONF_MARKER));
        assert!(conf.contains("pcm_type.darky"));
        assert!(conf.contains("/usr/lib/darky/libasound_module_pcm_darky.so"));
        assert!(conf.contains("pcm.darky_sink"));
        assert!(conf.contains("type darky"));
        assert!(conf.contains("pcm.darky_out"));
        assert!(conf.contains("type plug"));
        assert!(conf.contains("format S16_LE"));
        assert!(conf.contains("rate 48000"));
        assert!(conf.contains("channels 2"));
        assert!(conf.contains("pcm.!default darky_out"));
        assert!(!conf.contains("type file"));
        assert!(!conf.contains("slave.pcm \"null\""));
    }

    #[test]
    fn install_alsa_plugin_copies_runtime_binary_and_is_idempotent() {
        let rootfs = temp_rootfs("plugin-rootfs");
        let runtime = temp_rootfs("plugin-runtime");
        let source = runtime.join(AUDIO_PLUGIN_RUNTIME_PATH);
        fs::create_dir_all(source.parent().unwrap()).unwrap();
        fs::write(&source, b"\x7fELFdarky-plugin").unwrap();
        assert!(install_alsa_plugin(&rootfs, &runtime).unwrap());
        let dest = rootfs.join(AUDIO_PLUGIN_ROOTFS_PATH);
        assert_eq!(fs::read(&dest).unwrap(), b"\x7fELFdarky-plugin");
        assert_eq!(
            fs::metadata(&dest).unwrap().permissions().mode() & 0o777,
            0o755
        );
        assert!(!install_alsa_plugin(&rootfs, &runtime).unwrap());

        // Refreshing the runtime binary replaces a stale plugin in place.
        fs::write(&source, b"\x7fELFdarky-plugin-v2").unwrap();
        assert!(install_alsa_plugin(&rootfs, &runtime).unwrap());
        assert_eq!(fs::read(&dest).unwrap(), b"\x7fELFdarky-plugin-v2");

        // A runtime missing the plugin fails instead of leaving a broken config.
        fs::remove_file(&source).unwrap();
        assert_eq!(
            install_alsa_plugin(&rootfs, &runtime)
                .unwrap_err()
                .kind(),
            io::ErrorKind::NotFound
        );
        let _ = fs::remove_dir_all(&rootfs);
        let _ = fs::remove_dir_all(&runtime);
    }

    #[test]
    fn ensure_alsa_config_writes_managed_default_and_is_idempotent() {
        let rootfs = temp_rootfs("write");
        assert!(ensure_alsa_config(&rootfs).unwrap());
        let path = rootfs.join("etc/asound.conf");
        assert_eq!(fs::read_to_string(&path).unwrap(), AUDIO_ASOUND_CONF);
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o644
        );
        assert!(!ensure_alsa_config(&rootfs).unwrap());
        let _ = fs::remove_dir_all(&rootfs);
    }

    #[test]
    fn ensure_alsa_config_preserves_user_custom_config() {
        let rootfs = temp_rootfs("custom");
        let etc = rootfs.join("etc");
        fs::create_dir_all(&etc).unwrap();
        let path = etc.join("asound.conf");
        fs::write(&path, "pcm.!default my_custom_device\n").unwrap();
        assert!(!ensure_alsa_config(&rootfs).unwrap());
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "pcm.!default my_custom_device\n"
        );
        let _ = fs::remove_dir_all(&rootfs);
    }

    #[test]
    fn ensure_alsa_config_replaces_previous_darky_managed_config() {
        let rootfs = temp_rootfs("refresh");
        let etc = rootfs.join("etc");
        fs::create_dir_all(&etc).unwrap();
        fs::write(
            etc.join("asound.conf"),
            "# Darky Android audio output (managed by Darky)\nold\n",
        )
        .unwrap();
        assert!(ensure_alsa_config(&rootfs).unwrap());
        assert_eq!(
            fs::read_to_string(etc.join("asound.conf")).unwrap(),
            AUDIO_ASOUND_CONF
        );
        let _ = fs::remove_dir_all(&rootfs);
    }

    #[test]
    fn audio_fifo_is_created_repaired_and_private() {
        let dir = temp_rootfs("fifo");
        let path = ensure_audio_fifo(&dir).unwrap();
        assert_eq!(path, dir.join(AUDIO_FIFO_NAME));
        let fifo = fs::symlink_metadata(&path).unwrap();
        assert!(fifo.file_type().is_fifo(), "audio path must be a FIFO");
        assert_eq!(fifo.permissions().mode() & 0o777, 0o600);
        assert_eq!(ensure_audio_fifo(&dir).unwrap(), path);

        // A stale regular file at the path is replaced by a FIFO, otherwise
        // ALSA would write raw PCM into a regular file and fill storage.
        fs::remove_file(&path).unwrap();
        fs::write(&path, b"stale").unwrap();
        assert_eq!(ensure_audio_fifo(&dir).unwrap(), path);
        assert!(fs::symlink_metadata(&path).unwrap().file_type().is_fifo());
        let _ = fs::remove_dir_all(&dir);
    }
}
