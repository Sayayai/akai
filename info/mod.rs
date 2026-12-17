pub mod tab_hud;

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use mod_api::{PlayerRef, ServerHost, Text};

use crate::config::InfoConfig;
use crate::util::i18n;

use tab_hud::{
    DimensionMobCaps, build_tab_footer, build_tab_header, compute_dimension_mobcaps, read_tps_mspt,
};

/// Dedicated server information display module (`info/`):
/// pushes Carpet-style TPS, MSPT, and per-dimension mobcap telemetry into each player's Tab list.
#[derive(Default)]
pub struct InfoModule {
    tick_counter: AtomicU64,
    was_enabled: AtomicBool,
    cached_mobcaps: Mutex<HashMap<String, DimensionMobCaps>>,
}

impl InfoModule {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn on_player_logged_in(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        cfg: &InfoConfig,
    ) {
        if !cfg.enabled {
            return;
        }
        self.was_enabled.store(true, Ordering::Relaxed);
        let (tps, mspt) = read_tps_mspt(host);
        let online_count = host.players().server_players().len().max(1);
        let header = build_tab_header(cfg);
        let dim = player.dimension(host).map(|d| d.to_string());
        let dim_caps = if cfg.show_mobcaps {
            let cached = self
                .cached_mobcaps
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            dim.as_deref().and_then(|d| cached.get(d).copied())
        } else {
            None
        };
        let lang = i18n::player_language(player.uuid());
        let footer = build_tab_footer(cfg, tps, mspt, dim_caps.as_ref(), online_count, &lang);
        let _ = player.tab_list(host, &header, &footer);
    }

    pub fn on_player_changed_dimension(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        cfg: &InfoConfig,
    ) {
        self.on_player_logged_in(host, player, cfg);
    }

    pub fn on_tick_end(&self, host: &mut dyn ServerHost, cfg: &InfoConfig) {
        if !cfg.enabled {
            // If previously enabled (e.g., disabled live via `/akai reload`), clear the Tab header/footer once.
            if self.was_enabled.swap(false, Ordering::Relaxed) {
                let empty = Text::literal("");
                for player in host.players().server_players() {
                    let _ = player.tab_list(host, &empty, &empty);
                }
            }
            return;
        }
        self.was_enabled.store(true, Ordering::Relaxed);

        let tick = self.tick_counter.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
        let interval = cfg.update_interval_ticks.max(1);
        if !tick.is_multiple_of(interval) {
            return;
        }

        let players = host.players().server_players();
        if players.is_empty() {
            let mut cached = self
                .cached_mobcaps
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if !cached.is_empty() {
                cached.clear();
            }
            return;
        }

        let (tps, mspt) = read_tps_mspt(host);
        let mobcaps = cfg
            .show_mobcaps
            .then(|| compute_dimension_mobcaps(host));
        if let Some(ref fresh) = mobcaps {
            *self
                .cached_mobcaps
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = fresh.clone();
        }
        let online_count = players.len();
        let header = build_tab_header(cfg);
        let mut footer_cache: HashMap<(Option<String>, bool), Text> = HashMap::new();

        for player in players {
            let dim = player.dimension(host).map(|d| d.to_string());
            let is_zh = if cfg.show_online_count {
                i18n::is_player_zh(player.uuid())
            } else {
                true
            };
            let cache_key = (dim, is_zh);
            let footer = footer_cache.entry(cache_key).or_insert_with_key(|(d, zh)| {
                let dim_caps = d
                    .as_deref()
                    .and_then(|dim_id| mobcaps.as_ref().and_then(|m| m.get(dim_id)));
                let lang = if *zh { "zh_cn" } else { "en_us" };
                build_tab_footer(cfg, tps, mspt, dim_caps, online_count, lang)
            });
            let _ = player.tab_list(host, &header, footer);
        }
    }
}
