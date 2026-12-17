use std::collections::HashSet;
use std::sync::Mutex;

use mod_api::{BlockUpdateFlags, Compound, PayloadBytes, PayloadId, PlayerRef, ServerHost, Tag};

use crate::config::AkaiConfig;
use crate::permissions::{self, SERVUX_LITEMATICS, SERVUX_LITEMATICS_PASTE};
use crate::util::nbt::{
    decode_servux_data_nbt, decode_vanilla_net_nbt, encode_servux_data_nbt,
    encode_vanilla_net_nbt, get_compound, get_i32, get_list, get_str, set_i32, set_str,
};
use crate::util::wire::{WireReader, WireWriter};

use super::entities::{send_block_entity_nbt, send_entity_nbt};
use super::packet_splitter::PacketSplitter;

pub const CHANNEL_LITEMATICS: &str = "servux:litematics";
pub const PROTOCOL_VERSION: i32 = 2;

pub const S2C_METADATA: i32 = 1;
pub const C2S_METADATA_REQUEST: i32 = 2;
pub const C2S_BLOCK_ENTITY_REQUEST: i32 = 3;
pub const C2S_ENTITY_REQUEST: i32 = 4;
pub const S2C_BLOCK_NBT_RESPONSE_SIMPLE: i32 = 5;
pub const S2C_ENTITY_NBT_RESPONSE_SIMPLE: i32 = 6;
pub const C2S_BULK_ENTITY_NBT_REQUEST: i32 = 7;
pub const C2S_UNREGISTER_REPLY: i32 = 8;
pub const S2C_NBT_RESPONSE_DATA: i32 = 11;
pub const C2S_NBT_RESPONSE_DATA: i32 = 13;
pub const C2S_TASK_REQUEST: i32 = 14;
pub const S2C_TASK_RESPONSE: i32 = 15;
pub const C2S_TASK_CANCEL: i32 = 17;

const MAX_PASTE_BLOCKS_PER_PACKET: usize = 65_536;

#[derive(Default)]
pub struct LitematicsProvider {
    registered: Mutex<HashSet<u128>>,
}

impl LitematicsProvider {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn on_player_logged_out(&self, uuid: u128) {
        self.registered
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
        if !cfg.servux.enabled
            || !cfg.servux.litematics_enabled
            || splitter.is_blocked(uuid, CHANNEL_LITEMATICS)
        {
            return Ok(());
        }
        if !permissions::has_perm(host, player, &SERVUX_LITEMATICS) {
            return Ok(());
        }

        let mut reader = WireReader::new(payload);
        let pkt_type = reader.read_varint()?;

        match pkt_type {
            C2S_METADATA_REQUEST => {
                let _ = decode_vanilla_net_nbt(&mut reader)?;
                // Do not reset failure counts on repeated metadata handshakes.
                self.registered
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(uuid);

                let mut meta = Compound::new();
                set_str(&mut meta, "name", "litematic_data");
                set_str(&mut meta, "id", CHANNEL_LITEMATICS);
                set_i32(&mut meta, "version", PROTOCOL_VERSION);
                set_str(&mut meta, "servux", super::SERVUX_MOD_STRING);
                meta.insert("fixRailRotations".into(), Tag::Byte(1));
                meta.insert("fixStairMirror".into(), Tag::Byte(1));

                let mut w = WireWriter::with_capacity(128);
                w.write_varint(S2C_METADATA);
                w.write_bytes(&encode_vanilla_net_nbt(&meta)?);
                let _ = player.send_payload(
                    host,
                    &PayloadId(CHANNEL_LITEMATICS.to_string()),
                    PayloadBytes(w.into_bytes()),
                );
            }
            C2S_UNREGISTER_REPLY => {
                self.on_player_logged_out(uuid);
            }
            C2S_BLOCK_ENTITY_REQUEST => {
                let pos = reader.read_block_pos()?;
                send_block_entity_nbt(
                    host,
                    player,
                    CHANNEL_LITEMATICS,
                    pos,
                    S2C_BLOCK_NBT_RESPONSE_SIMPLE,
                    S2C_NBT_RESPONSE_DATA,
                    splitter,
                )?;
            }
            C2S_ENTITY_REQUEST => {
                let eid = reader.read_varint()?;
                send_entity_nbt(
                    host,
                    player,
                    CHANNEL_LITEMATICS,
                    eid,
                    S2C_ENTITY_NBT_RESPONSE_SIMPLE,
                    S2C_NBT_RESPONSE_DATA,
                    splitter,
                )?;
            }
            C2S_BULK_ENTITY_NBT_REQUEST => {
                let chunk_pos = reader.read_chunk_pos()?;
                let req = decode_servux_data_nbt(&mut reader)?;
                let y_range = get_i32(&req, "minY").zip(get_i32(&req, "maxY"));
                self.handle_bulk_entity_request(host, player, chunk_pos, y_range, splitter)?;
            }
            C2S_NBT_RESPONSE_DATA => {
                if !cfg.servux.litematics_paste_enabled
                    || !permissions::has_perm(host, player, &SERVUX_LITEMATICS_PASTE)
                {
                    return Ok(());
                }
                if let Some(compound) = splitter.receive_compound_chunk(
                    uuid,
                    CHANNEL_LITEMATICS,
                    reader.read_rest(),
                )? {
                    self.handle_task_compound(host, player, &compound, cfg, splitter)?;
                }
            }
            C2S_TASK_REQUEST => {
                let task_nbt = decode_servux_data_nbt(&mut reader)?;
                self.handle_task_compound(host, player, &task_nbt, cfg, splitter)?;
            }
            C2S_TASK_CANCEL => {
                splitter.clear_session(uuid, CHANNEL_LITEMATICS);
                let _ = decode_servux_data_nbt(&mut reader);
            }
            _ => {}
        }
        Ok(())
    }

    fn handle_bulk_entity_request(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        chunk_pos: [i32; 2],
        y_range: Option<(i32, i32)>,
        splitter: &PacketSplitter,
    ) -> Result<(), String> {
        let Some(level) = player.level(host) else {
            return Ok(());
        };
        let Some(p_pos) = player.entity().position(host) else {
            return Ok(());
        };
        if !p_pos[0].is_finite() || !p_pos[2].is_finite() {
            return Ok(());
        }
        let p_cx = (p_pos[0].floor() as i64).div_euclid(16);
        let p_cz = (p_pos[2].floor() as i64).div_euclid(16);
        let max_chunks = i64::from(host.server_view_distance().unwrap_or(10).clamp(2, 32) + 2);
        if (i64::from(chunk_pos[0]) - p_cx).abs() > max_chunks
            || (i64::from(chunk_pos[1]) - p_cz).abs() > max_chunks
        {
            return Ok(());
        }
        let Some(cref) = level.chunk_ref(host, chunk_pos) else {
            return Ok(());
        };
        if !cref.loaded(host) {
            return Ok(());
        }

        let (world_min_y, height) = level.height(host).unwrap_or((-64, 384));
        let world_max_y = world_min_y.saturating_add(height).saturating_sub(1);
        let (min_y, max_y) = match y_range {
            Some((lo, hi)) => {
                let (a, b) = (lo.min(hi), lo.max(hi));
                (
                    a.clamp(world_min_y, world_max_y),
                    b.clamp(world_min_y, world_max_y),
                )
            }
            None => (world_min_y, world_max_y),
        };
        let (Some(min_x), Some(min_z)) = (chunk_pos[0].checked_mul(16), chunk_pos[1].checked_mul(16)) else {
            return Ok(());
        };
        let (Some(max_x), Some(max_z)) = (min_x.checked_add(15), min_z.checked_add(15)) else {
            return Ok(());
        };

        const MAX_BULK_ENTRIES: usize = 512;
        let is_creative = player.is_creative(host).unwrap_or(false);
        let mut tile_list = Vec::new();
        if let Some(bes) = level.block_entities(host, [min_x, min_y, min_z], [max_x, max_y, max_z]) {
            for be_at in bes.into_iter().take(MAX_BULK_ENTRIES) {
                if !is_creative && matches!(
                    be_at.id.as_str(),
                    "minecraft:command_block" | "minecraft:structure_block" | "minecraft:jigsaw"
                ) {
                    continue;
                }
                if let Some(be_ref) = host.block_entity(level, be_at.pos)
                    && let Some(mut data) = be_ref.data(host)
                {
                    for secret in ["Lock", "LootTable", "LootTableSeed"] {
                        data.remove(&secret.into());
                    }
                    set_i32(&mut data, "x", be_at.pos[0]);
                    set_i32(&mut data, "y", be_at.pos[1]);
                    set_i32(&mut data, "z", be_at.pos[2]);
                    set_str(&mut data, "id", &be_at.id);
                    tile_list.push(Tag::Compound(data));
                }
            }
        }

        let mut entity_list = Vec::new();
        if let Some(entities) = level.entities_in(
            host,
            [f64::from(min_x), f64::from(min_y), f64::from(min_z)],
            [f64::from(min_x) + 16.0, f64::from(max_y) + 1.0, f64::from(min_z) + 16.0],
        ) {
            for ent in entities {
                if entity_list.len() >= MAX_BULK_ENTRIES {
                    break;
                }
                let eid = ent.id() as i32;
                let Some(kind_key) = ent.kind(host) else {
                    continue;
                };
                let kind_id = kind_key.id(host);
                if kind_id == "minecraft:player" {
                    continue;
                }
                if let Some(mut nbt) = ent.nbt(host) {
                    set_str(&mut nbt, "id", &kind_id);
                    relativize_entity_pos(
                        &mut nbt,
                        f64::from(min_x),
                        f64::from(min_y),
                        f64::from(min_z),
                        eid,
                    );
                    entity_list.push(Tag::Compound(nbt));
                }
            }
        }

        let mut reply = Compound::new();
        set_str(&mut reply, "Task", "BulkEntityReply");
        reply.insert("TileEntities".into(), Tag::List(tile_list));
        reply.insert("Entities".into(), Tag::List(entity_list));
        set_i32(&mut reply, "chunkX", chunk_pos[0]);
        set_i32(&mut reply, "chunkZ", chunk_pos[1]);

        splitter.send_split_compound(
            host,
            player,
            CHANNEL_LITEMATICS,
            S2C_NBT_RESPONSE_DATA,
            &reply,
        )
    }

    fn handle_task_compound(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        task_nbt: &Compound,
        cfg: &AkaiConfig,
        splitter: &PacketSplitter,
    ) -> Result<(), String> {
        let task_name = get_str(task_nbt, "Task").unwrap_or_default();
        if task_name == "BulkEntityRequest"
            && let (Some(cx), Some(cz)) = (get_i32(task_nbt, "chunkX"), get_i32(task_nbt, "chunkZ"))
        {
            let y_range = get_i32(task_nbt, "minY").zip(get_i32(task_nbt, "maxY"));
            return self.handle_bulk_entity_request(host, player, [cx, cz], y_range, splitter);
        }

        if !cfg.servux.litematics_paste_enabled
            || !permissions::has_perm(host, player, &SERVUX_LITEMATICS_PASTE)
        {
            return self.send_task_response(host, player, &task_name, false, "Paste permission denied");
        }
        if !player.is_creative(host).unwrap_or(false)
            || player.is_spectator(host).unwrap_or(true)
            || !player.may_build(host).unwrap_or(false)
        {
            return self.send_task_response(host, player, &task_name, false, "Player cannot build");
        }

        let Some(level) = player.level(host) else {
            return Ok(());
        };
        let Some(p_pos) = player.entity().position(host) else {
            return self.send_task_response(host, player, &task_name, false, "Player position unavailable");
        };
        if !p_pos.iter().all(|v| v.is_finite()) {
            return self.send_task_response(host, player, &task_name, false, "Invalid player position");
        }
        const MAX_PASTE_RANGE: f64 = 128.0;
        let (world_min_y, world_h) = level.height(host).unwrap_or((-64, 384));
        let world_max_y = world_min_y.saturating_add(world_h).saturating_sub(1);
        let in_paste_range = |x: i32, y: i32, z: i32| -> bool {
            y >= world_min_y
                && y <= world_max_y
                && (f64::from(x) + 0.5 - p_pos[0]).abs() <= MAX_PASTE_RANGE
                && (f64::from(z) + 0.5 - p_pos[2]).abs() <= MAX_PASTE_RANGE
        };

        let flags = BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS;
        let mut applied = 0usize;

        match task_name.as_str() {
            "LitematicaPaste" | "Paste" | "Fill" => {
                if let Some(blocks) = get_list(task_nbt, "Blocks") {
                    if blocks.len() > MAX_PASTE_BLOCKS_PER_PACKET {
                        return self.send_task_response(
                            host,
                            player,
                            &task_name,
                            false,
                            "Blocks list exceeds per-packet limit",
                        );
                    }
                    for entry in blocks {
                        let Tag::Compound(b) = entry else {
                            continue;
                        };
                        let (Some(x), Some(y), Some(z)) =
                            (get_i32(b, "x"), get_i32(b, "y"), get_i32(b, "z"))
                        else {
                            continue;
                        };
                        if !in_paste_range(x, y, z) {
                            continue;
                        }
                        let state_str = get_str(b, "BlockState")
                            .or_else(|| get_str(b, "Name"))
                            .unwrap_or_default();
                        if let Some(state) = host.block_state_id(&state_str)
                            && level.is_loaded(host, [x, y, z])
                            && level.set_block(host, [x, y, z], state, flags).is_ok()
                        {
                            applied += 1;
                        }
                    }
                } else if let (Some(p1), Some(p2)) =
                    (get_compound(task_nbt, "pos1"), get_compound(task_nbt, "pos2"))
                    && let (
                        Some(x1),
                        Some(y1),
                        Some(z1),
                        Some(x2),
                        Some(y2),
                        Some(z2),
                    ) = (
                        get_i32(p1, "x"),
                        get_i32(p1, "y"),
                        get_i32(p1, "z"),
                        get_i32(p2, "x"),
                        get_i32(p2, "y"),
                        get_i32(p2, "z"),
                    )
                {
                    let block_str = get_str(task_nbt, "BlockState")
                        .or_else(|| get_str(task_nbt, "Block"))
                        .unwrap_or_else(|| "minecraft:air".to_string());
                    if world_max_y < world_min_y {
                        return self.send_task_response(host, player, &task_name, false, "Invalid world height");
                    }
                    if let Some(state) = host.block_state_id(&block_str) {
                        let (minx, maxx) = (x1.min(x2), x1.max(x2));
                        let (miny, maxy) = (
                            y1.min(y2).clamp(world_min_y, world_max_y),
                            y1.max(y2).clamp(world_min_y, world_max_y),
                        );
                        let (minz, maxz) = (z1.min(z2), z1.max(z2));
                        if !in_paste_range(minx, miny, minz) || !in_paste_range(maxx, maxy, maxz) {
                            return self.send_task_response(
                                host,
                                player,
                                &task_name,
                                false,
                                "Fill region out of allowed range",
                            );
                        }
                        let dx = i128::from(maxx) - i128::from(minx) + 1;
                        let dy = i128::from(maxy) - i128::from(miny) + 1;
                        let dz = i128::from(maxz) - i128::from(minz) + 1;
                        let volume = dx.saturating_mul(dy).saturating_mul(dz);
                        if volume > MAX_PASTE_BLOCKS_PER_PACKET as i128 {
                            return self.send_task_response(
                                host,
                                player,
                                &task_name,
                                false,
                                "Fill volume exceeds per-packet limit",
                            );
                        }
                        'outer: for x in minx..=maxx {
                            for y in miny..=maxy {
                                for z in minz..=maxz {
                                    if applied >= MAX_PASTE_BLOCKS_PER_PACKET {
                                        break 'outer;
                                    }
                                    if level.is_loaded(host, [x, y, z])
                                        && level.set_block(host, [x, y, z], state, flags).is_ok()
                                    {
                                        applied += 1;
                                    }
                                }
                            }
                        }
                    }
                }
            }
            "Delete" => {
                if let (Some(p1), Some(p2)) =
                    (get_compound(task_nbt, "pos1"), get_compound(task_nbt, "pos2"))
                    && let (
                        Some(x1),
                        Some(y1),
                        Some(z1),
                        Some(x2),
                        Some(y2),
                        Some(z2),
                    ) = (
                        get_i32(p1, "x"),
                        get_i32(p1, "y"),
                        get_i32(p1, "z"),
                        get_i32(p2, "x"),
                        get_i32(p2, "y"),
                        get_i32(p2, "z"),
                    )
                    && world_max_y >= world_min_y
                    && let Some(air) = host.block_state_id("minecraft:air")
                {
                    let (minx, maxx) = (x1.min(x2), x1.max(x2));
                    let (miny, maxy) = (
                        y1.min(y2).clamp(world_min_y, world_max_y),
                        y1.max(y2).clamp(world_min_y, world_max_y),
                    );
                    let (minz, maxz) = (z1.min(z2), z1.max(z2));
                    if !in_paste_range(minx, miny, minz) || !in_paste_range(maxx, maxy, maxz) {
                        return self.send_task_response(
                            host,
                            player,
                            &task_name,
                            false,
                            "Delete region out of allowed range",
                        );
                    }
                    let dx = i128::from(maxx) - i128::from(minx) + 1;
                    let dy = i128::from(maxy) - i128::from(miny) + 1;
                    let dz = i128::from(maxz) - i128::from(minz) + 1;
                    let volume = dx.saturating_mul(dy).saturating_mul(dz);
                    if volume > MAX_PASTE_BLOCKS_PER_PACKET as i128 {
                        return self.send_task_response(
                            host,
                            player,
                            &task_name,
                            false,
                            "Delete volume exceeds per-packet limit",
                        );
                    }
                    'outer: for x in minx..=maxx {
                        for y in miny..=maxy {
                            for z in minz..=maxz {
                                if applied >= MAX_PASTE_BLOCKS_PER_PACKET {
                                    break 'outer;
                                }
                                if level.is_loaded(host, [x, y, z])
                                    && level.set_block(host, [x, y, z], air, flags).is_ok()
                                {
                                    applied += 1;
                                }
                            }
                        }
                    }
                }
            }
            _ => {
                return self.send_task_response(
                    host,
                    player,
                    &task_name,
                    false,
                    "Unknown litematics task",
                );
            }
        }

        self.send_task_response(
            host,
            player,
            &task_name,
            true,
            &format!("Applied {applied} block update(s)"),
        )
    }

    fn send_task_response(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        task_name: &str,
        ok: bool,
        message: &str,
    ) -> Result<(), String> {
        let mut resp = Compound::new();
        set_str(&mut resp, "Task", task_name);
        resp.insert("Success".into(), Tag::Byte(i8::from(ok)));
        set_str(&mut resp, "Message", message);

        let encoded = encode_servux_data_nbt(&resp)?;
        let mut w = WireWriter::with_capacity(encoded.len() + 8);
        w.write_varint(S2C_TASK_RESPONSE);
        w.write_bytes(&encoded);
        let _ = player.send_payload(
            host,
            &PayloadId(CHANNEL_LITEMATICS.to_string()),
            PayloadBytes(w.into_bytes()),
        );
        Ok(())
    }
}

pub fn relativize_entity_pos(
    entity_nbt: &mut Compound,
    chunk_min_x: f64,
    min_y: f64,
    chunk_min_z: f64,
    entity_id: i32,
) {
    set_i32(entity_nbt, "entityId", entity_id);
    let Some(Tag::List(pos_list)) = entity_nbt.get(&"Pos".into()) else {
        return;
    };
    if pos_list.len() < 3 {
        return;
    }
    let read_f64 = |tag: &Tag| -> f64 {
        match tag {
            Tag::Double(bits) => f64::from_bits(*bits),
            Tag::Float(bits) => f64::from(f32::from_bits(*bits)),
            Tag::Int(v) => f64::from(*v),
            _ => 0.0,
        }
    };
    let rx = read_f64(&pos_list[0]) - chunk_min_x;
    let ry = read_f64(&pos_list[1]) - min_y;
    let rz = read_f64(&pos_list[2]) - chunk_min_z;

    entity_nbt.insert(
        "Pos".into(),
        Tag::List(vec![
            Tag::Double(rx.to_bits()),
            Tag::Double(ry.to_bits()),
            Tag::Double(rz.to_bits()),
        ]),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bulk_entity_reply_relativizes_pos_and_sets_entity_id() {
        let mut ent = Compound::new();
        ent.insert(
            "Pos".into(),
            Tag::List(vec![
                Tag::Double(35.5_f64.to_bits()),
                Tag::Double(12.0_f64.to_bits()),
                Tag::Double((-14.25_f64).to_bits()),
            ]),
        );

        relativize_entity_pos(&mut ent, 32.0, -64.0, -16.0, 99);
        assert_eq!(get_i32(&ent, "entityId"), Some(99));
        let Some(Tag::List(rel)) = ent.get(&"Pos".into()) else {
            panic!("missing Pos");
        };
        let to_f64 = |t: &Tag| match t {
            Tag::Double(bits) => f64::from_bits(*bits),
            _ => panic!("not Double"),
        };
        assert!((to_f64(&rel[0]) - 3.5).abs() < 1e-9);
        assert!((to_f64(&rel[1]) - 76.0).abs() < 1e-9);
        assert!((to_f64(&rel[2]) - 1.75).abs() < 1e-9);
    }
}
