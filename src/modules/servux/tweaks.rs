use std::collections::HashSet;
use std::sync::Mutex;

use mod_api::{Compound, PayloadBytes, PayloadId, PlayerRef, ServerHost, Tag};

use crate::config::AkaiConfig;
use crate::permissions::{self, SERVUX_TWEAKS};
use crate::util::nbt::{
    decode_servux_data_nbt, decode_vanilla_net_nbt, encode_vanilla_net_nbt, set_i32, set_str,
};
use crate::util::wire::{WireReader, WireWriter};

use super::entities::{send_block_entity_nbt, send_entity_nbt};
use super::packet_splitter::PacketSplitter;

pub const CHANNEL_TWEAKS: &str = "servux:tweaks";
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
pub struct TweaksProvider {
    registered: Mutex<HashSet<u128>>,
}

impl TweaksProvider {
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
            || !cfg.servux.tweaks_enabled
            || splitter.is_blocked(uuid, CHANNEL_TWEAKS)
        {
            return Ok(());
        }
        if !permissions::has_perm(host, player, &SERVUX_TWEAKS) {
            return Ok(());
        }

        let mut reader = WireReader::new(payload);
        let pkt_type = reader.read_varint()?;

        match pkt_type {
            C2S_METADATA_REQUEST => {
                let _ = decode_vanilla_net_nbt(&mut reader)?;
                splitter.reset_failures(uuid, CHANNEL_TWEAKS);
                self.registered
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(uuid);

                let mut meta = Compound::new();
                set_str(&mut meta, "name", "tweaks_data");
                set_str(&mut meta, "id", CHANNEL_TWEAKS);
                set_i32(&mut meta, "version", PROTOCOL_VERSION);
                set_str(&mut meta, "servux", "Akai-0.1.0");
                meta.insert(
                    "stackableShulkers".into(),
                    Tag::Byte(i8::from(cfg.servux.tweaks_stackable_shulkers)),
                );
                if cfg.servux.tweaks_stackable_shulkers {
                    set_i32(
                        &mut meta,
                        "stackableShulkersMax",
                        cfg.servux.tweaks_stackable_shulkers_max,
                    );
                }

                let mut w = WireWriter::with_capacity(128);
                w.write_varint(S2C_METADATA);
                w.write_bytes(&encode_vanilla_net_nbt(&meta)?);
                let _ = player.send_payload(
                    host,
                    &PayloadId(CHANNEL_TWEAKS.to_string()),
                    PayloadBytes(w.into_bytes()),
                );
            }
            C2S_UNREGISTER_REPLY => {
                let _ = decode_servux_data_nbt(&mut reader);
                self.on_player_logged_out(uuid);
            }
            C2S_BLOCK_ENTITY_REQUEST => {
                let pos = reader.read_block_pos()?;
                send_block_entity_nbt(
                    host,
                    player,
                    CHANNEL_TWEAKS,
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
                    CHANNEL_TWEAKS,
                    eid,
                    S2C_ENTITY_NBT_RESPONSE_SIMPLE,
                    S2C_NBT_RESPONSE_DATA,
                    splitter,
                )?;
            }
            C2S_NBT_RESPONSE_DATA => {
                let _ =
                    splitter.receive_compound_chunk(uuid, CHANNEL_TWEAKS, reader.read_rest())?;
            }
            _ => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tweaks_provider_tracks_and_clears_registration() {
        let provider = TweaksProvider::new();
        let uid = 0xBEEFu128;
        provider.registered.lock().unwrap().insert(uid);
        assert!(provider.registered.lock().unwrap().contains(&uid));
        provider.on_player_logged_out(uid);
        assert!(!provider.registered.lock().unwrap().contains(&uid));
    }
}
