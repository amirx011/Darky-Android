//! Minimal Wayland wire codec.
//!
//! This is intentionally dependency-free: a Wayland message is an 8 byte
//! little-endian header (object id, `size << 16 | opcode`) followed by 4-byte
//! aligned arguments. File descriptors travel out-of-band through
//! `SCM_RIGHTS`; see [`crate::shm`].

/// Wayland message header length in bytes.
pub const HEADER_LEN: usize = 8;
/// The Wayland header stores the message size in 16 bits (including header).
pub const MAX_MESSAGE_BYTES: usize = 0xffff;

/// One decoded Wayland message without any ancillary file descriptors.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawMessage {
    pub object_id: u32,
    pub opcode: u16,
    pub payload: Vec<u8>,
}

/// Encode a Wayland message from an already encoded argument payload.
pub fn encode_message(object_id: u32, opcode: u16, payload: &[u8]) -> Vec<u8> {
    debug_assert_eq!(payload.len() % 4, 0);
    let size = HEADER_LEN + payload.len();
    debug_assert!(size <= MAX_MESSAGE_BYTES);
    let mut out = Vec::with_capacity(size);
    out.extend_from_slice(&object_id.to_le_bytes());
    let word = ((size as u32) << 16) | opcode as u32;
    out.extend_from_slice(&word.to_le_bytes());
    out.extend_from_slice(payload);
    out
}

/// Decode one complete message from the front of `buf`.
///
/// Returns `Ok(None)` when the buffer does not yet hold a complete message.
pub fn decode_message(buf: &[u8]) -> Result<Option<(RawMessage, usize)>, String> {
    if buf.len() < HEADER_LEN {
        return Ok(None);
    }
    let object_id = u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]);
    let word = u32::from_le_bytes([buf[4], buf[5], buf[6], buf[7]]);
    let opcode = (word & 0xffff) as u16;
    let size = (word >> 16) as usize;
    if size < HEADER_LEN || !size.is_multiple_of(4) {
        return Err(format!("invalid wayland message size {size}"));
    }
    if size > MAX_MESSAGE_BYTES {
        return Err(format!("wayland message too large: {size}"));
    }
    if buf.len() < size {
        return Ok(None);
    }
    Ok(Some((
        RawMessage {
            object_id,
            opcode,
            payload: buf[HEADER_LEN..size].to_vec(),
        },
        size,
    )))
}

/// Little-endian argument encoder.
#[derive(Clone, Debug, Default)]
pub struct ArgWriter {
    bytes: Vec<u8>,
}

impl ArgWriter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            bytes: Vec::with_capacity(capacity),
        }
    }

    pub fn u32(&mut self, value: u32) -> &mut Self {
        self.bytes.extend_from_slice(&value.to_le_bytes());
        self
    }

    pub fn i32(&mut self, value: i32) -> &mut Self {
        self.bytes.extend_from_slice(&value.to_le_bytes());
        self
    }

    pub fn fixed(&mut self, value: f32) -> &mut Self {
        self.i32((value * 256.0).round() as i32)
    }

    pub fn new_id(&mut self, id: u32) -> &mut Self {
        self.u32(id)
    }

    pub fn object(&mut self, id: u32) -> &mut Self {
        self.u32(id)
    }

    pub fn nullable_object(&mut self, id: Option<u32>) -> &mut Self {
        self.u32(id.unwrap_or(0))
    }

    pub fn string(&mut self, value: &str) -> &mut Self {
        let bytes = value.as_bytes();
        // Length includes the terminating NUL byte.
        self.u32((bytes.len() + 1) as u32);
        self.bytes.extend_from_slice(bytes);
        self.bytes.push(0);
        self.pad();
        self
    }

    pub fn array(&mut self, value: &[u8]) -> &mut Self {
        self.u32(value.len() as u32);
        self.bytes.extend_from_slice(value);
        self.pad();
        self
    }

    fn pad(&mut self) {
        while !self.bytes.len().is_multiple_of(4) {
            self.bytes.push(0);
        }
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }
}

/// Little-endian argument decoder with strict bounds checking.
pub struct ArgReader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> ArgReader<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }

    pub fn remaining(&self) -> usize {
        self.bytes.len().saturating_sub(self.pos)
    }

    fn take(&mut self, len: usize) -> Result<&'a [u8], String> {
        let end = self
            .pos
            .checked_add(len)
            .ok_or_else(|| "argument length overflow".to_string())?;
        if end > self.bytes.len() {
            return Err("truncated wayland message arguments".to_string());
        }
        let slice = &self.bytes[self.pos..end];
        self.pos = end;
        Ok(slice)
    }

    pub fn u32(&mut self) -> Result<u32, String> {
        let raw = self.take(4)?;
        Ok(u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]))
    }

    pub fn i32(&mut self) -> Result<i32, String> {
        let raw = self.take(4)?;
        Ok(i32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]))
    }

    pub fn fixed(&mut self) -> Result<f32, String> {
        Ok(self.i32()? as f32 / 256.0)
    }

    pub fn new_id(&mut self) -> Result<u32, String> {
        self.u32()
    }

    pub fn object(&mut self) -> Result<u32, String> {
        self.u32()
    }

    pub fn nullable_object(&mut self) -> Result<Option<u32>, String> {
        let id = self.u32()?;
        Ok((id != 0).then_some(id))
    }

    pub fn string(&mut self) -> Result<String, String> {
        let len = self.u32()? as usize;
        if len == 0 || len > self.remaining() {
            return Err(format!("invalid wayland string length {len}"));
        }
        let raw = self.take(len)?;
        if raw[len - 1] != 0 {
            return Err("wayland string is not NUL terminated".to_string());
        }
        let pad = (4 - (len % 4)) % 4;
        self.take(pad)?;
        String::from_utf8(raw[..len - 1].to_vec())
            .map_err(|_| "wayland string is not valid UTF-8".to_string())
    }

    pub fn array(&mut self) -> Result<Vec<u8>, String> {
        let len = self.u32()? as usize;
        if len > self.remaining() {
            return Err(format!("invalid wayland array length {len}"));
        }
        let raw = self.take(len)?;
        let pad = (4 - (len % 4)) % 4;
        self.take(pad)?;
        Ok(raw.to_vec())
    }

    pub fn expect_end(&self) -> Result<(), String> {
        if self.remaining() == 0 {
            Ok(())
        } else {
            Err(format!(
                "unexpected {} trailing wayland argument bytes",
                self.remaining()
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_roundtrip_and_reject_truncation() {
        let mut w = ArgWriter::new();
        w.u32(7).string("hello").array(&[1, 2, 3]).fixed(1.5);
        let msg = encode_message(3, 4, w.bytes());
        let (decoded, used) = decode_message(&msg).unwrap().unwrap();
        assert_eq!(used, msg.len());
        assert_eq!(decoded.object_id, 3);
        assert_eq!(decoded.opcode, 4);
        let mut r = ArgReader::new(&decoded.payload);
        assert_eq!(r.u32().unwrap(), 7);
        assert_eq!(r.string().unwrap(), "hello");
        assert_eq!(r.array().unwrap(), vec![1, 2, 3]);
        assert_eq!(r.fixed().unwrap(), 1.5);
        r.expect_end().unwrap();

        assert!(decode_message(&msg[..7]).unwrap().is_none());
        assert!(decode_message(&msg[..10]).unwrap().is_none());
        let mut bad = msg.clone();
        // size not a multiple of 4
        bad[4..8].copy_from_slice(&(((msg.len() as u32) - 1) << 16).to_le_bytes());
        assert!(decode_message(&bad).is_err());
    }

    #[test]
    fn readers_reject_malformed_strings_and_arrays() {
        let mut r = ArgReader::new(&[1, 0, 0, 0, b'x']);
        assert!(r.string().is_err());
        let mut r = ArgReader::new(&[5, 0, 0, 0, b'x', 0, 0, 0]);
        assert!(r.string().is_err());
        let mut r = ArgReader::new(&[8, 0, 0, 0, 1, 2]);
        assert!(r.array().is_err());
    }
}
