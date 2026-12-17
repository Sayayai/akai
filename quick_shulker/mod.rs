pub mod bundling;
pub mod container_nbt;
pub mod menu_engine;
pub mod protocol;
pub mod registry;

use std::sync::{Arc, OnceLock};

use mod_api::{
    AnvilCraftPostEvent, ContainerClickEvent, Flow, Hand, IPayloadContext, IPayloadHandler,
    InteractionResult, ItemTossEvent, MenuClickedEvent, MenuClosedEvent, PayloadBytes,
    PayloadHandleError, PayloadId, PlayerRef, PlayerSwapHandsEvent, Registrar, RightClickItemEvent,
    ServerHost, StationClosingEvent,
};

use crate::config::{ConfigManager, QuickShulkerConfig};
use crate::permissions::{self, QUICKSHULKER_USE};

use bundling::PendingContainerQueue;
use menu_engine::{MenuManager, SourcePlace};
use protocol::ALL_QUICKSHULKER_CHANNELS;

#[derive(Default)]
pub struct QuickShulkerModule {
    config: OnceLock<Arc<ConfigManager>>,
    menus: MenuManager,
    pending_clicks: PendingContainerQueue,
}

impl QuickShulkerModule {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn bind_config(&self, config: Arc<ConfigManager>) {
        let _ = self.config.set(config);
    }

    pub fn register_channels(self: &Arc<Self>, r: &mut dyn Registrar) {
        let mut handlers = r.payload_handlers();
        let mut ph = handlers.registrar("1");
        for &channel in ALL_QUICKSHULKER_CHANNELS {
            let is_c2s = matches!(
                channel,
                protocol::CHANNEL_OPEN_SHULKER | protocol::CHANNEL_OPEN_CONTAINER_SHULKER
            );
            let handler: Option<Arc<dyn IPayloadHandler>> = if is_c2s {
                Some(Arc::new(QuickShulkerChannelBridge {
                    module: Arc::clone(self),
                    channel,
                }))
            } else {
                None
            };
            ph.play_raw(PayloadId(channel.to_string()), handler);
        }
    }

    pub fn on_player_logged_in(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        cfg: &QuickShulkerConfig,
    ) {
        protocol::send_login_policies(host, player, cfg);
    }

    fn snapshot_config(&self) -> QuickShulkerConfig {
        self.config
            .get()
            .map(|m| m.snapshot().quick_shulker.clone())
            .unwrap_or_default()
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
        let cfg = self.snapshot_config();
        let Ok(host) = ctx.server_host() else {
            return Ok(());
        };
        if let Err(err) =
            protocol::handle_c2s_payload(channel, payload, host, player, &cfg, &self.menus)
        {
            log::warn!("[akai] quickshulker channel {channel} decode error: {err}");
        }
        Ok(())
    }

    pub fn on_right_click_item(
        &self,
        host: &mut dyn ServerHost,
        event: &mut RightClickItemEvent<'_>,
        cfg: &QuickShulkerConfig,
    ) -> Flow {
        if !cfg.enabled || !cfg.right_click_in_hand {
            return Flow::Continue;
        }
        let Some(player) = host.player(event.click.player) else {
            return Flow::Continue;
        };
        if player.is_spectator(host).unwrap_or(false)
            || self.menus.has_any_open_window(player.uuid())
            || !permissions::has_perm(host, player, &QUICKSHULKER_USE)
        {
            return Flow::Continue;
        }
        if cfg.require_sneak_in_hand && !player.is_secondary_use_active(host).unwrap_or(false) {
            return Flow::Continue;
        }

        let inv_slot = match event.click.hand {
            Hand::Main => match player.selected_slot(host) {
                Some(s) => s as u32,
                None => return Flow::Continue,
            },
            Hand::Off => 40,
        };
        let source = SourcePlace::PlayerInv {
            player: player.uuid(),
            slot: inv_slot,
        };
        if self.menus.open_target(
            host,
            player,
            source,
            event.click.stack.clone(),
            cfg,
        ) {
            *event.cancellation_result = InteractionResult::SuccessServer;
            event.cancelled = true;
            return Flow::Cancel;
        }
        Flow::Continue
    }

    pub fn on_menu_clicked(
        &self,
        host: &mut dyn ServerHost,
        event: &MenuClickedEvent,
        cfg: &QuickShulkerConfig,
    ) {
        self.menus.on_menu_clicked(host, event, cfg);
    }

    pub fn on_menu_closed(
        &self,
        host: &mut dyn ServerHost,
        event: &MenuClosedEvent,
        cfg: &QuickShulkerConfig,
    ) {
        self.menus.on_menu_closed(host, event, cfg);
    }

    pub fn on_container_click(
        &self,
        host: &mut dyn ServerHost,
        event: &mut ContainerClickEvent<'_>,
        cfg: &QuickShulkerConfig,
    ) -> Flow {
        bundling::handle_container_click(host, event, cfg, &self.menus, &self.pending_clicks)
    }

    pub fn on_tick_end(&self, host: &mut dyn ServerHost, cfg: &QuickShulkerConfig) {
        bundling::flush_pending_actions(host, cfg, &self.menus, &self.pending_clicks);
    }

    pub fn on_station_closing(&self, event: &StationClosingEvent<'_>) {
        self.menus.on_station_closing(event);
    }

    pub fn on_anvil_craft_post(
        &self,
        host: &mut dyn ServerHost,
        event: &AnvilCraftPostEvent<'_>,
        cfg: &QuickShulkerConfig,
    ) {
        self.menus.on_anvil_craft_post(host, event, cfg);
    }

    pub fn on_item_toss(
        &self,
        host: &mut dyn ServerHost,
        event: &mut ItemTossEvent,
        cfg: &QuickShulkerConfig,
    ) -> Flow {
        self.menus.on_item_toss(host, event, cfg)
    }

    pub fn on_player_swap_hands(
        &self,
        host: &mut dyn ServerHost,
        event: &mut PlayerSwapHandsEvent<'_>,
        cfg: &QuickShulkerConfig,
    ) -> Flow {
        self.menus.on_swap_hands(host, event, cfg)
    }

    pub fn force_close_player(&self, host: &mut dyn ServerHost, uuid: u128) {
        self.pending_clicks.clear_player(uuid);
        self.menus.force_close_player(host, uuid);
    }

    pub fn on_player_logged_out(&self, uuid: u128) {
        self.pending_clicks.clear_player(uuid);
        self.menus.clear_player(uuid);
    }
}

struct QuickShulkerChannelBridge {
    module: Arc<QuickShulkerModule>,
    channel: &'static str,
}

impl IPayloadHandler for QuickShulkerChannelBridge {
    fn handle(
        &self,
        payload: PayloadBytes,
        ctx: &mut dyn IPayloadContext,
    ) -> Result<(), PayloadHandleError> {
        self.module.handle_channel_payload(self.channel, &payload.0, ctx)
    }
}
