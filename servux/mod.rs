pub mod entities;
pub mod hud;
pub mod litematics;
pub mod packet_splitter;
pub mod structures;
pub mod tweaks;

use std::sync::{Arc, OnceLock};

use mod_api::{
    IPayloadContext, IPayloadHandler, PayloadBytes, PayloadHandleError, PayloadId, Registrar,
    ServerHost,
};

use crate::config::{AkaiConfig, ConfigManager};

use entities::{CHANNEL_ENTITIES, EntitiesProvider};
use hud::{CHANNEL_HUD, HudProvider};
use litematics::{CHANNEL_LITEMATICS, LitematicsProvider};
use packet_splitter::PacketSplitter;
use structures::{CHANNEL_STRUCTURES, StructuresProvider};
use tweaks::{CHANNEL_TWEAKS, TweaksProvider};

/// Servux handshake version string matching upstream `servux-fabric-<mc>-<ver>` prefix
/// required by Tweakeroo / MiniHUD / Litematica 26.3 (`!servux.startsWith("servux-fabric-")`).
pub const SERVUX_MOD_STRING: &str = "servux-fabric-26.3-0.13.0-akai";

pub const ALL_SERVUX_CHANNELS: &[&str] = &[
    CHANNEL_STRUCTURES,
    CHANNEL_ENTITIES,
    CHANNEL_HUD,
    CHANNEL_LITEMATICS,
    CHANNEL_TWEAKS,
];

#[derive(Default)]
pub struct ServuxModule {
    config: OnceLock<Arc<ConfigManager>>,
    splitter: PacketSplitter,
    structures: StructuresProvider,
    entities: EntitiesProvider,
    hud: HudProvider,
    litematics: LitematicsProvider,
    tweaks: TweaksProvider,
}

impl ServuxModule {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn bind_config(&self, config: Arc<ConfigManager>) {
        let _ = self.config.set(config);
    }

    pub fn register_channels(self: &Arc<Self>, r: &mut dyn Registrar) {
        let mut handlers = r.payload_handlers();
        let mut ph = handlers.registrar("1");
        for &channel in ALL_SERVUX_CHANNELS {
            ph.play_raw(
                PayloadId(channel.to_string()),
                Some(Arc::new(ServuxChannelBridge {
                    servux: Arc::clone(self),
                    channel,
                })),
            );
        }
    }

    pub fn on_player_logged_out(&self, uuid: u128) {
        self.splitter.clear_player(uuid);
        self.structures.on_player_logged_out(uuid);
        self.entities.on_player_logged_out(uuid);
        self.hud.on_player_logged_out(uuid);
        self.litematics.on_player_logged_out(uuid);
        self.tweaks.on_player_logged_out(uuid);
    }

    pub fn on_tick_end(&self, host: &mut dyn ServerHost, cfg: &AkaiConfig) {
        self.splitter.evict_stale();
        if !cfg.servux.enabled {
            return;
        }
        self.structures.on_tick_end(host, cfg, &self.splitter);
        self.hud.on_tick_end(host, cfg, &self.splitter);
    }

    fn snapshot_config(&self) -> Arc<AkaiConfig> {
        self.config
            .get()
            .map(|m| m.snapshot())
            .unwrap_or_else(|| Arc::new(AkaiConfig::default()))
    }

    pub fn handle_channel_payload(
        &self,
        channel: &'static str,
        payload: &[u8],
        ctx: &mut dyn IPayloadContext,
    ) -> Result<(), PayloadHandleError> {
        let Ok(player) = ctx.player() else {
            return Ok(());
        };
        let uuid = player.uuid();
        let cfg = self.snapshot_config();
        let Ok(host) = ctx.server_host() else {
            return Ok(());
        };

        let result = match channel {
            CHANNEL_STRUCTURES => {
                self.structures
                    .handle_packet(host, player, payload, &cfg, &self.splitter)
            }
            CHANNEL_ENTITIES => {
                self.entities
                    .handle_packet(host, player, payload, &cfg, &self.splitter)
            }
            CHANNEL_HUD => {
                self.hud
                    .handle_packet(host, player, payload, &cfg, &self.splitter)
            }
            CHANNEL_LITEMATICS => {
                self.litematics
                    .handle_packet(host, player, payload, &cfg, &self.splitter)
            }
            CHANNEL_TWEAKS => {
                self.tweaks
                    .handle_packet(host, player, payload, &cfg, &self.splitter)
            }
            _ => Ok(()),
        };

        if let Err(err) = result {
            let allow_more = self.splitter.record_failure(uuid, channel);
            log::warn!(
                "Servux channel {channel} packet decode error (player={uuid:032x}, continue={allow_more}): {err}"
            );
        }
        Ok(())
    }
}

struct ServuxChannelBridge {
    servux: Arc<ServuxModule>,
    channel: &'static str,
}

impl IPayloadHandler for ServuxChannelBridge {
    fn handle(
        &self,
        payload: PayloadBytes,
        ctx: &mut dyn IPayloadContext,
    ) -> Result<(), PayloadHandleError> {
        self.servux
            .handle_channel_payload(self.channel, &payload.0, ctx)
    }
}
