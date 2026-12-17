use std::io::{Read, Write};

use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use mod_api::{Compound, Tag};

use super::wire::WireReader;

const MAX_NAMED_NBT_BYTES: usize = 8 * 1024 * 1024;
const MAX_NAMED_NBT_DEPTH: usize = 128;
const MAX_NBT_NODES: usize = 500_000;

pub fn get_str(c: &Compound, key: &str) -> Option<String> {
    match c.get(&key.into()) {
        Some(Tag::String(s)) => Some(s.to_string_lossy()),
        _ => None,
    }
}

pub fn get_i32(c: &Compound, key: &str) -> Option<i32> {
    match c.get(&key.into()) {
        Some(Tag::Int(v)) => Some(*v),
        Some(Tag::Short(v)) => Some(i32::from(*v)),
        Some(Tag::Byte(v)) => Some(i32::from(*v)),
        Some(Tag::Long(v)) => i32::try_from(*v).ok(),
        _ => None,
    }
}

pub fn get_i64(c: &Compound, key: &str) -> Option<i64> {
    match c.get(&key.into()) {
        Some(Tag::Long(v)) => Some(*v),
        Some(Tag::Int(v)) => Some(i64::from(*v)),
        Some(Tag::Short(v)) => Some(i64::from(*v)),
        Some(Tag::Byte(v)) => Some(i64::from(*v)),
        _ => None,
    }
}

pub fn get_bool(c: &Compound, key: &str) -> Option<bool> {
    match c.get(&key.into()) {
        Some(Tag::Byte(v)) => Some(*v != 0),
        Some(Tag::Int(v)) => Some(*v != 0),
        _ => None,
    }
}

pub fn get_compound<'a>(c: &'a Compound, key: &str) -> Option<&'a Compound> {
    match c.get(&key.into()) {
        Some(Tag::Compound(inner)) => Some(inner),
        _ => None,
    }
}

pub fn get_compound_mut<'a>(c: &'a mut Compound, key: &str) -> Option<&'a mut Compound> {
    match c.get_mut(&key.into()) {
        Some(Tag::Compound(inner)) => Some(inner),
        _ => None,
    }
}

pub fn get_list<'a>(c: &'a Compound, key: &str) -> Option<&'a Vec<Tag>> {
    match c.get(&key.into()) {
        Some(Tag::List(items)) => Some(items),
        _ => None,
    }
}

pub fn set_str(c: &mut Compound, key: &str, val: &str) {
    c.insert(key.into(), Tag::String(val.into()));
}

pub fn set_i32(c: &mut Compound, key: &str, val: i32) {
    c.insert(key.into(), Tag::Int(val));
}

pub fn set_i64(c: &mut Compound, key: &str, val: i64) {
    c.insert(key.into(), Tag::Long(val));
}

pub fn set_bool(c: &mut Compound, key: &str, val: bool) {
    c.insert(key.into(), Tag::Byte(i8::from(val)));
}

pub fn set_f64(c: &mut Compound, key: &str, val: f64) {
    c.insert(key.into(), Tag::Double(val.to_bits()));
}

pub fn set_f32(c: &mut Compound, key: &str, val: f32) {
    c.insert(key.into(), Tag::Float(val.to_bits()));
}

/// Encode compound using Vanilla Network NBT (MC 1.20.2+ nameless root).
pub fn encode_vanilla_net_nbt(compound: &Compound) -> Result<Vec<u8>, String> {
    Tag::Compound(compound.clone())
        .to_network_bytes()
        .map_err(|e| format!("encode vanilla net NBT: {e}"))
}

/// Decode Vanilla Network NBT compound from wire reader, advancing cursor by exact consumed bytes.
pub fn decode_vanilla_net_nbt(reader: &mut WireReader<'_>) -> Result<Option<Compound>, String> {
    let start = reader.pos();
    let tail = reader.remaining_slice();
    let (tag, consumed) = Tag::from_network_bytes(tail, None)
        .map_err(|e| format!("decode vanilla net NBT: {e}"))?;
    reader.set_pos(start.saturating_add(consumed));
    match tag {
        Tag::End => Ok(None),
        Tag::Compound(c) => Ok(Some(c)),
        other => Err(format!("expected NBT Compound, got tag id {}", other.id())),
    }
}

/// Encode compound using Servux 26.3 DataByteBufUtils format:
/// `[i32_be gzLen][GZIP(named NBT with empty root name "")]`.
/// Note: empty compounds are encoded as TAG_End (`0x00`) inside GZIP per `EmptyData.INSTANCE`,
/// so non-null responses should always contain at least one key.
pub fn encode_servux_nbt(compound: &Compound) -> Result<Vec<u8>, String> {
    let mut named_bytes = Vec::new();
    if compound.is_empty() {
        named_bytes.push(0x00);
    } else {
        write_named_compound(&mut named_bytes, "", compound)?;
    }

    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder
        .write_all(&named_bytes)
        .map_err(|e| format!("gzip write failed: {e}"))?;
    let compressed = encoder
        .finish()
        .map_err(|e| format!("gzip finish failed: {e}"))?;

    let len = i32::try_from(compressed.len())
        .map_err(|_| "servux compressed NBT exceeds i32::MAX".to_string())?;
    let mut out = Vec::with_capacity(4 + compressed.len());
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(&compressed);
    Ok(out)
}

pub fn encode_servux_data_nbt(compound: &Compound) -> Result<Vec<u8>, String> {
    encode_servux_nbt(compound)
}

pub fn decode_servux_data_nbt(reader: &mut WireReader<'_>) -> Result<Compound, String> {
    Ok(decode_servux_nbt(reader)?.unwrap_or_default())
}

/// Decode Servux 26.3 DataByteBufUtils NBT:
/// reads `[i32_be len][bytes]`, tries GZIP -> classic named NBT, falling back to raw named NBT.
pub fn decode_servux_nbt(reader: &mut WireReader<'_>) -> Result<Option<Compound>, String> {
    let len = reader.read_i32_be()?;
    if len <= 0 {
        return Err(format!("invalid Servux NBT length {len}"));
    }
    let len = len as usize;
    if len > MAX_NAMED_NBT_BYTES {
        return Err(format!("Servux NBT length {len} exceeds 8 MiB"));
    }
    let blob = reader.read_bytes(len)?;
    if blob.starts_with(&[0x1f, 0x8b]) {
        let mut decoder = GzDecoder::new(blob);
        let mut inflated = Vec::new();
        let mut limited = (&mut decoder).take(MAX_NAMED_NBT_BYTES.saturating_add(1) as u64);
        limited
            .read_to_end(&mut inflated)
            .map_err(|e| format!("Servux GZIP decode failed: {e}"))?;
        if inflated.len() > MAX_NAMED_NBT_BYTES {
            return Err("decompressed Servux NBT exceeds 8 MiB".to_string());
        }
        read_named_compound_root(&inflated)
    } else {
        // DataByteBufUtils uncompressed named NBT fallback.
        read_named_compound_root(blob)
    }
}

/// Decode GZIP-compressed classic named NBT file (such as `.litematic`).
pub fn decode_gzip_named_nbt(gz_bytes: &[u8], max_bytes: usize) -> Result<Compound, String> {
    let decoder = GzDecoder::new(gz_bytes);
    let mut inflated = Vec::new();
    decoder
        .take(max_bytes.saturating_add(1) as u64)
        .read_to_end(&mut inflated)
        .map_err(|e| format!("gzip decode failed: {e}"))?;
    if inflated.len() > max_bytes {
        return Err(format!("decompressed NBT exceeds {max_bytes} bytes"));
    }
    read_named_compound_root(&inflated)?
        .ok_or_else(|| "empty TAG_End root in named NBT".to_string())
}

/// Write classic Java Named NBT root compound (`0x0A`, root UTF-8 name, payload).
pub fn write_named_compound(
    out: &mut Vec<u8>,
    root_name: &str,
    compound: &Compound,
) -> Result<(), String> {
    out.push(10);
    write_modified_utf8(out, root_name)?;
    write_compound_payload(out, compound, 0)
}

fn read_named_compound_root(bytes: &[u8]) -> Result<Option<Compound>, String> {
    let mut cur = NbtSliceReader::new(bytes);
    let tag_id = cur.read_u8()?;
    if tag_id == 0 {
        return Ok(None);
    }
    if tag_id != 10 {
        return Err(format!("expected root TAG_Compound (10), got {tag_id}"));
    }
    let _root_name = cur.read_modified_utf8_skip_invalid()?;
    let compound = cur.read_compound_payload(0)?;
    Ok(Some(compound))
}

fn write_modified_utf8(out: &mut Vec<u8>, s: &str) -> Result<(), String> {
    let mut encoded = Vec::with_capacity(s.len());
    for unit in s.encode_utf16() {
        match unit {
            0x0001..=0x007F => encoded.push(unit as u8),
            0x0000 | 0x0080..=0x07FF => {
                encoded.push(0xC0 | ((unit >> 6) as u8 & 0x1F));
                encoded.push(0x80 | (unit as u8 & 0x3F));
            }
            0x0800..=0xFFFF => {
                encoded.push(0xE0 | ((unit >> 12) as u8 & 0x0F));
                encoded.push(0x80 | ((unit >> 6) as u8 & 0x3F));
                encoded.push(0x80 | (unit as u8 & 0x3F));
            }
        }
    }
    let len = u16::try_from(encoded.len())
        .map_err(|_| "NBT modified UTF-8 exceeds 65535 bytes".to_string())?;
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(&encoded);
    Ok(())
}

fn write_java_string_tag(out: &mut Vec<u8>, units_lossy: &str) -> Result<(), String> {
    write_modified_utf8(out, units_lossy)
}

fn write_compound_payload(
    out: &mut Vec<u8>,
    compound: &Compound,
    depth: usize,
) -> Result<(), String> {
    if depth >= MAX_NAMED_NBT_DEPTH {
        return Err("NBT depth limit exceeded".to_string());
    }
    for (k, v) in compound {
        if matches!(v, Tag::End) {
            return Err("TAG_End cannot appear inside compound".to_string());
        }
        out.push(v.id());
        write_java_string_tag(out, &k.to_string_lossy())?;
        write_tag_payload(out, v, depth + 1)?;
    }
    out.push(0);
    Ok(())
}

fn write_tag_payload(out: &mut Vec<u8>, tag: &Tag, depth: usize) -> Result<(), String> {
    if matches!(tag, Tag::Compound(_) | Tag::List(_)) && depth >= MAX_NAMED_NBT_DEPTH {
        return Err("NBT depth limit exceeded".to_string());
    }
    match tag {
        Tag::End => {}
        Tag::Byte(v) => out.push(*v as u8),
        Tag::Short(v) => out.extend_from_slice(&v.to_be_bytes()),
        Tag::Int(v) => out.extend_from_slice(&v.to_be_bytes()),
        Tag::Long(v) => out.extend_from_slice(&v.to_be_bytes()),
        Tag::Float(bits) => {
            let b = if f32::from_bits(*bits).is_nan() {
                0x7fc0_0000_u32
            } else {
                *bits
            };
            out.extend_from_slice(&b.to_be_bytes());
        }
        Tag::Double(bits) => {
            let b = if f64::from_bits(*bits).is_nan() {
                0x7ff8_0000_0000_0000_u64
            } else {
                *bits
            };
            out.extend_from_slice(&b.to_be_bytes());
        }
        Tag::ByteArray(v) => {
            let len = i32::try_from(v.len()).map_err(|_| "byte array too long")?;
            out.extend_from_slice(&len.to_be_bytes());
            out.extend_from_slice(v);
        }
        Tag::String(s) => write_java_string_tag(out, &s.to_string_lossy())?,
        Tag::List(values) => {
            if values.iter().any(|v| matches!(v, Tag::End)) {
                return Err("TAG_End cannot be a list element".to_string());
            }
            let first = values.first().map_or(0, Tag::id);
            let elem_id = if values.iter().any(|v| v.id() != first) {
                10
            } else {
                first
            };
            out.push(elem_id);
            let len = i32::try_from(values.len()).map_err(|_| "list too long")?;
            out.extend_from_slice(&len.to_be_bytes());
            for v in values {
                let is_empty_key_wrapper = matches!(
                    v,
                    Tag::Compound(c) if c.len() == 1 && c.contains_key(&"".into())
                );
                if elem_id == 10 && (v.id() != 10 || is_empty_key_wrapper) {
                    if depth + 1 >= MAX_NAMED_NBT_DEPTH {
                        return Err("NBT depth limit exceeded".to_string());
                    }
                    out.push(v.id());
                    write_modified_utf8(out, "")?;
                    write_tag_payload(out, v, depth + 2)?;
                    out.push(0);
                } else {
                    write_tag_payload(out, v, depth + 1)?;
                }
            }
        }
        Tag::Compound(c) => write_compound_payload(out, c, depth)?,
        Tag::IntArray(v) => {
            let len = i32::try_from(v.len()).map_err(|_| "int array too long")?;
            out.extend_from_slice(&len.to_be_bytes());
            for item in v {
                out.extend_from_slice(&item.to_be_bytes());
            }
        }
        Tag::LongArray(v) => {
            let len = i32::try_from(v.len()).map_err(|_| "long array too long")?;
            out.extend_from_slice(&len.to_be_bytes());
            for item in v {
                out.extend_from_slice(&item.to_be_bytes());
            }
        }
    }
    Ok(())
}

struct NbtSliceReader<'a> {
    bytes: &'a [u8],
    pos: usize,
    nodes: usize,
}

impl<'a> NbtSliceReader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self {
            bytes,
            pos: 0,
            nodes: 0,
        }
    }

    fn charge_node(&mut self) -> Result<(), String> {
        self.nodes += 1;
        if self.nodes > MAX_NBT_NODES {
            return Err("NBT node limit exceeded".to_string());
        }
        Ok(())
    }

    fn take(&mut self, len: usize) -> Result<&'a [u8], String> {
        let end = self
            .pos
            .checked_add(len)
            .ok_or_else(|| "NBT offset overflow".to_string())?;
        let slice = self
            .bytes
            .get(self.pos..end)
            .ok_or_else(|| "truncated named NBT".to_string())?;
        self.pos = end;
        Ok(slice)
    }

    fn read_u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }

    fn read_u16(&mut self) -> Result<u16, String> {
        let b = self.take(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }

    fn read_i16(&mut self) -> Result<i16, String> {
        let b = self.take(2)?;
        Ok(i16::from_be_bytes([b[0], b[1]]))
    }

    fn read_i32(&mut self) -> Result<i32, String> {
        let b = self.take(4)?;
        Ok(i32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn read_i64(&mut self) -> Result<i64, String> {
        let b = self.take(8)?;
        Ok(i64::from_be_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }

    fn read_modified_utf8(&mut self) -> Result<String, String> {
        let len = usize::from(self.read_u16()?);
        let raw = self.take(len)?;
        decode_modified_utf8(raw).ok_or_else(|| "invalid Java modified UTF-8".to_string())
    }

    fn read_modified_utf8_skip_invalid(&mut self) -> Result<String, String> {
        let len = usize::from(self.read_u16()?);
        let raw = self.take(len)?;
        Ok(decode_modified_utf8(raw).unwrap_or_default())
    }

    fn read_compound_payload(&mut self, depth: usize) -> Result<Compound, String> {
        if depth >= MAX_NAMED_NBT_DEPTH {
            return Err("NBT depth limit exceeded".to_string());
        }
        let mut map = Compound::new();
        loop {
            let id = self.read_u8()?;
            if id == 0 {
                break;
            }
            let key = self.read_modified_utf8()?;
            let val = self.read_payload(id, depth + 1)?;
            map.insert(key.as_str().into(), val);
        }
        Ok(map)
    }

    fn read_payload(&mut self, id: u8, depth: usize) -> Result<Tag, String> {
        self.charge_node()?;
        if matches!(id, 9 | 10) && depth >= MAX_NAMED_NBT_DEPTH {
            return Err("NBT depth limit exceeded".to_string());
        }
        Ok(match id {
            0 => Tag::End,
            1 => Tag::Byte(self.read_u8()? as i8),
            2 => Tag::Short(self.read_i16()?),
            3 => Tag::Int(self.read_i32()?),
            4 => Tag::Long(self.read_i64()?),
            5 => {
                let b = self.take(4)?;
                let bits = u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
                Tag::Float(if f32::from_bits(bits) == 0.0 { 0 } else { bits })
            }
            6 => {
                let b = self.take(8)?;
                let bits = u64::from_be_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]);
                Tag::Double(if f64::from_bits(bits) == 0.0 { 0 } else { bits })
            }
            7 => {
                let len = self.read_i32()?;
                if len < 0 {
                    return Err("negative byte array length".to_string());
                }
                let len = len as usize;
                if len > MAX_NAMED_NBT_BYTES {
                    return Err("byte array exceeds max NBT size".to_string());
                }
                Tag::ByteArray(self.take(len)?.to_vec())
            }
            8 => Tag::String(self.read_modified_utf8()?.as_str().into()),
            9 => {
                let elem_id = self.read_u8()?;
                let len = self.read_i32()?;
                if len < 0 {
                    return Err("negative list length".to_string());
                }
                let len = len as usize;
                if len > 0 && (elem_id == 0 || elem_id > 12) {
                    return Err(format!("invalid list element id {elem_id}"));
                }
                let mut items = Vec::with_capacity(len.min(4096));
                for _ in 0..len {
                    let mut val = self.read_payload(elem_id, depth + 1)?;
                    if let Tag::Compound(ref mut map) = val
                        && map.len() == 1
                        && let Some(unwrapped) = map.remove(&"".into())
                    {
                        val = unwrapped;
                    }
                    items.push(val);
                }
                Tag::List(items)
            }
            10 => Tag::Compound(self.read_compound_payload(depth)?),
            11 => {
                let len = self.read_i32()?;
                if len < 0 {
                    return Err("negative int array length".to_string());
                }
                let len = len as usize;
                let byte_len = len
                    .checked_mul(4)
                    .filter(|&b| b <= MAX_NAMED_NBT_BYTES)
                    .ok_or_else(|| "int array exceeds max NBT size".to_string())?;
                let raw = self.take(byte_len)?;
                let mut items = Vec::with_capacity(len);
                for chunk in raw.chunks_exact(4) {
                    items.push(i32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
                }
                Tag::IntArray(items)
            }
            12 => {
                let len = self.read_i32()?;
                if len < 0 {
                    return Err("negative long array length".to_string());
                }
                let len = len as usize;
                let byte_len = len
                    .checked_mul(8)
                    .filter(|&b| b <= MAX_NAMED_NBT_BYTES)
                    .ok_or_else(|| "long array exceeds max NBT size".to_string())?;
                let raw = self.take(byte_len)?;
                let mut items = Vec::with_capacity(len);
                for chunk in raw.chunks_exact(8) {
                    items.push(i64::from_be_bytes([
                        chunk[0], chunk[1], chunk[2], chunk[3], chunk[4], chunk[5], chunk[6],
                        chunk[7],
                    ]));
                }
                Tag::LongArray(items)
            }
            _ => return Err(format!("unknown NBT tag id {id}")),
        })
    }
}

fn decode_modified_utf8(bytes: &[u8]) -> Option<String> {
    if bytes.is_ascii() {
        return std::str::from_utf8(bytes).ok().map(str::to_owned);
    }
    let mut units = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        let (unit, step) = match b {
            0..=127 => (u16::from(b), 1),
            192..=223 if i + 1 < bytes.len() && (bytes[i + 1] & 0xC0) == 0x80 => {
                ((u16::from(b & 31) << 6) | u16::from(bytes[i + 1] & 63), 2)
            }
            224..=239
                if i + 2 < bytes.len()
                    && (bytes[i + 1] & 0xC0) == 0x80
                    && (bytes[i + 2] & 0xC0) == 0x80 =>
            {
                (
                    (u16::from(b & 15) << 12)
                        | (u16::from(bytes[i + 1] & 63) << 6)
                        | u16::from(bytes[i + 2] & 63),
                    3,
                )
            }
            _ => return None,
        };
        units.push(unit);
        i += step;
    }
    Some(String::from_utf16_lossy(&units))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vanilla_net_nbt_round_trip() {
        let mut c = Compound::new();
        set_i32(&mut c, "version", 3);
        set_str(&mut c, "id", "servux:structures");
        let bytes = encode_vanilla_net_nbt(&c).unwrap();
        let mut r = WireReader::new(&bytes);
        let decoded = decode_vanilla_net_nbt(&mut r).unwrap().unwrap();
        assert_eq!(get_i32(&decoded, "version"), Some(3));
        assert_eq!(get_str(&decoded, "id").as_deref(), Some("servux:structures"));
        assert_eq!(r.remaining(), 0);
    }

    #[test]
    fn servux_gzip_nbt_and_uncompressed_fallback_round_trip() {
        let mut c = Compound::new();
        set_str(&mut c, "Task", "BulkEntityReply");
        set_i32(&mut c, "chunkX", -4);
        set_i32(&mut c, "chunkZ", 12);
        c.insert(
            "Pos".into(),
            Tag::List(vec![Tag::Double(1.5f64.to_bits()), Tag::Int(2)]),
        );

        let encoded = encode_servux_nbt(&c).unwrap();
        let mut r = WireReader::new(&encoded);
        let decoded = decode_servux_nbt(&mut r).unwrap().unwrap();
        assert_eq!(decoded, c);
        assert_eq!(r.remaining(), 0);

        // Also test uncompressed fallback as DataByteBufUtils supports both.
        let mut raw_named = Vec::new();
        write_named_compound(&mut raw_named, "", &c).unwrap();
        let mut raw_framed = Vec::new();
        raw_framed.extend_from_slice(&(raw_named.len() as i32).to_be_bytes());
        raw_framed.extend_from_slice(&raw_named);
        let mut r2 = WireReader::new(&raw_framed);
        let decoded2 = decode_servux_nbt(&mut r2).unwrap().unwrap();
        assert_eq!(decoded2, c);
    }

    #[test]
    fn servux_empty_compound_decodes_to_none() {
        let empty = Compound::new();
        let encoded = encode_servux_nbt(&empty).unwrap();
        let mut r = WireReader::new(&encoded);
        assert_eq!(decode_servux_nbt(&mut r).unwrap(), None);
    }
}
