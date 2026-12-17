use std::fmt;

/// Big-endian Minecraft `FriendlyByteBuf` wire reader.
pub struct WireReader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> WireReader<'a> {
    pub fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    pub fn pos(&self) -> usize {
        self.pos
    }

    pub fn set_pos(&mut self, pos: usize) {
        self.pos = pos.min(self.buf.len());
    }

    pub fn remaining(&self) -> usize {
        self.buf.len().saturating_sub(self.pos)
    }

    pub fn remaining_slice(&self) -> &'a [u8] {
        &self.buf[self.pos..]
    }

    pub fn read_rest(&mut self) -> &'a [u8] {
        let slice = &self.buf[self.pos..];
        self.pos = self.buf.len();
        slice
    }

    pub fn read_bytes(&mut self, len: usize) -> Result<&'a [u8], String> {
        let end = self
            .pos
            .checked_add(len)
            .ok_or_else(|| "wire length overflow".to_string())?;
        let slice = self
            .buf
            .get(self.pos..end)
            .ok_or_else(|| format!("unexpected EOF reading {len} bytes at {}", self.pos))?;
        self.pos = end;
        Ok(slice)
    }

    pub fn read_u8(&mut self) -> Result<u8, String> {
        let b = *self
            .buf
            .get(self.pos)
            .ok_or_else(|| format!("unexpected EOF reading u8 at {}", self.pos))?;
        self.pos += 1;
        Ok(b)
    }

    pub fn read_bool(&mut self) -> Result<bool, String> {
        Ok(self.read_u8()? != 0)
    }

    pub fn read_u16_be(&mut self) -> Result<u16, String> {
        let b = self.read_bytes(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }

    pub fn read_i32_be(&mut self) -> Result<i32, String> {
        let b = self.read_bytes(4)?;
        Ok(i32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub fn read_i64_be(&mut self) -> Result<i64, String> {
        let b = self.read_bytes(8)?;
        Ok(i64::from_be_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }

    pub fn read_varint(&mut self) -> Result<i32, String> {
        let mut value: u32 = 0;
        let mut shift = 0u32;
        loop {
            let byte = self.read_u8()?;
            if shift == 28 && (byte & 0xF0) != 0 {
                return Err("VarInt too big (> 32 bits)".to_string());
            }
            value |= u32::from(byte & 0x7F) << shift;
            if (byte & 0x80) == 0 {
                return Ok(value as i32);
            }
            shift += 7;
            if shift >= 35 {
                return Err("VarInt too big (> 5 bytes)".to_string());
            }
        }
    }

    pub fn read_uuid(&mut self) -> Result<u128, String> {
        let msb = self.read_i64_be()? as u64;
        let lsb = self.read_i64_be()? as u64;
        Ok((u128::from(msb) << 64) | u128::from(lsb))
    }

    pub fn read_utf(&mut self, max_chars: usize) -> Result<String, String> {
        let byte_len = self.read_varint()?;
        if byte_len < 0 {
            return Err("negative string byte length".to_string());
        }
        let max_bytes = max_chars.saturating_mul(3);
        let byte_len = byte_len as usize;
        if byte_len > max_bytes {
            return Err(format!(
                "string byte length {byte_len} exceeds limit {max_bytes}"
            ));
        }
        let raw = self.read_bytes(byte_len)?;
        let s = std::str::from_utf8(raw).map_err(|e| format!("invalid UTF-8: {e}"))?;
        let utf16_len = s.encode_utf16().count();
        if utf16_len > max_chars {
            return Err(format!(
                "string UTF-16 length {utf16_len} exceeds limit {max_chars}"
            ));
        }
        Ok(s.to_owned())
    }

    pub fn read_identifier(&mut self) -> Result<String, String> {
        self.read_utf(32_767)
    }

    pub fn read_block_pos(&mut self) -> Result<[i32; 3], String> {
        let packed = self.read_i64_be()?;
        let x = (packed >> 38) as i32;
        let y = ((packed << 52) >> 52) as i32;
        let z = ((packed << 26) >> 38) as i32;
        Ok([x, y, z])
    }

    pub fn read_chunk_pos(&mut self) -> Result<[i32; 2], String> {
        let packed = self.read_i64_be()? as u64;
        let x = (packed & 0xFFFF_FFFF) as i32;
        let z = (packed >> 32) as i32;
        Ok([x, z])
    }
}

/// Big-endian Minecraft `FriendlyByteBuf` wire writer.
#[derive(Default, Clone)]
pub struct WireWriter {
    buf: Vec<u8>,
}

impl WireWriter {
    pub fn new() -> Self {
        Self { buf: Vec::new() }
    }

    pub fn with_capacity(cap: usize) -> Self {
        Self {
            buf: Vec::with_capacity(cap),
        }
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.buf
    }

    pub fn as_slice(&self) -> &[u8] {
        &self.buf
    }

    pub fn write_u8(&mut self, v: u8) {
        self.buf.push(v);
    }

    pub fn write_bool(&mut self, v: bool) {
        self.buf.push(u8::from(v));
    }

    pub fn write_u16_be(&mut self, v: u16) {
        self.buf.extend_from_slice(&v.to_be_bytes());
    }

    pub fn write_i32_be(&mut self, v: i32) {
        self.buf.extend_from_slice(&v.to_be_bytes());
    }

    pub fn write_i64_be(&mut self, v: i64) {
        self.buf.extend_from_slice(&v.to_be_bytes());
    }

    pub fn write_varint(&mut self, v: i32) {
        let mut u = v as u32;
        loop {
            if (u & !0x7F) == 0 {
                self.buf.push(u as u8);
                return;
            }
            self.buf.push(((u & 0x7F) as u8) | 0x80);
            u >>= 7;
        }
    }

    pub fn write_bytes(&mut self, bytes: &[u8]) {
        self.buf.extend_from_slice(bytes);
    }

    pub fn write_uuid(&mut self, uuid: u128) {
        let msb = (uuid >> 64) as u64 as i64;
        let lsb = (uuid & 0xFFFF_FFFF_FFFF_FFFF) as u64 as i64;
        self.write_i64_be(msb);
        self.write_i64_be(lsb);
    }

    pub fn write_utf(&mut self, s: &str, max_chars: usize) -> Result<(), String> {
        let utf16_len = s.encode_utf16().count();
        if utf16_len > max_chars {
            return Err(format!(
                "string UTF-16 length {utf16_len} exceeds limit {max_chars}"
            ));
        }
        let max_bytes = max_chars.saturating_mul(3);
        if s.len() > max_bytes {
            return Err(format!(
                "string byte length {} exceeds limit {max_bytes}",
                s.len()
            ));
        }
        let len = i32::try_from(s.len()).map_err(|_| "string too large".to_string())?;
        self.write_varint(len);
        self.buf.extend_from_slice(s.as_bytes());
        Ok(())
    }

    pub fn write_identifier(&mut self, id: &str) -> Result<(), String> {
        self.write_utf(id, 32_767)
    }

    pub fn write_block_pos(&mut self, pos: [i32; 3]) {
        let x = (i64::from(pos[0]) & 0x03FF_FFFF) << 38;
        let z = (i64::from(pos[2]) & 0x03FF_FFFF) << 12;
        let y = i64::from(pos[1]) & 0x0FFF;
        self.write_i64_be(x | z | y);
    }

    pub fn write_chunk_pos(&mut self, chunk: [i32; 2]) {
        let x = u64::from(chunk[0] as u32);
        let z = u64::from(chunk[1] as u32) << 32;
        self.write_i64_be((x | z) as i64);
    }
}

impl fmt::Debug for WireWriter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WireWriter")
            .field("len", &self.buf.len())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn varint_round_trip() {
        for v in [0, 1, 127, 128, 255, 16384, -1, -2147483648, 2147483647] {
            let mut w = WireWriter::new();
            w.write_varint(v);
            let bytes = w.into_bytes();
            let mut r = WireReader::new(&bytes);
            assert_eq!(r.read_varint().unwrap(), v);
            assert_eq!(r.remaining(), 0);
        }
    }

    #[test]
    fn block_pos_and_chunk_pos_round_trip_signed() {
        let positions = [
            [0, 0, 0],
            [123, -64, -456],
            [33_554_431, 2047, -33_554_432],
            [-33_554_432, -2048, 33_554_431],
        ];
        for pos in positions {
            let mut w = WireWriter::new();
            w.write_block_pos(pos);
            let bytes = w.into_bytes();
            let mut r = WireReader::new(&bytes);
            assert_eq!(r.read_block_pos().unwrap(), pos);
        }

        for chunk in [[0, 0], [-1, -1], [-1875000, 1875000], [i32::MIN, i32::MAX]] {
            let mut w = WireWriter::new();
            w.write_chunk_pos(chunk);
            let bytes = w.into_bytes();
            let mut r = WireReader::new(&bytes);
            assert_eq!(r.read_chunk_pos().unwrap(), chunk);
        }
    }

    #[test]
    fn uuid_and_utf_round_trip() {
        let id = 0x4c1b_738f_56fa_4011_8273_498c_9724_24ea_u128;
        let mut w = WireWriter::new();
        w.write_uuid(id);
        w.write_identifier("syncmatica:request_download").unwrap();
        let bytes = w.into_bytes();
        let mut r = WireReader::new(&bytes);
        assert_eq!(r.read_uuid().unwrap(), id);
        assert_eq!(r.read_identifier().unwrap(), "syncmatica:request_download");
        assert_eq!(r.remaining(), 0);
    }

    #[test]
    fn varint_rejects_fifth_byte_overflow() {
        let mut bad = WireReader::new(&[0x80, 0x80, 0x80, 0x80, 0x10]);
        assert!(bad.read_varint().is_err());
    }
}
