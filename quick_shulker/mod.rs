pub mod bundling;
pub mod container_nbt;
pub mod menu_engine;
pub mod registry;

use mod_api::{
    AnvilCraftPostEvent, ContainerClickEvent, Flow, Hand, InteractionResult, ItemTossEvent,
    MenuClickedEvent, MenuClosedEvent, PlayerSwapHandsEvent, RightClickItemEvent, ServerHost,
    StationClosingEvent,
};

use crate::config::QuickShulkerConfig;
use crate::permissions::{self, QUICKSHULKER_USE};

use bundling::PendingContainerQueue;
use menu_engine::{MenuManager, SourcePlace};

#[derive(Default)]
pub struct QuickShulkerModule {
    menus: MenuManager,
    pending_clicks: PendingContainerQueue,
}

impl QuickShulkerModule {
    pub fn new() -> Self {
        Self::default()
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
        if !permissions::has_perm(host, player, &QUICKSHULKER_USE) {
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

    pub fn on_player_logged_out(&self, uuid: u128) {
        self.pending_clicks.clear_player(uuid);
        self.menus.clear_player(uuid);
    }
}
