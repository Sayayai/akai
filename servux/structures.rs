use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use mod_api::{Compound, Host, LevelRef, PayloadBytes, PayloadId, PlayerRef, ServerHost, Tag};

use crate::config::AkaiConfig;
use crate::permissions::{self, SERVUX_STRUCTURES};
use crate::util::nbt::{decode_vanilla_net_nbt, encode_vanilla_net_nbt, set_i32, set_str};
use crate::util::wire::{WireReader, WireWriter};

use super::packet_splitter::PacketSplitter;

pub const CHANNEL_STRUCTURES: &str = "servux:structures";
pub const PROTOCOL_VERSION: i32 = 3;

pub const S2C_METADATA: i32 = 1;
pub const S2C_STRUCTURE_DATA: i32 = 2;
pub const C2S_STRUCTURES_REGISTER: i32 = 3;
pub const C2S_STRUCTURES_UNREGISTER: i32 = 4;

#[derive(Default)]
pub struct StructuresProvider {
    registered: Mutex<HashSet<u128>>,
    /// Player UUID -> `(dimension, map of synced (cx, cz) -> tick)`.
    sent_chunks: Mutex<HashMap<u128, (String, HashMap<(i32, i32), u64>)>>,
    tick_counter: AtomicU64,
}

impl StructuresProvider {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn on_player_logged_out(&self, uuid: u128) {
        self.registered
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&uuid);
        self.sent_chunks
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&uuid);
    }

    pub fn handle_packet(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        payload: &[u8],
        cfg: &AkaiConfig,
        splitter: &PacketSplitter,
    ) -> Result<(), String> {
        let uuid = player.uuid();
        if !cfg.servux.enabled || !cfg.servux.structures_enabled || splitter.is_blocked(uuid, CHANNEL_STRUCTURES)
        {
            return Ok(());
        }
        if !permissions::has_perm(host, player, &SERVUX_STRUCTURES) {
            return Ok(());
        }

        let mut reader = WireReader::new(payload);
        let pkt_type = reader.read_varint()?;

        match pkt_type {
            C2S_STRUCTURES_REGISTER => {
                let _nbt = decode_vanilla_net_nbt(&mut reader)?;
                self.registered
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(uuid);
                self.sent_chunks
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&uuid);

                let mut meta = Compound::new();
                set_str(&mut meta, "name", "structure_bounding_boxes");
                set_str(&mut meta, "id", CHANNEL_STRUCTURES);
                set_i32(&mut meta, "version", PROTOCOL_VERSION);
                set_str(&mut meta, "servux", super::SERVUX_MOD_STRING);
                set_i32(&mut meta, "timeout", cfg.servux.structures_timeout.min(i32::MAX as u64) as i32);

                let mut w = WireWriter::with_capacity(128);
                w.write_varint(S2C_METADATA);
                w.write_bytes(&encode_vanilla_net_nbt(&meta)?);
                let _ = player.send_payload(
                    host,
                    &PayloadId(CHANNEL_STRUCTURES.to_string()),
                    PayloadBytes(w.into_bytes()),
                );
            }
            C2S_STRUCTURES_UNREGISTER => {
                self.registered
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&uuid);
                self.sent_chunks
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&uuid);
            }
            _ => {}
        }
        Ok(())
    }

    pub fn on_tick_end(
        &self,
        host: &mut dyn ServerHost,
        cfg: &AkaiConfig,
        splitter: &PacketSplitter,
    ) {
        if !cfg.servux.enabled || !cfg.servux.structures_enabled {
            return;
        }
        let tick = self.tick_counter.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
        let interval = cfg.servux.structures_update_interval.max(1);
        if !tick.is_multiple_of(interval) {
            return;
        }

        let players: Vec<u128> = self
            .registered
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .copied()
            .collect();
        if players.is_empty() {
            return;
        }

        let view_dist = host.server_view_distance().unwrap_or(10);
        let radius = (view_dist + cfg.servux.sync_radius_padding).clamp(2, 16);
        let timeout_ticks = cfg.servux.structures_timeout.max(40);

        for uuid in players {
            if splitter.is_blocked(uuid, CHANNEL_STRUCTURES) {
                continue;
            }
            let Some(player) = host.player(uuid) else {
                self.on_player_logged_out(uuid);
                continue;
            };
            if !permissions::has_perm(host, player, &SERVUX_STRUCTURES) {
                continue;
            }
            let Some(level) = player.level(host) else {
                continue;
            };
            let Some(dim_id) = player.dimension(host).map(|d| d.to_string()) else {
                continue;
            };
            let Some(pos) = player.entity().position(host) else {
                continue;
            };
            if !pos[0].is_finite() || !pos[2].is_finite() {
                continue;
            }
            let p_cx = (pos[0].floor() as i32).div_euclid(16);
            let p_cz = (pos[2].floor() as i32).div_euclid(16);

            let (min_y, height) = level.height(host).unwrap_or((-64, 384));
            let known: HashSet<(i32, i32)> = {
                let mut sent = self.sent_chunks.lock().unwrap_or_else(|e| e.into_inner());
                let entry = sent.entry(uuid).or_insert_with(|| (dim_id.clone(), HashMap::new()));
                if entry.0 != dim_id {
                    entry.0 = dim_id.clone();
                    entry.1.clear();
                } else {
                    entry.1.retain(|_, ts| tick.saturating_sub(*ts) < timeout_ticks);
                }
                entry.1.keys().copied().collect()
            };

            let mut list = Vec::new();
            let mut newly_sent = Vec::new();

            for dx in -radius..=radius {
                for dz in -radius..=radius {
                    let cx = p_cx.saturating_add(dx);
                    let cz = p_cz.saturating_add(dz);
                    let key = (cx, cz);
                    if known.contains(&key) {
                        continue;
                    }
                    let Some(cref) = level.chunk_ref(host, [cx, cz]) else {
                        continue;
                    };
                    if !cref.loaded(host) {
                        continue;
                    }
                    newly_sent.push(key);
                    collect_chunk_structures(host, level, cx, cz, min_y, height, cfg, &mut list);
                }
            }

            if !newly_sent.is_empty() {
                let mut sent = self.sent_chunks.lock().unwrap_or_else(|e| e.into_inner());
                let entry = sent.entry(uuid).or_insert_with(|| (dim_id.clone(), HashMap::new()));
                if entry.0 == dim_id {
                    for k in newly_sent {
                        entry.1.insert(k, tick);
                    }
                }
            }

            if !list.is_empty() {
                let mut root = Compound::new();
                root.insert("Structures".into(), Tag::List(list));
                let _ = splitter.send_split_compound(
                    host,
                    player,
                    CHANNEL_STRUCTURES,
                    S2C_STRUCTURE_DATA,
                    &root,
                );
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn collect_chunk_structures(
    host: &dyn Host,
    level: LevelRef,
    cx: i32,
    cz: i32,
    min_y: i32,
    height: i32,
    cfg: &AkaiConfig,
    out: &mut Vec<Tag>,
) {
    let base_x = cx * 16;
    let base_z = cz * 16;
    let y_samples = [
        (min_y + 16).min(min_y + height - 1),
        (min_y + height / 2).min(min_y + height - 1),
        (min_y + 96).min(min_y + height - 1),
        (min_y + 140).min(min_y + height - 1),
    ];

    let mut bounds_by_id: HashMap<String, [i32; 6]> = HashMap::new();
    for (ox, oz) in [(2, 2), (8, 8), (13, 13)] {
        let wx = base_x + ox;
        let wz = base_z + oz;
        for &wy in &y_samples {
            let Some(hits) = level.structures_at(host, [wx, wy, wz]) else {
                continue;
            };
            for hit in hits {
                if !hit.in_box && !hit.in_piece {
                    continue;
                }
                if !is_structure_allowed(&hit.structure, cfg) {
                    continue;
                }
                bounds_by_id
                    .entry(hit.structure)
                    .and_modify(|bb| {
                        bb[0] = bb[0].min(wx);
                        bb[1] = bb[1].min(wy);
                        bb[2] = bb[2].min(wz);
                        bb[3] = bb[3].max(wx + 1);
                        bb[4] = bb[4].max(wy + 1);
                        bb[5] = bb[5].max(wz + 1);
                    })
                    .or_insert([wx, wy, wz, wx + 1, wy + 1, wz + 1]);
            }
        }
    }

    for (structure_id, bb) in bounds_by_id {
        let mut child = Compound::new();
        set_str(&mut child, "id", &structure_id);
        child.insert("BB".into(), Tag::IntArray(bb.to_vec()));
        set_i32(&mut child, "O", 0);
        set_i32(&mut child, "GD", 0);

        let mut start = Compound::new();
        set_str(&mut start, "id", &structure_id);
        set_i32(&mut start, "ChunkX", cx);
        set_i32(&mut start, "ChunkZ", cz);
        set_i32(&mut start, "references", 0);
        start.insert("ExpandBox".into(), Tag::Byte(0));
        start.insert("Children".into(), Tag::List(vec![Tag::Compound(child)]));
        out.push(Tag::Compound(start));
    }
}

pub fn is_structure_allowed(structure_id: &str, cfg: &AkaiConfig) -> bool {
    if !cfg.servux.structures_whitelist.is_empty()
        && !cfg
            .servux
            .structures_whitelist
            .iter()
            .any(|s| s.eq_ignore_ascii_case(structure_id))
    {
        return false;
    }
    !cfg.servux
        .structures_blacklist
        .iter()
        .any(|s| s.eq_ignore_ascii_case(structure_id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn structure_whitelist_and_blacklist_filtering() {
        let mut cfg = AkaiConfig::default();
        assert!(!is_structure_allowed("minecraft:buried_treasure", &cfg));
        assert!(is_structure_allowed("minecraft:fortress", &cfg));

        cfg.servux.structures_whitelist = vec!["minecraft:fortress".to_string()];
        assert!(is_structure_allowed("minecraft:fortress", &cfg));
        assert!(!is_structure_allowed("minecraft:monument", &cfg));
    }
}
