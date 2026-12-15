use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use mod_api::{Compound, PlayerRef, PayloadBytes, PayloadId, ServerHost};

use crate::util::nbt::{decode_servux_data_nbt, encode_servux_data_nbt};
use crate::util::wire::{WireReader, WireWriter};

pub const MAX_TOTAL_PER_PACKET_S2C: usize = 1_048_576;
pub const MAX_PAYLOAD_PER_PACKET_S2C: usize = MAX_TOTAL_PER_PACKET_S2C - 5;
pub const MAX_TOTAL_PER_PACKET_C2S: usize = 32_767;
pub const DEFAULT_MAX_RECEIVE_SIZE_C2S: usize = 16_777_216;
pub const STALE_TIMEOUT: Duration = Duration::from_secs(10);
pub const MAX_FAILURES: u8 = 2;

#[derive(Debug)]
struct ReadingSession {
    expected_size: usize,
    buf: Vec<u8>,
    last_received: Instant,
}

#[derive(Default)]
pub struct PacketSplitter {
    sessions: Mutex<HashMap<(u128, &'static str), ReadingSession>>,
    failures: Mutex<HashMap<(u128, &'static str), u8>>,
}

impl PacketSplitter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn clear_player(&self, uuid: u128) {
        self.sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|(u, _), _| *u != uuid);
        self.failures
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|(u, _), _| *u != uuid);
    }

    pub fn evict_stale(&self) {
        let now = Instant::now();
        self.sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|_, s| now.duration_since(s.last_received) <= STALE_TIMEOUT);
    }

    pub fn reset_failures(&self, uuid: u128, channel: &'static str) {
        self.failures
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&(uuid, channel));
    }

    pub fn record_failure(&self, uuid: u128, channel: &'static str) -> bool {
        let mut guard = self.failures.lock().unwrap_or_else(|e| e.into_inner());
        let entry = guard.entry((uuid, channel)).or_insert(0);
        *entry = entry.saturating_add(1);
        *entry <= MAX_FAILURES
    }

    pub fn is_blocked(&self, uuid: u128, channel: &'static str) -> bool {
        self.failures
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&(uuid, channel))
            .copied()
            .unwrap_or(0)
            > MAX_FAILURES
    }

    /// Splits `full_payload` according to Servux `PacketSplitter` framing, wrapping every
    /// packet with `[VarInt(data_packet_type)]`. Chunk 0 starts with `[VarInt(total_len)]`.
    pub fn encode_split_chunks(
        data_packet_type: i32,
        full_payload: &[u8],
        payload_limit: usize,
    ) -> Vec<Vec<u8>> {
        let len = full_payload.len();
        if len == 0 {
            let mut w = WireWriter::with_capacity(8);
            w.write_varint(data_packet_type);
            w.write_varint(0);
            return vec![w.into_bytes()];
        }

        let limit = payload_limit.max(64);
        let mut out = Vec::new();
        let mut offset = 0;
        while offset < len {
            let chunk_len = (len - offset).min(limit);
            let mut w = WireWriter::with_capacity(chunk_len + 16);
            w.write_varint(data_packet_type);
            if offset == 0 {
                let total_i32 = i32::try_from(len).unwrap_or(i32::MAX);
                w.write_varint(total_i32);
            }
            w.write_bytes(&full_payload[offset..offset + chunk_len]);
            out.push(w.into_bytes());
            offset += chunk_len;
        }
        out
    }

    pub fn send_split_compound(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        channel: &str,
        data_packet_type: i32,
        compound: &Compound,
    ) -> Result<(), String> {
        let encoded = encode_servux_data_nbt(compound)?;
        let chunks =
            Self::encode_split_chunks(data_packet_type, &encoded, MAX_PAYLOAD_PER_PACKET_S2C);
        let pid = PayloadId(channel.to_string());
        for chunk in chunks {
            player
                .send_payload(host, &pid, PayloadBytes(chunk))
                .map_err(|e| format!("send_payload({channel}) failed: {e:?}"))?;
        }
        Ok(())
    }

    /// Feeds one incoming C2S splitter chunk (`VarInt(data_packet_type)` already consumed!).
    /// Returns `Ok(Some(full_bytes))` when all chunks arrive, `Ok(None)` while waiting for more chunks.
    pub fn receive_chunk(
        &self,
        uuid: u128,
        channel: &'static str,
        chunk_bytes: &[u8],
    ) -> Result<Option<Vec<u8>>, String> {
        if chunk_bytes.len() > MAX_TOTAL_PER_PACKET_C2S + 64 {
            return Err(format!(
                "C2S split chunk too large: {} bytes",
                chunk_bytes.len()
            ));
        }
        let now = Instant::now();
        let mut guard = self.sessions.lock().unwrap_or_else(|e| e.into_inner());

        if let Some(session) = guard.get_mut(&(uuid, channel)) {
            if now.duration_since(session.last_received) > STALE_TIMEOUT {
                guard.remove(&(uuid, channel));
            } else {
                if chunk_bytes.is_empty() {
                    guard.remove(&(uuid, channel));
                    return Err("received empty C2S continuation chunk".to_string());
                }
                session.last_received = now;
                if session.buf.len().saturating_add(chunk_bytes.len()) > DEFAULT_MAX_RECEIVE_SIZE_C2S {
                    guard.remove(&(uuid, channel));
                    return Err("C2S split buffer exceeded 16 MiB".to_string());
                }
                session.buf.extend_from_slice(chunk_bytes);
                if session.buf.len() >= session.expected_size {
                    let completed_session = guard.remove(&(uuid, channel)).unwrap();
                    let mut completed = completed_session.buf;
                    completed.truncate(completed_session.expected_size);
                    return Ok(Some(completed));
                }
                return Ok(None);
            }
        }

        // Start a new reading session: header starts with VarInt(expected_size)
        let mut reader = WireReader::new(chunk_bytes);
        let expected_i32 = reader.read_varint()?;
        if expected_i32 < 0 || (expected_i32 as usize) > DEFAULT_MAX_RECEIVE_SIZE_C2S {
            return Err(format!("invalid C2S split expected size: {expected_i32}"));
        }
        let expected_size = expected_i32 as usize;
        let first_slice = reader.read_rest();
        if expected_size > 0 && first_slice.is_empty() {
            return Err("received split header with zero data bytes".to_string());
        }
        if first_slice.len() >= expected_size {
            return Ok(Some(first_slice[..expected_size].to_vec()));
        }

        let mut buf = Vec::with_capacity(expected_size.min(65_536));
        buf.extend_from_slice(first_slice);
        guard.insert(
            (uuid, channel),
            ReadingSession {
                expected_size,
                buf,
                last_received: now,
            },
        );
        Ok(None)
    }

    pub fn receive_compound_chunk(
        &self,
        uuid: u128,
        channel: &'static str,
        chunk_bytes: &[u8],
    ) -> Result<Option<Compound>, String> {
        let Some(full) = self.receive_chunk(uuid, channel, chunk_bytes)? else {
            return Ok(None);
        };
        let mut reader = WireReader::new(&full);
        decode_servux_data_nbt(&mut reader).map(Some)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splitter_multi_chunk_round_trip() {
        let splitter = PacketSplitter::new();
        let payload: Vec<u8> = (0..500u32).map(|i| (i & 0xFF) as u8).collect();
        let chunks = PacketSplitter::encode_split_chunks(11, &payload, 128);
        assert!(chunks.len() >= 4);

        let mut reassembled = None;
        for (i, pkt) in chunks.iter().enumerate() {
            let mut r = WireReader::new(pkt);
            assert_eq!(r.read_varint().unwrap(), 11);
            let res = splitter
                .receive_chunk(42, "servux:litematics", r.read_rest())
                .unwrap();
            if i + 1 < chunks.len() {
                assert!(res.is_none());
            } else {
                reassembled = res;
            }
        }
        assert_eq!(reassembled, Some(payload));
    }

    #[test]
    fn failure_tracker_caps_at_max_failures() {
        let splitter = PacketSplitter::new();
        assert!(splitter.record_failure(1, "servux:hud_metadata")); // 1
        assert!(!splitter.is_blocked(1, "servux:hud_metadata"));
        assert!(splitter.record_failure(1, "servux:hud_metadata")); // 2
        assert!(!splitter.is_blocked(1, "servux:hud_metadata"));
        assert!(!splitter.record_failure(1, "servux:hud_metadata")); // 3 (> MAX_FAILURES=2)
        assert!(splitter.is_blocked(1, "servux:hud_metadata"));
        splitter.clear_player(1);
        assert!(!splitter.is_blocked(1, "servux:hud_metadata"));
    }
}
