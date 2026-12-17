use std::collections::HashSet;
use std::sync::Mutex;

use mod_api::{Compound, PayloadBytes, PayloadId, PlayerRef, ServerHost, Tag};

use crate::config::AkaiConfig;
use crate::permissions::{
    self, SERVUX_ENTITIES, SERVUX_ENTITIES_PLAYER_ENDER, SERVUX_ENTITIES_PLAYER_INV,
};
use crate::util::nbt::{
    decode_vanilla_net_nbt, encode_servux_data_nbt, encode_vanilla_net_nbt, set_i32, set_str,
};
use crate::util::wire::{WireReader, WireWriter};

use super::packet_splitter::{MAX_TOTAL_PER_PACKET_S2C, PacketSplitter};

pub const CHANNEL_ENTITIES: &str = "servux:entity_data";
pub const PROTOCOL_VERSION: i32 = 2;

pub const S2C_METADATA: i32 = 1;
pub const C2S_METADATA_REQUEST: i32 = 2;
pub const C2S_BLOCK_ENTITY_REQUEST: i32 = 3;
pub const C2S_ENTITY_REQUEST: i32 = 4;
pub const S2C_BLOCK_NBT_RESPONSE_SIMPLE: i32 = 5;
pub const S2C_ENTITY_NBT_RESPONSE_SIMPLE: i32 = 6;
pub const C2S_UNREGISTER_REPLY: i32 = 7;
pub const S2C_NBT_RESPONSE_DATA: i32 = 11;
pub const C2S_NBT_RESPONSE_DATA: i32 = 13;

#[derive(Default)]
pub struct EntitiesProvider {
    registered: Mutex<HashSet<u128>>,
}

impl EntitiesProvider {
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
            || !cfg.servux.entities_enabled
            || splitter.is_blocked(uuid, CHANNEL_ENTITIES)
        {
            return Ok(());
        }
        if !permissions::has_perm(host, player, &SERVUX_ENTITIES) {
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
                set_str(&mut meta, "name", "entity_data");
                set_str(&mut meta, "id", CHANNEL_ENTITIES);
                set_i32(&mut meta, "version", PROTOCOL_VERSION);
                set_str(&mut meta, "servux", super::SERVUX_MOD_STRING);

                let mut w = WireWriter::with_capacity(128);
                w.write_varint(S2C_METADATA);
                w.write_bytes(&encode_vanilla_net_nbt(&meta)?);
                let _ = player.send_payload(
                    host,
                    &PayloadId(CHANNEL_ENTITIES.to_string()),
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
                    CHANNEL_ENTITIES,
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
                    CHANNEL_ENTITIES,
                    eid,
                    S2C_ENTITY_NBT_RESPONSE_SIMPLE,
                    S2C_NBT_RESPONSE_DATA,
                    splitter,
                )?;
            }
            _ => {}
        }
        Ok(())
    }
}

fn max_query_dist_sq(host: &dyn ServerHost) -> f64 {
    let view_dist = host.server_view_distance().unwrap_or(10).clamp(2, 32);
    let blocks = f64::from((view_dist + 2) * 16);
    blocks * blocks
}

pub fn send_block_entity_nbt(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    channel: &str,
    pos: [i32; 3],
    simple_type: i32,
    split_type: i32,
    splitter: &PacketSplitter,
) -> Result<(), String> {
    let Some(level) = player.level(host) else {
        return Ok(());
    };
    if !level.is_loaded(host, pos) {
        return Ok(());
    }
    let Some(p_pos) = player.entity().position(host) else {
        return Ok(());
    };
    if !p_pos[0].is_finite() || !p_pos[2].is_finite() {
        return Ok(());
    }
    let dx = p_pos[0] - (f64::from(pos[0]) + 0.5);
    let dz = p_pos[2] - (f64::from(pos[2]) + 0.5);
    if dx * dx + dz * dz > max_query_dist_sq(host) {
        return Ok(());
    }
    let Some(be) = host.block_entity(level, pos) else {
        return Ok(());
    };
    let Some(kind) = be.kind(host) else {
        return Ok(());
    };
    let kind_id = kind.id(host);
    if !player.is_creative(host).unwrap_or(false)
        && matches!(
            kind_id.as_str(),
            "minecraft:command_block" | "minecraft:structure_block" | "minecraft:jigsaw"
        )
    {
        return Ok(());
    }
    let Some(mut data) = be.data(host) else {
        return Ok(());
    };
    for secret in ["Lock", "LootTable", "LootTableSeed"] {
        data.remove(&secret.into());
    }
    set_i32(&mut data, "x", pos[0]);
    set_i32(&mut data, "y", pos[1]);
    set_i32(&mut data, "z", pos[2]);
    set_str(&mut data, "id", &kind_id);

    let _ = (split_type, splitter);
    let nbt_bytes = encode_servux_data_nbt(&data)?;
    if nbt_bytes.len().saturating_add(16) > MAX_TOTAL_PER_PACKET_S2C {
        return Ok(());
    }
    // Upstream Servux always sends SIMPLE block entity responses directly (Tweakeroo 26.3
    // ServuxTweaksHandler does not decode S2C_NBT_RESPONSE_DATA type 11 for block responses).
    let mut w = WireWriter::with_capacity(nbt_bytes.len() + 16);
    w.write_varint(simple_type);
    w.write_block_pos(pos);
    w.write_bytes(&nbt_bytes);
    let _ = player.send_payload(host, &PayloadId(channel.to_string()), PayloadBytes(w.into_bytes()));
    Ok(())
}

pub fn send_entity_nbt(
    host: &mut dyn ServerHost,
    requester: PlayerRef,
    channel: &str,
    entity_id: i32,
    simple_type: i32,
    split_type: i32,
    splitter: &PacketSplitter,
) -> Result<(), String> {
    if entity_id < 0 {
        return Ok(());
    }
    let Some(req_level) = requester.level(host) else {
        return Ok(());
    };
    let Some(entity) = host.entity(entity_id as u32) else {
        return Ok(());
    };
    if entity.level(host) != Some(req_level) {
        return Ok(());
    }
    let (Some(req_pos), Some(ent_pos)) = (
        requester.entity().position(host),
        entity.position(host),
    ) else {
        return Ok(());
    };
    if !req_pos[0].is_finite()
        || !req_pos[2].is_finite()
        || !ent_pos[0].is_finite()
        || !ent_pos[2].is_finite()
    {
        return Ok(());
    }
    let dx = req_pos[0] - ent_pos[0];
    let dz = req_pos[2] - ent_pos[2];
    if dx * dx + dz * dz > max_query_dist_sq(host) {
        return Ok(());
    }
    let Some(kind) = entity.kind(host) else {
        return Ok(());
    };
    let Some(mut data) = entity.nbt(host) else {
        return Ok(());
    };
    let kind_id = kind.id(host);
    set_str(&mut data, "id", &kind_id);

    let requester_eid = requester.entity().id() as i32;
    if kind_id == "minecraft:player" && entity_id != requester_eid {
        if data.get(&"playerGameType".into()) == Some(&Tag::Int(3))
            && !requester.is_spectator(host).unwrap_or(false)
            && !requester.is_creative(host).unwrap_or(false)
        {
            return Ok(());
        }
        let allow_inv = permissions::has_perm(host, requester, &SERVUX_ENTITIES_PLAYER_INV);
        let allow_ec = permissions::has_perm(host, requester, &SERVUX_ENTITIES_PLAYER_ENDER);
        sanitize_other_player_nbt(&mut data, allow_inv, allow_ec);
    }

    let _ = (split_type, splitter);
    let nbt_bytes = encode_servux_data_nbt(&data)?;
    if nbt_bytes.len().saturating_add(16) > MAX_TOTAL_PER_PACKET_S2C {
        return Ok(());
    }
    let mut w = WireWriter::with_capacity(nbt_bytes.len() + 16);
    w.write_varint(simple_type);
    w.write_varint(entity_id);
    w.write_bytes(&nbt_bytes);
    let _ = requester.send_payload(
        host,
        &PayloadId(channel.to_string()),
        PayloadBytes(w.into_bytes()),
    );
    Ok(())
}

pub fn sanitize_other_player_nbt(data: &mut Compound, allow_inv: bool, allow_ender: bool) {
    if !allow_inv {
        data.insert("Inventory".into(), Tag::List(Vec::new()));
        for key in [
            "equipment",
            "ArmorItems",
            "HandItems",
            "SelectedItem",
            "ShoulderEntityLeft",
            "ShoulderEntityRight",
        ] {
            data.remove(&key.into());
        }
    }
    if !allow_ender {
        data.insert("EnderItems".into(), Tag::List(Vec::new()));
    }
    for key in [
        "RootVehicle",
        "respawn",
        "SpawnX",
        "SpawnY",
        "SpawnZ",
        "SpawnDimension",
        "LastDeathLocation",
        "entered_nether_pos",
        "recipeBook",
        "Pos",
        "Motion",
        "Rotation",
        "active_effects",
        "ActiveEffects",
        "abilities",
    ] {
        data.remove(&key.into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn privacy_filter_strips_player_inventory_and_ender_items() {
        let mut nbt = Compound::new();
        nbt.insert("Inventory".into(), Tag::List(vec![Tag::Int(1)]));
        nbt.insert("EnderItems".into(), Tag::List(vec![Tag::Int(2)]));
        nbt.insert("equipment".into(), Tag::Compound(Compound::new()));
        nbt.insert("respawn".into(), Tag::Compound(Compound::new()));
        nbt.insert("LastDeathLocation".into(), Tag::Compound(Compound::new()));
        nbt.insert("recipeBook".into(), Tag::Compound(Compound::new()));
        nbt.insert("Health".into(), Tag::Float(20.0_f32.to_bits()));

        sanitize_other_player_nbt(&mut nbt, false, false);
        assert_eq!(nbt.get(&"Inventory".into()), Some(&Tag::List(Vec::new())));
        assert_eq!(nbt.get(&"EnderItems".into()), Some(&Tag::List(Vec::new())));
        assert!(nbt.get(&"equipment".into()).is_none());
        assert!(nbt.get(&"respawn".into()).is_none());
        assert!(nbt.get(&"LastDeathLocation".into()).is_none());
        assert!(nbt.get(&"recipeBook".into()).is_none());
        assert!(nbt.get(&"Health".into()).is_some());
    }
}
