use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use mod_api::{Compound, LevelRef, MobCategory, PayloadBytes, PayloadId, PlayerRef, ServerHost, Tag};

use crate::config::AkaiConfig;
use crate::permissions::{self, SERVUX_HUD, SERVUX_HUD_LOGGER, SERVUX_HUD_SEED, SERVUX_HUD_WEATHER};
use crate::util::nbt::{
    decode_servux_data_nbt, decode_vanilla_net_nbt, encode_servux_data_nbt, encode_vanilla_net_nbt,
    get_bool, set_i32, set_str,
};
use crate::util::wire::{WireReader, WireWriter};

use super::packet_splitter::{MAX_TOTAL_PER_PACKET_S2C, PacketSplitter};

pub const CHANNEL_HUD: &str = "servux:hud_metadata";
pub const PROTOCOL_VERSION: i32 = 3;

pub const S2C_METADATA: i32 = 1;
pub const C2S_METADATA_REQUEST: i32 = 2;
pub const S2C_SPAWN_DATA: i32 = 3;
pub const C2S_SPAWN_DATA_REQUEST: i32 = 4;
pub const S2C_WEATHER_TICK: i32 = 5;
pub const C2S_RECIPE_MANAGER_REQUEST: i32 = 6;
pub const S2C_DATA_LOGGER_TICK: i32 = 7;
pub const C2S_DATA_LOGGER_REQUEST: i32 = 8;
pub const C2S_UNREGISTER_REPLY: i32 = 9;
pub const S2C_NBT_RESPONSE_DATA: i32 = 11;

pub const MOB_CAP_CATEGORIES: &[(&str, MobCategory)] = &[
    ("monster", MobCategory::Monster),
    ("creature", MobCategory::Creature),
    ("ambient", MobCategory::Ambient),
    ("axolotls", MobCategory::Axolotls),
    ("underground_water_creature", MobCategory::UndergroundWaterCreature),
    ("water_creature", MobCategory::WaterCreature),
    ("water_ambient", MobCategory::WaterAmbient),
    ("misc", MobCategory::Misc),
];

#[derive(Default)]
pub struct HudProvider {
    registered: Mutex<HashSet<u128>>,
    /// Player UUID -> enabled loggers (`"tps"`, `"mob_caps"`).
    logger_subs: Mutex<HashMap<u128, Vec<&'static str>>>,
    last_weather: Mutex<Option<(bool, bool)>>,
    tick_counter: AtomicU64,
}

impl HudProvider {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn on_player_logged_out(&self, uuid: u128) {
        self.registered
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&uuid);
        self.logger_subs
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
        if !cfg.servux.enabled || !cfg.servux.hud_enabled || splitter.is_blocked(uuid, CHANNEL_HUD) {
            return Ok(());
        }
        if !permissions::has_perm(host, player, &SERVUX_HUD) {
            return Ok(());
        }

        let mut reader = WireReader::new(payload);
        let pkt_type = reader.read_varint()?;

        match pkt_type {
            C2S_METADATA_REQUEST => {
                let _ = decode_vanilla_net_nbt(&mut reader)?;
                self.registered
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(uuid);

                let meta = build_spawn_and_meta(host, player, cfg, true);
                let mut w = WireWriter::with_capacity(256);
                w.write_varint(S2C_METADATA);
                w.write_bytes(&encode_vanilla_net_nbt(&meta)?);
                let _ = player.send_payload(
                    host,
                    &PayloadId(CHANNEL_HUD.to_string()),
                    PayloadBytes(w.into_bytes()),
                );
                if permissions::has_perm(host, player, &SERVUX_HUD_WEATHER)
                    && let Some(overworld) = find_overworld(host)
                {
                    let raining = overworld.is_raining(host).unwrap_or(false);
                    let thundering = overworld.is_thundering(host).unwrap_or(false);
                    let mut weather_nbt = Compound::new();
                    weather_nbt.insert("isRaining".into(), Tag::Byte(i8::from(raining)));
                    weather_nbt.insert("isThundering".into(), Tag::Byte(i8::from(thundering)));
                    if let Ok(encoded) = encode_servux_data_nbt(&weather_nbt) {
                        let mut pkt = WireWriter::with_capacity(encoded.len() + 4);
                        pkt.write_varint(S2C_WEATHER_TICK);
                        pkt.write_bytes(&encoded);
                        let _ = player.send_payload(
                            host,
                            &PayloadId(CHANNEL_HUD.to_string()),
                            PayloadBytes(pkt.into_bytes()),
                        );
                    }
                }
            }
            C2S_SPAWN_DATA_REQUEST => {
                let _ = decode_servux_data_nbt(&mut reader)?;
                let spawn_nbt = build_spawn_and_meta(host, player, cfg, false);
                let mut w = WireWriter::with_capacity(256);
                w.write_varint(S2C_SPAWN_DATA);
                w.write_bytes(&encode_servux_data_nbt(&spawn_nbt)?);
                let _ = player.send_payload(
                    host,
                    &PayloadId(CHANNEL_HUD.to_string()),
                    PayloadBytes(w.into_bytes()),
                );
            }
            C2S_RECIPE_MANAGER_REQUEST => {
                let _ = decode_servux_data_nbt(&mut reader)?;
                let mut root = Compound::new();
                // Horizon exposes numeric recipe tokens; emit valid RecipeManager envelope cleanly.
                root.insert("RecipeManager".into(), Tag::List(Vec::new()));
                let _ = splitter.send_split_compound(
                    host,
                    player,
                    CHANNEL_HUD,
                    S2C_NBT_RESPONSE_DATA,
                    &root,
                );
            }
            C2S_DATA_LOGGER_REQUEST => {
                let req = decode_servux_data_nbt(&mut reader)?;
                if !cfg.servux.hud_loggers_enabled
                    || !permissions::has_perm(host, player, &SERVUX_HUD_LOGGER)
                {
                    return Ok(());
                }
                let mut subs = Vec::new();
                if cfg.servux.hud_tps_enabled && get_bool(&req, "tps").unwrap_or(false) {
                    subs.push("tps");
                }
                if cfg.servux.hud_mob_caps_enabled && get_bool(&req, "mob_caps").unwrap_or(false) {
                    subs.push("mob_caps");
                }
                let mut guard = self.logger_subs.lock().unwrap_or_else(|e| e.into_inner());
                if subs.is_empty() {
                    guard.remove(&uuid);
                } else {
                    guard.insert(uuid, subs);
                }
            }
            C2S_UNREGISTER_REPLY => {
                self.on_player_logged_out(uuid);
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
        if !cfg.servux.enabled || !cfg.servux.hud_enabled {
            return;
        }
        let tick = self.tick_counter.fetch_add(1, Ordering::Relaxed).wrapping_add(1);

        // 1. Periodic weather update to registered HUD clients
        if tick.is_multiple_of(cfg.servux.hud_update_interval.max(1)) {
            if let Some(overworld) = find_overworld(host) {
                let raining = overworld.is_raining(host).unwrap_or(false);
                let thundering = overworld.is_thundering(host).unwrap_or(false);
                let changed = {
                    let mut last = self.last_weather.lock().unwrap_or_else(|e| e.into_inner());
                    let prev = *last;
                    *last = Some((raining, thundering));
                    prev != Some((raining, thundering))
                };
                if changed {
                    let reg: Vec<u128> = self
                        .registered
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .iter()
                        .copied()
                        .collect();
                    if !reg.is_empty() {
                        let mut weather_nbt = Compound::new();
                        weather_nbt.insert("isRaining".into(), Tag::Byte(i8::from(raining)));
                        weather_nbt.insert("isThundering".into(), Tag::Byte(i8::from(thundering)));
                        if let Ok(encoded) = encode_servux_data_nbt(&weather_nbt) {
                            let mut pkt = WireWriter::with_capacity(encoded.len() + 4);
                            pkt.write_varint(S2C_WEATHER_TICK);
                            pkt.write_bytes(&encoded);
                            let packet_bytes = pkt.into_bytes();
                            for uuid in reg {
                                let Some(p) = host.player(uuid) else {
                                    self.on_player_logged_out(uuid);
                                    continue;
                                };
                                if permissions::has_perm(host, p, &SERVUX_HUD_WEATHER) {
                                    let _ = p.send_payload(
                                        host,
                                        &PayloadId(CHANNEL_HUD.to_string()),
                                        PayloadBytes(packet_bytes.clone()),
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }

        // 2. Data loggers (`tps` & `mob_caps`)
        if !cfg.servux.hud_loggers_enabled
            || !tick.is_multiple_of(cfg.servux.hud_logger_interval.max(1))
        {
            return;
        }
        let subs_snapshot: Vec<(u128, Vec<&'static str>)> = self
            .logger_subs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .map(|(u, l)| (*u, l.clone()))
            .collect();
        if subs_snapshot.is_empty() {
            return;
        }

        let need_tps = subs_snapshot.iter().any(|(_, l)| l.contains(&"tps"));
        let need_mob = subs_snapshot.iter().any(|(_, l)| l.contains(&"mob_caps"));

        let tps_nbt = need_tps.then(|| build_tps_compound(host));
        let mob_nbt = need_mob.then(|| build_mob_caps_compound(host));

        let mut encoded_cache: [Option<Vec<u8>>; 4] = [None, None, None, None];
        for (uuid, wants) in subs_snapshot {
            if splitter.is_blocked(uuid, CHANNEL_HUD) {
                continue;
            }
            let Some(player) = host.player(uuid) else {
                self.on_player_logged_out(uuid);
                continue;
            };
            if !permissions::has_perm(host, player, &SERVUX_HUD_LOGGER) {
                continue;
            }
            let mask = usize::from(wants.contains(&"tps") && tps_nbt.is_some())
                | (usize::from(wants.contains(&"mob_caps") && mob_nbt.is_some()) << 1);
            if mask == 0 {
                continue;
            }
            let packet = encoded_cache[mask].get_or_insert_with(|| {
                let mut out = Compound::new();
                if (mask & 1) != 0
                    && let Some(ref tps) = tps_nbt
                {
                    out.insert("tps".into(), Tag::Compound(tps.clone()));
                }
                if (mask & 2) != 0
                    && let Some(ref mob) = mob_nbt
                {
                    out.insert("mob_caps".into(), Tag::Compound(mob.clone()));
                }
                if let Ok(encoded) = encode_servux_data_nbt(&out)
                    && encoded.len().saturating_add(8) <= MAX_TOTAL_PER_PACKET_S2C
                {
                    let mut w = WireWriter::with_capacity(encoded.len() + 8);
                    w.write_varint(S2C_DATA_LOGGER_TICK);
                    w.write_bytes(&encoded);
                    w.into_bytes()
                } else {
                    Vec::new()
                }
            });
            if !packet.is_empty() {
                let _ = player.send_payload(
                    host,
                    &PayloadId(CHANNEL_HUD.to_string()),
                    PayloadBytes(packet.clone()),
                );
            }
        }
    }
}

fn find_overworld(host: &dyn ServerHost) -> Option<LevelRef> {
    let levels = host.levels().list_levels();
    levels
        .iter()
        .find(|lvl| {
            lvl.dimension()
                .id(host)
                .is_some_and(|id| id == "minecraft:overworld")
        })
        .copied()
        .or_else(|| levels.into_iter().next())
}

fn build_spawn_and_meta(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    cfg: &AkaiConfig,
    include_meta_header: bool,
) -> Compound {
    let mut nbt = Compound::new();
    if include_meta_header {
        set_str(&mut nbt, "name", "hud_data");
        set_str(&mut nbt, "id", CHANNEL_HUD);
        set_i32(&mut nbt, "version", PROTOCOL_VERSION);
        set_str(&mut nbt, "servux", super::SERVUX_MOD_STRING);
        if cfg.servux.hud_loggers_enabled && permissions::has_perm(host, player, &SERVUX_HUD_LOGGER) {
            let mut loggers = Compound::new();
            loggers.insert("tps".into(), Tag::Byte(i8::from(cfg.servux.hud_tps_enabled)));
            loggers.insert(
                "mob_caps".into(),
                Tag::Byte(i8::from(cfg.servux.hud_mob_caps_enabled)),
            );
            nbt.insert("Loggers".into(), Tag::Compound(loggers));
        }
    }

    if let Some(overworld) = find_overworld(host) {
        let dim_str = overworld
            .dimension()
            .id(host)
            .unwrap_or_else(|| "minecraft:overworld".to_string());
        if let Some(respawn) = overworld.respawn_data(host) {
            set_str(&mut nbt, "spawnDimension", &dim_str);
            set_i32(&mut nbt, "spawnPosX", respawn.pos[0]);
            set_i32(&mut nbt, "spawnPosY", respawn.pos[1]);
            set_i32(&mut nbt, "spawnPosZ", respawn.pos[2]);
        }
        // Strictly gate world seed on BOTH config and `SERVUX_HUD_SEED` permission.
        if cfg.servux.hud_share_seed
            && permissions::has_perm(host, player, &SERVUX_HUD_SEED)
            && let Some(seed) = overworld.seed(host)
        {
            nbt.insert("worldSeed".into(), Tag::Long(seed));
        }
    }
    nbt
}

fn build_tps_compound(host: &dyn ServerHost) -> Compound {
    let (target_rate_raw, mspt_raw) = host.tick_stats();
    let target_rate = if target_rate_raw.is_finite() && target_rate_raw > 0.0 {
        f64::from(target_rate_raw)
    } else {
        20.0
    };
    let target_mspt = 1000.0 / target_rate;
    let mspt = if mspt_raw.is_finite() && mspt_raw >= 0.0 {
        mspt_raw
    } else {
        target_mspt
    };
    let tps = (1000.0 / mspt.max(target_mspt)).clamp(0.0, target_rate);

    let mut c = Compound::new();
    c.insert("mspt".into(), Tag::Double(mspt.to_bits()));
    c.insert("tps".into(), Tag::Double(tps.to_bits()));
    c.insert("sprintTicks".into(), Tag::Long(0));
    c.insert("frozen".into(), Tag::Byte(0));
    c.insert("sprinting".into(), Tag::Byte(0));
    c.insert("stepping".into(), Tag::Byte(0));
    c
}

fn build_mob_caps_compound(host: &dyn ServerHost) -> Compound {
    let mut root = Compound::new();
    let levels = host.levels().list_levels();

    for level in levels {
        let Some(dim_id) = level.dimension().id(host) else {
            continue;
        };
        let Some(players) = level.online_players(host) else {
            continue;
        };
        if players.is_empty() {
            continue;
        }

        // Count unique loaded spawnable chunks around non-spectator players in this dimension (8-chunk radius = 17x17 = 289 chunks).
        let mut visited_chunks = HashSet::new();
        let mut spawnable_chunks = 0i32;
        for p in &players {
            if p.is_spectator(host).unwrap_or(false) {
                continue;
            }
            if let Some(pos) = p.entity().position(host) {
                let cx0 = (pos[0].floor() as i32).div_euclid(16);
                let cz0 = (pos[2].floor() as i32).div_euclid(16);
                for dx in -8..=8 {
                    for dz in -8..=8 {
                        let key = (cx0 + dx, cz0 + dz);
                        if visited_chunks.insert(key)
                            && level.can_spawn_entities_in_chunk(host, [key.0, key.1]).unwrap_or(false)
                        {
                            spawnable_chunks += 1;
                        }
                    }
                }
            }
        }
        if spawnable_chunks <= 0 {
            continue;
        }

        let limits = level.spawn_limits(host).unwrap_or_default();
        let mut counts = [0i32; 8];
        if let Some(entities) = level.all_entities(host) {
            for ent in entities {
                if let Some(cat) = ent.classification(host) {
                    let idx = category_ordinal(cat);
                    counts[idx] += 1;
                }
            }
        }

        let caps = encode_mob_cap_entry(
            &counts,
            spawnable_chunks,
            &limits,
            level.game_time(host).unwrap_or(0),
        );
        root.insert(dim_id.as_str().into(), Tag::Compound(caps));
    }
    root
}

pub fn category_ordinal(cat: MobCategory) -> usize {
    match cat {
        MobCategory::Monster => 0,
        MobCategory::Creature => 1,
        MobCategory::Ambient => 2,
        MobCategory::Axolotls => 3,
        MobCategory::UndergroundWaterCreature => 4,
        MobCategory::WaterCreature => 5,
        MobCategory::WaterAmbient => 6,
        MobCategory::Misc => 7,
        _ => 7,
    }
}

pub fn encode_mob_cap_entry(
    counts: &[i32; 8],
    spawnable_chunks: i32,
    limits: &mod_api::SpawnLimits,
    world_tick: i64,
) -> Compound {
    let limit_vals = [
        limits.monster as i32,
        limits.creature as i32,
        limits.ambient as i32,
        limits.axolotls as i32,
        limits.underground_water_creature as i32,
        limits.water_creature as i32,
        limits.water_ambient as i32,
        -1, // MobCategory::Misc has no cap
    ];

    let mut cap_list = Vec::with_capacity(8);
    for idx in 0..8 {
        let cap = if limit_vals[idx] < 0 {
            -1
        } else {
            ((limit_vals[idx] as i64 * spawnable_chunks as i64) / 289).max(0) as i32
        };
        let mut item = Compound::new();
        set_i32(&mut item, "current", counts[idx]);
        set_i32(&mut item, "cap", cap);
        cap_list.push(Tag::Compound(item));
    }

    let mut entry = Compound::new();
    set_i32(&mut entry, "cap_count", 8);
    entry.insert("cap_data".into(), Tag::List(cap_list));
    entry.insert("WorldTick".into(), Tag::Long(world_tick));
    entry
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::nbt::get_i32;

    #[test]
    fn mob_cap_encodes_all_eight_categories_with_vanilla_divisor() {
        let counts = [45, 8, 2, 0, 1, 3, 5, 12];
        let limits = mod_api::SpawnLimits::VANILLA;
        let entry = encode_mob_cap_entry(&counts, 289, &limits, 12_345);
        assert_eq!(get_i32(&entry, "cap_count"), Some(8));
        let Some(Tag::List(caps)) = entry.get(&"cap_data".into()) else {
            panic!("missing cap_data");
        };
        assert_eq!(caps.len(), 8);
        let Tag::Compound(monster) = &caps[0] else {
            panic!("bad monster cap");
        };
        assert_eq!(get_i32(monster, "current"), Some(45));
        assert_eq!(get_i32(monster, "cap"), Some(70));
        let Tag::Compound(misc) = &caps[7] else {
            panic!("bad misc cap");
        };
        assert_eq!(get_i32(misc, "current"), Some(12));
        assert_eq!(get_i32(misc, "cap"), Some(-1));
    }
}
