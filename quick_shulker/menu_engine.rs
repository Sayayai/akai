use std::collections::HashMap;
use std::sync::Mutex;

use mod_api::{
    AnvilCraftPostEvent, ContainerClickEvent, Flow, Host, HostTransaction, ItemPlace,
    ItemResource, ItemStack, ItemTossEvent, LevelRef, MenuClickedEvent, MenuClosedEvent,
    MenuReplace, PlayerRef, PlayerSwapHandsEvent, ServerHost, SoundSource, StationClosingEvent,
    Tag, Text,
};

use crate::config::QuickShulkerConfig;
use crate::util::crypto::SplitMix64;
use crate::util::text;

use super::container_nbt::{is_nested_forbidden, read_container_slots, write_container_slots};
use super::registry::{QuickTarget, classify_item, degraded_anvil_id};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SourcePlace {
    PlayerInv {
        player: u128,
        slot: u32,
    },
    EnderSlot {
        player: u128,
        slot: u32,
    },
    BlockSlot {
        level: LevelRef,
        pos: [i32; 3],
        slot: usize,
    },
    EntitySlot {
        entity: u32,
        slot: usize,
    },
}

impl SourcePlace {
    pub fn matches_player_inv(&self, uuid: u128, inv_slot: u32) -> bool {
        matches!(self, SourcePlace::PlayerInv { player, slot } if *player == uuid && *slot == inv_slot)
    }

    pub fn matches_ender(&self, uuid: u128, ec_slot: u32) -> bool {
        matches!(self, SourcePlace::EnderSlot { player, slot } if *player == uuid && *slot == ec_slot)
    }
}

#[derive(Clone, Debug)]
pub enum SessionKind {
    ShulkerBox,
    EnderChest,
}

impl SessionKind {
    pub fn rows(&self) -> u8 {
        3
    }

    pub fn usable_slots(&self) -> usize {
        27
    }

    pub fn total_chest_slots(&self) -> usize {
        27
    }
}

#[derive(Clone, Debug)]
pub struct VirtualSession {
    pub player: u128,
    pub window: i32,
    pub source: SourcePlace,
    pub expected_source: ItemStack,
    pub kind: SessionKind,
    pub container_slots: Vec<Option<ItemStack>>,
    pub drag_mode: Option<u8>,
    pub drag_slots: Vec<usize>,
}

#[derive(Clone, Debug)]
pub struct StationSession {
    pub player: u128,
    pub window: i32,
    pub source: SourcePlace,
    pub is_anvil: bool,
}

pub struct MenuManager {
    sessions: Mutex<HashMap<u128, VirtualSession>>,
    stations: Mutex<HashMap<u128, StationSession>>,
    rng: Mutex<SplitMix64>,
}

impl Default for MenuManager {
    fn default() -> Self {
        let seed = (crate::util::crypto::random_uuid() as u64) ^ 0xA4A1_5EED_0001;
        Self {
            sessions: Mutex::new(HashMap::new()),
            stations: Mutex::new(HashMap::new()),
            rng: Mutex::new(SplitMix64::new(seed)),
        }
    }
}

impl MenuManager {
    pub fn has_open_session(&self, uuid: u128) -> bool {
        self.sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key(&uuid)
    }

    pub fn is_source_open(&self, source: &SourcePlace) -> bool {
        self.sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .any(|s| &s.source == source)
    }

    fn is_source_open_by_other(&self, source: &SourcePlace, uuid: u128) -> bool {
        self.sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .any(|(&owner, s)| owner != uuid && &s.source == source)
    }

    pub fn force_close_player(&self, host: &mut dyn ServerHost, uuid: u128) {
        let had_session = self
            .sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&uuid)
            .is_some();
        let had_station = self
            .stations
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&uuid)
            .is_some();
        if had_session || had_station {
            host.close_menu(uuid);
        }
    }

    pub fn has_any_open_window(&self, uuid: u128) -> bool {
        self.has_open_session(uuid)
            || self
                .stations
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .contains_key(&uuid)
    }

    /// Handles a modded client (`quickshulkermore`) clicking/keybinding the already-open source slot.
    /// Returns `true` if the click was consumed (either closed via `right_click_close` or ignored).
    pub fn handle_source_reclick(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        source: &SourcePlace,
        cfg: &QuickShulkerConfig,
    ) -> bool {
        let uuid = player.uuid();
        let matches_session = {
            let guard = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
            guard.get(&uuid).is_some_and(|s| &s.source == source)
        };
        if !matches_session {
            let matches_station = {
                let guard = self.stations.lock().unwrap_or_else(|e| e.into_inner());
                guard.get(&uuid).is_some_and(|s| &s.source == source)
            };
            if !matches_station {
                return false;
            }
            if cfg.right_click_close {
                self.stations
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&uuid);
                host.close_menu(uuid);
                let _ = player.send_payload(
                    host,
                    &mod_api::PayloadId(super::protocol::CHANNEL_OPEN_INV.to_string()),
                    mod_api::PayloadBytes(Vec::new()),
                );
            }
            return true;
        }
        if cfg.right_click_close {
            let maybe = self
                .sessions
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&uuid);
            if let Some(mut session) = maybe {
                if !matches!(session.kind, SessionKind::EnderChest) {
                    let _ = persist_session(&mut session, host);
                }
                if cfg.play_sounds {
                    let sound = match session.kind {
                        SessionKind::EnderChest => "minecraft:block.ender_chest.close",
                        SessionKind::ShulkerBox => "minecraft:block.shulker_box.close",
                    };
                    let _ = player.play_sound(host, sound, SoundSource::Players, 0.7, 1.0);
                }
            }
            host.close_menu(uuid);
            let _ = player.send_payload(
                host,
                &mod_api::PayloadId(super::protocol::CHANNEL_OPEN_INV.to_string()),
                mod_api::PayloadBytes(Vec::new()),
            );
        }
        true
    }

    pub fn is_locked_player_slot(&self, uuid: u128, inv_slot: u32) -> bool {
        let guard = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(s) = guard.get(&uuid)
            && s.source.matches_player_inv(uuid, inv_slot)
        {
            return true;
        }
        drop(guard);
        let st = self.stations.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(s) = st.get(&uuid)
            && s.source.matches_player_inv(uuid, inv_slot)
        {
            return true;
        }
        false
    }

    pub fn clear_player(&self, uuid: u128) {
        self.sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&uuid);
        self.stations
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&uuid);
    }

    pub fn open_target(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        source: SourcePlace,
        source_stack: ItemStack,
        cfg: &QuickShulkerConfig,
    ) -> bool {
        let uuid = player.uuid();
        let Some(target) = classify_item(host, &source_stack, cfg) else {
            return false;
        };

        // Prevent opening a new QuickShulker window when clicking its own locked source slot if right_click_close is handled upstream.
        match target {
            QuickTarget::ShulkerBox { title_key } => {
                let fallback = crate::util::i18n::get_for_player(uuid, "quick_shulker.title.shulker_box");
                let display_title = source_stack
                    .display_name(host)
                    .unwrap_or_else(|| text::translatable_non_italic(title_key, fallback, Vec::new(), "white"));
                let contents = read_container_slots(&source_stack, host, 27);
                self.open_virtual_chest(
                    host,
                    player,
                    source,
                    source_stack,
                    SessionKind::ShulkerBox,
                    display_title,
                    contents,
                    "minecraft:block.shulker_box.open",
                    cfg.play_sounds,
                )
            }
            QuickTarget::EnderChest { title_key } => {
                let mut contents = vec![None; 27];
                if let Some(ec_slots) = player.ender_chest(host) {
                    for (idx, stack) in ec_slots {
                        if (idx as usize) < 27 {
                            contents[idx as usize] = Some(stack);
                        }
                    }
                }
                let fallback = crate::util::i18n::get_for_player(uuid, "quick_shulker.title.ender_chest");
                let display_title = text::translatable_non_italic(title_key, fallback, Vec::new(), "white");
                self.open_virtual_chest(
                    host,
                    player,
                    source,
                    source_stack,
                    SessionKind::EnderChest,
                    display_title,
                    contents,
                    "minecraft:block.ender_chest.open",
                    cfg.play_sounds,
                )
            }
            QuickTarget::Station {
                menu_id,
                keep_ids,
                input_slots,
                is_anvil,
            } => {
                let menu_keys = host.menu_keys();
                let Some(menu_key) = menu_keys.into_iter().find(|k| k.id(host) == menu_id) else {
                    log::warn!("QuickShulker workstation menu key not found: {menu_id}");
                    return false;
                };
                let mut keep = Vec::new();
                for keep_id in keep_ids {
                    if let Ok(parsed) = mod_api::Identifier::parse(keep_id)
                        && let Some(item_key) = host.item_key(&parsed)
                    {
                        keep.push(item_key);
                    }
                }
                let inputs = vec![None; input_slots];
                match player.open_station(host, menu_key, inputs, keep) {
                    Ok(Some(window)) => {
                        self.sessions
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .remove(&uuid);
                        self.stations.lock().unwrap_or_else(|e| e.into_inner()).insert(
                            uuid,
                            StationSession {
                                player: uuid,
                                window,
                                source,
                                is_anvil,
                            },
                        );
                        if cfg.play_sounds {
                            let sound = if is_anvil {
                                "minecraft:block.anvil.place"
                            } else {
                                "minecraft:item.book.page_turn"
                            };
                            let _ = player.play_sound(host, sound, SoundSource::Players, 0.5, 1.0);
                        }
                        true
                    }
                    Ok(None) => false,
                    Err(err) => {
                        log::debug!("QuickShulker open_station refused: {err:?}");
                        false
                    }
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn open_virtual_chest(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        source: SourcePlace,
        expected_source: ItemStack,
        kind: SessionKind,
        title: Text,
        items: Vec<Option<ItemStack>>,
        sound: &str,
        play_sounds: bool,
    ) -> bool {
        let uuid = player.uuid();
        if matches!(
            source,
            SourcePlace::BlockSlot { .. } | SourcePlace::EntitySlot { .. }
        ) && self.is_source_open_by_other(&source, uuid)
        {
            return false;
        }
        let rows = kind.rows();
        let Ok(Some(window)) = host.open_menu(uuid, rows, title, items.clone(), MenuReplace::CloseFirst)
        else {
            return false;
        };

        self.stations
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&uuid);
        self.sessions.lock().unwrap_or_else(|e| e.into_inner()).insert(
            uuid,
            VirtualSession {
                player: uuid,
                window,
                source,
                expected_source,
                kind,
                container_slots: items,
                drag_mode: None,
                drag_slots: Vec::new(),
            },
        );
        if play_sounds {
            let _ = player.play_sound(host, sound, SoundSource::Players, 0.7, 1.0);
        }
        true
    }

    pub fn on_menu_clicked(
        &self,
        host: &mut dyn ServerHost,
        event: &MenuClickedEvent,
        cfg: &QuickShulkerConfig,
    ) {
        let uuid = event.uuid;
        let maybe_session = {
            let mut guard = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
            match guard.get(&uuid) {
                Some(s) if s.window == event.window => guard.remove(&uuid),
                _ => None,
            }
        };
        let Some(mut session) = maybe_session else {
            return;
        };

        let Some(player) = host.player(uuid) else {
            return;
        };

        // Re-verify source item integrity before processing any click.
        if !verify_source_live(&session, host) {
            host.close_menu(uuid);
            return;
        }

        // Check right-click-close on locked source slot in player inventory portion.
        let total_chest = session.kind.total_chest_slots();
        let usable = session.kind.usable_slots();
        let Some(menu) = host.menu(uuid, event.window) else {
            return;
        };

        if event.slot >= 0
            && (event.slot as usize) >= total_chest
            && let Some(mod_api::MenuSlotBacking::Player(inv_idx)) =
                menu.slot_backing(host, event.slot as usize)
            && session.source.matches_player_inv(uuid, inv_idx as u32)
        {
            if cfg.right_click_close
                && event.mode == 0
                && event.button == 1
                && menu.carried(host).flatten().is_none()
            {
                if !matches!(session.kind, SessionKind::EnderChest) {
                    let _ = persist_session(&mut session, host);
                }
                if cfg.play_sounds {
                    let sound = match session.kind {
                        SessionKind::EnderChest => "minecraft:block.ender_chest.close",
                        SessionKind::ShulkerBox => "minecraft:block.shulker_box.close",
                    };
                    let _ = player.play_sound(host, sound, SoundSource::Players, 0.7, 1.0);
                }
                host.close_menu(uuid);
                let _ = player.send_payload(
                    host,
                    &mod_api::PayloadId(super::protocol::CHANNEL_OPEN_INV.to_string()),
                    mod_api::PayloadBytes(Vec::new()),
                );
                return;
            }
            // Source slot is locked; restore session and do nothing.
            self.sessions
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(uuid, session);
            return;
        }

        // For Swap mode (hotbar number keys or offhand 40), refuse if hotbar/offhand is the locked source slot!
        if event.mode == 2 {
            let swap_inv_slot = if event.button == 40 {
                Some(40u32)
            } else if (0..=8).contains(&event.button) {
                Some(event.button as u32)
            } else {
                None
            };
            if let Some(inv_slot) = swap_inv_slot
                && session.source.matches_player_inv(uuid, inv_slot)
            {
                self.sessions
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(uuid, session);
                return;
            }
        }

        // Sync live EnderChest items before applying click in case another viewer touched them.
        let mut needs_client_sync = false;
        if matches!(session.kind, SessionKind::EnderChest)
            && let Some(ec_slots) = player.ender_chest(host)
        {
            let mut fresh = vec![None; 27];
            for (idx, st) in ec_slots {
                if (idx as usize) < 27 {
                    fresh[idx as usize] = Some(st);
                }
            }
            if fresh != session.container_slots {
                session.container_slots = fresh;
                needs_client_sync = true;
            }
        }

        let mut inv_map: HashMap<u32, Option<ItemStack>> = HashMap::with_capacity(37);
        for i in 0..36u32 {
            inv_map.insert(i, None);
        }
        inv_map.insert(40, None);
        if let Some(live_inv) = player.inventory_slots(host) {
            for (idx, stack) in live_inv {
                inv_map.insert(idx, Some(stack));
            }
        }

        let mut cursor = menu.carried(host).flatten();
        let mut dirty_inv_slots: Vec<u32> = Vec::new();
        let mut container_dirty = false;
        let mut pending_drops: Vec<ItemStack> = Vec::new();
        let orig_cursor = cursor.clone();
        let old_container_slots = session.container_slots.clone();

        // Execute click state machine (collects drops instead of spawning immediately)
        let _ = usable;
        apply_click_with_drops(
            host,
            player,
            &mut session,
            &mut inv_map,
            &mut cursor,
            &mut dirty_inv_slots,
            &mut container_dirty,
            &mut pending_drops,
            event,
            cfg,
        );

        // Commit in strict anti-dupe order:
        // 1) Persist container changes FIRST; if persistence fails, abort before touching inventory/cursor/drops.
        if container_dirty {
            if !persist_session(&mut session, host) {
                session.container_slots = old_container_slots;
                host.close_menu(uuid);
                return;
            }
            needs_client_sync = true;
        }

        // 2) Apply cursor update via ItemPlace::PlayerCursor; on failure, roll back container!
        if cursor != orig_cursor {
            let cursor_place = ItemPlace::PlayerCursor { menu };
            let cursor_ok = host
                .transaction(|host, tx| {
                    if let Some(old_res) = cursor_place.resource(host) {
                        let old_amt = cursor_place.amount(host);
                        if old_amt > 0 {
                            cursor_place.extract(host, tx, &old_res, old_amt);
                        }
                    }
                    if let Some(ref next) = cursor {
                        let res = ItemResource::of(next);
                        let inserted =
                            ItemPlace::Strict(Box::new(ItemPlace::PlayerCursor { menu }))
                                .insert(host, tx, &res, next.count());
                        if inserted != next.count() {
                            return Err(());
                        }
                    }
                    Ok(())
                })
                .is_ok();
            if !cursor_ok {
                if container_dirty {
                    session.container_slots = old_container_slots;
                    let _ = persist_session(&mut session, host);
                }
                host.close_menu(uuid);
                return;
            }
        }

        // 3) Apply player inventory updates
        dirty_inv_slots.sort_unstable();
        dirty_inv_slots.dedup();
        for inv_slot in dirty_inv_slots {
            if let Some(updated) = inv_map.get(&inv_slot) {
                let _ = player.set_inventory_slot(host, inv_slot, updated.clone());
            }
        }

        // 4) Spawn any deferred world drops only after all storage writes succeeded
        for drop_item in pending_drops {
            let _ = player.drop_stack(host, drop_item, true);
        }

        if needs_client_sync {
            let _ = host.menu_set_items(uuid, event.window, session.container_slots.clone());
        }

        self.sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(uuid, session);
    }

    pub fn on_menu_closed(
        &self,
        host: &mut dyn ServerHost,
        event: &MenuClosedEvent,
        cfg: &QuickShulkerConfig,
    ) {
        let maybe_session = {
            let mut guard = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
            match guard.get(&event.uuid) {
                Some(s) if s.window == event.window => guard.remove(&event.uuid),
                _ => None,
            }
        };
        if let Some(mut session) = maybe_session {
            if !matches!(session.kind, SessionKind::EnderChest)
                && verify_source_live(&session, host)
            {
                let _ = persist_session(&mut session, host);
            }
            if cfg.play_sounds
                && let Some(player) = host.player(event.uuid)
            {
                let sound = match session.kind {
                    SessionKind::EnderChest => "minecraft:block.ender_chest.close",
                    SessionKind::ShulkerBox => "minecraft:block.shulker_box.close",
                };
                let _ = player.play_sound(host, sound, SoundSource::Players, 0.7, 1.0);
            }
        }
    }

    pub fn on_station_closing(&self, event: &StationClosingEvent<'_>) {
        let mut guard = self.stations.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(s) = guard.get(&event.player)
            && s.window == event.window
        {
            guard.remove(&event.player);
        }
    }

    pub fn on_anvil_craft_post(
        &self,
        host: &mut dyn ServerHost,
        event: &AnvilCraftPostEvent<'_>,
        cfg: &QuickShulkerConfig,
    ) {
        if !cfg.enabled || !cfg.anvil {
            return;
        }
        let maybe_station = self
            .stations
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&event.player)
            .cloned();
        let Some(station) = maybe_station else {
            return;
        };
        if !station.is_anvil {
            return;
        }
        let Some(player) = host.player(event.player) else {
            return;
        };
        if player.is_creative(host).unwrap_or(false) {
            return;
        }

        // 12% vanilla anvil degradation chance.
        let roll = {
            let mut rng = self.rng.lock().unwrap_or_else(|e| e.into_inner());
            rng.next_f64()
        };
        if roll >= 0.12 {
            if cfg.play_sounds {
                let _ = player.play_sound(
                    host,
                    "minecraft:block.anvil.use",
                    SoundSource::Players,
                    1.0,
                    1.0,
                );
            }
            return;
        }

        let Some(stack) = read_source_stack(&station.source, host) else {
            return;
        };
        let item_id = stack.item().id(host);
        let Some(next_opt) = degraded_anvil_id(&item_id) else {
            return;
        };

        match next_opt {
            Some(next_id) => {
                if let Some(next_stack) = rebuild_item_with_new_id(host, &stack, next_id) {
                    let _ = write_source_stack(&station.source, host, Some(next_stack));
                }
                if cfg.play_sounds {
                    let _ = player.play_sound(
                        host,
                        "minecraft:block.anvil.use",
                        SoundSource::Players,
                        1.0,
                        0.9,
                    );
                }
            }
            None => {
                // Consume 1 damaged anvil when broken.
                let replacement = if stack.count() > 1 {
                    let mut rem = stack.clone();
                    let _ = rem.set_count(stack.count() - 1);
                    Some(rem)
                } else {
                    None
                };
                let _ = write_source_stack(&station.source, host, replacement);
                if cfg.play_sounds {
                    let _ = player.play_sound(
                        host,
                        "minecraft:block.anvil.destroy",
                        SoundSource::Players,
                        1.0,
                        1.0,
                    );
                }
                self.stations
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&event.player);
                host.close_menu(event.player);
            }
        }
    }

    pub fn on_item_toss(
        &self,
        host: &mut dyn ServerHost,
        event: &mut ItemTossEvent,
        cfg: &QuickShulkerConfig,
    ) -> Flow {
        if !cfg.lock_source_slot {
            return Flow::Continue;
        }
        let Some(player) = host.player(event.player) else {
            return Flow::Continue;
        };
        if let Some(selected) = player.selected_slot(host)
            && self.is_locked_player_slot(event.player, selected as u32)
        {
            event.cancelled = true;
            return Flow::Cancel;
        }
        Flow::Continue
    }

    pub fn on_swap_hands(
        &self,
        host: &mut dyn ServerHost,
        event: &mut PlayerSwapHandsEvent<'_>,
        cfg: &QuickShulkerConfig,
    ) -> Flow {
        if !cfg.lock_source_slot {
            return Flow::Continue;
        }
        let Some(player) = host.player(event.player) else {
            return Flow::Continue;
        };
        let main_locked = player
            .selected_slot(host)
            .is_some_and(|s| self.is_locked_player_slot(event.player, s as u32));
        let off_locked = self.is_locked_player_slot(event.player, 40);
        if main_locked || off_locked {
            event.cancelled = true;
            return Flow::Cancel;
        }
        Flow::Continue
    }

    pub fn on_container_click_guard(
        &self,
        host: &mut dyn ServerHost,
        event: &mut ContainerClickEvent<'_>,
        cfg: &QuickShulkerConfig,
    ) -> Flow {
        if !cfg.lock_source_slot || !self.has_any_open_window(event.player) {
            return Flow::Continue;
        }
        let Some(player) = host.player(event.player) else {
            return Flow::Continue;
        };
        // Block hotbar/offhand SWAP (mode == 2) targeting the locked source slot.
        if event.mode == 2 {
            let swap_slot = match event.button {
                0..=8 => Some(event.button as u32),
                40 => Some(40),
                _ => None,
            };
            if let Some(s) = swap_slot
                && self.is_locked_player_slot(event.player, s)
            {
                event.cancelled = true;
                return Flow::Cancel;
            }
        }
        if let Some(inv_slot) = resolve_player_inv_slot_in_container(host, player, event.window, event.slot)
            && self.is_locked_player_slot(event.player, inv_slot)
        {
            event.cancelled = true;
            return Flow::Cancel;
        }
        Flow::Continue
    }
}

pub fn resolve_player_inv_slot_in_container(
    host: &dyn Host,
    player: PlayerRef,
    window: i32,
    slot: i32,
) -> Option<u32> {
    if slot < 0 {
        return None;
    }
    if window == 0 {
        return match slot {
            5..=8 => Some((39 - (slot - 5)) as u32),
            9..=35 => Some(slot as u32),
            36..=44 => Some((slot - 36) as u32),
            45 => Some(40),
            _ => None,
        };
    }
    if let Some(menu) = player.container_menu(host)
        && let Some(mod_api::MenuSlotBacking::Player(idx)) = menu.slot_backing(host, slot as usize)
    {
        return Some(idx as u32);
    }
    None
}

pub fn read_source_stack(source: &SourcePlace, host: &mut dyn ServerHost) -> Option<ItemStack> {
    match source {
        SourcePlace::PlayerInv { player, slot } => {
            let p = host.player(*player)?;
            let slots = p.inventory_slots(host)?;
            slots.into_iter().find(|(s, _)| s == slot).map(|(_, st)| st)
        }
        SourcePlace::EnderSlot { player, slot } => {
            let p = host.player(*player)?;
            let slots = p.ender_chest(host)?;
            slots.into_iter().find(|(s, _)| s == slot).map(|(_, st)| st)
        }
        SourcePlace::BlockSlot { level, pos, slot } => ItemPlace::BlockEntity {
            level: *level,
            pos: *pos,
            side: None,
            slot: *slot,
        }
        .stack(host),
        SourcePlace::EntitySlot { entity, slot } => ItemPlace::EntitySlot {
            entity: *entity,
            slot: *slot,
        }
        .stack(host),
    }
}

pub fn write_source_stack(
    source: &SourcePlace,
    host: &mut dyn ServerHost,
    new_stack: Option<ItemStack>,
) -> bool {
    match source {
        SourcePlace::PlayerInv { player, slot } => {
            let Some(p) = host.player(*player) else {
                return false;
            };
            p.set_inventory_slot(host, *slot, new_stack).is_ok()
        }
        SourcePlace::EnderSlot { player, slot } => {
            let Some(p) = host.player(*player) else {
                return false;
            };
            p.set_ender_chest_slot(host, *slot, new_stack).is_ok()
        }
        SourcePlace::BlockSlot { level, pos, slot } => {
            let place = ItemPlace::BlockEntity {
                level: *level,
                pos: *pos,
                side: None,
                slot: *slot,
            };
            replace_item_place(place, host, new_stack)
        }
        SourcePlace::EntitySlot { entity, slot } => {
            let place = ItemPlace::EntitySlot {
                entity: *entity,
                slot: *slot,
            };
            replace_item_place(place, host, new_stack)
        }
    }
}

fn replace_item_place(
    place: ItemPlace,
    host: &mut dyn ServerHost,
    new_stack: Option<ItemStack>,
) -> bool {
    host.transaction(|host, tx| {
        if let Some(old_res) = place.resource(host) {
            let old_amt = place.amount(host);
            if old_amt > 0 && place.extract(host, tx, &old_res, old_amt) != old_amt {
                return Err(());
            }
        }
        if let Some(ref stack) = new_stack {
            let res = ItemResource::of(stack);
            let strict = ItemPlace::Strict(Box::new(place));
            if strict.insert(host, tx, &res, stack.count()) != stack.count() {
                return Err(());
            }
        }
        Ok(())
    })
    .is_ok()
}

fn canonical_slot_eq(a: Option<&ItemStack>, b: Option<&ItemStack>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(x), Some(y)) => x.count() == y.count() && stacks_mergeable(x, y),
        _ => false,
    }
}

fn verify_source_live(session: &VirtualSession, host: &mut dyn ServerHost) -> bool {
    // Enforce same-dimension and <= 8 block interaction radius for world containers/entities.
    match session.source {
        SourcePlace::BlockSlot { level, pos, .. } => {
            let Some(player) = host.player(session.player) else {
                return false;
            };
            if player.entity().level(host) != Some(level) {
                return false;
            }
            if let Some(p_pos) = player.entity().position(host) {
                let dx = p_pos[0] - (f64::from(pos[0]) + 0.5);
                let dy = p_pos[1] - (f64::from(pos[1]) + 0.5);
                let dz = p_pos[2] - (f64::from(pos[2]) + 0.5);
                let dist_sq = dx * dx + dy * dy + dz * dz;
                if !(dist_sq.is_finite() && dist_sq <= 64.0) {
                    return false;
                }
            } else {
                return false;
            }
        }
        SourcePlace::EntitySlot { entity, .. } => {
            let Some(player) = host.player(session.player) else {
                return false;
            };
            let Some(ent_ref) = host.entity(entity) else {
                return false;
            };
            if !ent_ref.added_to_level(host)
                || player.entity().level(host) != ent_ref.level(host)
            {
                return false;
            }
            if let (Some(p_pos), Some(e_pos)) = (player.entity().position(host), ent_ref.position(host)) {
                let dx = p_pos[0] - e_pos[0];
                let dy = p_pos[1] - e_pos[1];
                let dz = p_pos[2] - e_pos[2];
                let dist_sq = dx * dx + dy * dy + dz * dz;
                if !(dist_sq.is_finite() && dist_sq <= 64.0) {
                    return false;
                }
            } else {
                return false;
            }
        }
        SourcePlace::PlayerInv { .. } | SourcePlace::EnderSlot { .. } => {}
    }

    let Some(live) = read_source_stack(&session.source, host) else {
        return false;
    };
    if matches!(session.kind, SessionKind::EnderChest) {
        return live.item() == session.expected_source.item() && live.count() > 0;
    }
    if live == session.expected_source {
        return true;
    }
    // Horizon / Minecraft 26.3 can normalize DataComponents on round-trip writeback.
    // Verify identity + canonical 27-slot contents so valid sessions are never closed prematurely
    // while still rejecting external tampering or shulker swaps.
    if live.item() != session.expected_source.item()
        || live.count() != session.expected_source.count()
        || live.display_name(host) != session.expected_source.display_name(host)
    {
        return false;
    }
    let live_slots = read_container_slots(&live, host, 27);
    let expected_slots = read_container_slots(&session.expected_source, host, 27);
    live_slots.len() == expected_slots.len()
        && live_slots
            .iter()
            .zip(expected_slots.iter())
            .all(|(a, b)| canonical_slot_eq(a.as_ref(), b.as_ref()))
}

fn persist_session(session: &mut VirtualSession, host: &mut dyn ServerHost) -> bool {
    match session.kind {
        SessionKind::ShulkerBox => {
            if !verify_source_live(session, host) {
                return false;
            }
            let mut next = session.expected_source.clone();
            if write_container_slots(&mut next, host, &session.container_slots, 27).is_err() {
                return false;
            }
            if !write_source_stack(&session.source, host, Some(next.clone())) {
                return false;
            }
            // Re-read the post-roundtrip stack stored by Minecraft so `expected_source` matches
            // any server-side DataComponent normalization on subsequent clicks.
            session.expected_source = read_source_stack(&session.source, host).unwrap_or(next);
            true
        }
        SessionKind::EnderChest => {
            let Some(player) = host.player(session.player) else {
                return false;
            };
            for (idx, stack) in session.container_slots.iter().take(27).enumerate() {
                let _ = player.set_ender_chest_slot(host, idx as u32, stack.clone());
            }
            true
        }
    }
}

fn rebuild_item_with_new_id(
    host: &dyn Host,
    old: &ItemStack,
    new_id: &str,
) -> Option<ItemStack> {
    let mut nbt = old.to_nbt(host)?;
    nbt.insert("id".into(), Tag::String(new_id.into()));
    ItemStack::from_nbt(host, &nbt)
}

pub fn effective_max_stack(host: &dyn Host, stack: &ItemStack) -> u32 {
    if let Some(comps) = stack.components()
        && let Some(tag) = comps.as_nbt().get(&"minecraft:max_stack_size".into())
    {
        match tag {
            Tag::Byte(v) if *v > 0 => return *v as u32,
            Tag::Short(v) if *v > 0 => return *v as u32,
            Tag::Int(v) if *v > 0 => return *v as u32,
            _ => {}
        }
    }
    host.max_stack_size(stack.item()).unwrap_or(64).max(1)
}

pub fn stacks_mergeable(a: &ItemStack, b: &ItemStack) -> bool {
    a.item() == b.item()
        && a.damage() == b.damage()
        && a.damage_component() == b.damage_component()
        && a.components().map(|c| c.as_nbt()).filter(|n| !n.is_empty())
            == b.components().map(|c| c.as_nbt()).filter(|n| !n.is_empty())
}

#[derive(Clone, Copy)]
enum SlotTarget {
    Container(usize),
    PlayerInv(u32),
}

fn map_menu_slot(
    session: &VirtualSession,
    slot: i32,
) -> Option<SlotTarget> {
    if slot < 0 {
        return None;
    }
    let idx = slot as usize;
    let total_chest = session.kind.total_chest_slots();
    if idx < total_chest {
        if idx < session.kind.usable_slots() {
            Some(SlotTarget::Container(idx))
        } else {
            None
        }
    } else {
        let rel = idx - total_chest;
        if rel < 27 {
            Some(SlotTarget::PlayerInv((rel + 9) as u32))
        } else if rel < 36 {
            Some(SlotTarget::PlayerInv((rel - 27) as u32))
        } else {
            None
        }
    }
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
fn apply_click(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    session: &mut VirtualSession,
    inv_map: &mut HashMap<u32, Option<ItemStack>>,
    cursor: &mut Option<ItemStack>,
    dirty_inv_slots: &mut Vec<u32>,
    container_dirty: &mut bool,
    event: &MenuClickedEvent,
    cfg: &QuickShulkerConfig,
) {
    let mut drops = Vec::new();
    apply_click_with_drops(
        host,
        player,
        session,
        inv_map,
        cursor,
        dirty_inv_slots,
        container_dirty,
        &mut drops,
        event,
        cfg,
    );
    for d in drops {
        let _ = player.drop_stack(host, d, true);
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_click_with_drops(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    session: &mut VirtualSession,
    inv_map: &mut HashMap<u32, Option<ItemStack>>,
    cursor: &mut Option<ItemStack>,
    dirty_inv_slots: &mut Vec<u32>,
    container_dirty: &mut bool,
    pending_drops: &mut Vec<ItemStack>,
    event: &MenuClickedEvent,
    cfg: &QuickShulkerConfig,
) {
    let usable = session.kind.usable_slots();
    let enforce_nesting = matches!(session.kind, SessionKind::ShulkerBox) && cfg.prevent_nesting;

    // Handle quick-craft drag state cleanly (ClickType.QUICK_CRAFT == 5)
    if event.mode == 5 {
        let drag_op = (event.button & 3) as u8;
        let drag_type = ((event.button >> 2) & 3) as u8;
        match drag_op {
            0 => {
                session.drag_mode = Some(drag_type);
                session.drag_slots.clear();
            }
            1 => {
                if event.slot >= 0
                    && session.drag_slots.len() < 63
                    && map_menu_slot(session, event.slot).is_some()
                {
                    let s = event.slot as usize;
                    if !session.drag_slots.contains(&s) {
                        session.drag_slots.push(s);
                    }
                }
            }
            2 => {
                if let (Some(mode), Some(cur_stack)) = (session.drag_mode.take(), cursor.clone()) {
                    let raw_slots = std::mem::take(&mut session.drag_slots);
                    let slots: Vec<usize> = raw_slots
                        .into_iter()
                        .filter(|&s| match map_menu_slot(session, s as i32) {
                            Some(SlotTarget::Container(_)) => {
                                !is_nested_forbidden(&cur_stack, host, enforce_nesting)
                            }
                            Some(SlotTarget::PlayerInv(inv_s)) => {
                                !session.source.matches_player_inv(session.player, inv_s)
                            }
                            None => false,
                        })
                        .collect();
                    distribute_drag(
                        host,
                        session,
                        inv_map,
                        cursor,
                        dirty_inv_slots,
                        container_dirty,
                        mode,
                        &slots,
                    );
                }
                session.drag_slots.clear();
            }
            _ => {
                session.drag_mode = None;
                session.drag_slots.clear();
            }
        }
        return;
    }
    session.drag_mode = None;
    session.drag_slots.clear();

    // Outside click (-999): drop from cursor (deferred until commit succeeds)
    if event.slot == -999 {
        if event.mode == 0 && let Some(cur) = cursor.clone() {
            if event.button == 0 {
                *cursor = None;
                pending_drops.push(cur);
            } else if event.button == 1 {
                let mut drop_one = cur.clone();
                let _ = drop_one.set_count(1);
                if cur.count() > 1 {
                    let mut rem = cur;
                    let _ = rem.set_count(rem.count() - 1);
                    *cursor = Some(rem);
                } else {
                    *cursor = None;
                }
                pending_drops.push(drop_one);
            }
        }
        return;
    }

    let Some(target) = map_menu_slot(session, event.slot) else {
        return;
    };

    if let SlotTarget::PlayerInv(inv_slot) = target
        && session.source.matches_player_inv(session.player, inv_slot)
    {
        return;
    }

    let read_target = |t: SlotTarget,
                       session: &VirtualSession,
                       inv: &HashMap<u32, Option<ItemStack>>|
     -> Option<ItemStack> {
        match t {
            SlotTarget::Container(c) => session.container_slots.get(c).cloned().flatten(),
            SlotTarget::PlayerInv(i) => inv.get(&i).cloned().flatten(),
        }
    };

    let write_target = |t: SlotTarget,
                        val: Option<ItemStack>,
                        session: &mut VirtualSession,
                        inv: &mut HashMap<u32, Option<ItemStack>>,
                        dirty_inv: &mut Vec<u32>,
                        c_dirty: &mut bool| {
        match t {
            SlotTarget::Container(c) => {
                if c < session.container_slots.len() {
                    session.container_slots[c] = val;
                    *c_dirty = true;
                }
            }
            SlotTarget::PlayerInv(i) => {
                inv.insert(i, val);
                dirty_inv.push(i);
            }
        }
    };

    match event.mode {
        // ClickType.PICKUP
        0 => {
            let slot_stack = read_target(target, session, inv_map);
            let is_container = matches!(target, SlotTarget::Container(_));
            if event.button == 0 {
                match (cursor.clone(), slot_stack) {
                    (None, Some(s)) => {
                        *cursor = Some(s);
                        write_target(target, None, session, inv_map, dirty_inv_slots, container_dirty);
                    }
                    (Some(cur), None) => {
                        if is_container && is_nested_forbidden(&cur, host, enforce_nesting) {
                            return;
                        }
                        *cursor = None;
                        write_target(
                            target,
                            Some(cur),
                            session,
                            inv_map,
                            dirty_inv_slots,
                            container_dirty,
                        );
                    }
                    (Some(cur), Some(s)) => {
                        if is_container && is_nested_forbidden(&cur, host, enforce_nesting) {
                            return;
                        }
                        if stacks_mergeable(&cur, &s) {
                            let max = effective_max_stack(host, &s);
                            let space = max.saturating_sub(s.count());
                            let moved = cur.count().min(space);
                            if moved > 0 {
                                let mut next_slot = s;
                                let _ = next_slot.set_count(next_slot.count() + moved);
                                write_target(
                                    target,
                                    Some(next_slot),
                                    session,
                                    inv_map,
                                    dirty_inv_slots,
                                    container_dirty,
                                );
                                if cur.count() > moved {
                                    let mut rem = cur;
                                    let _ = rem.set_count(rem.count() - moved);
                                    *cursor = Some(rem);
                                } else {
                                    *cursor = None;
                                }
                            }
                        } else {
                            *cursor = Some(s);
                            write_target(
                                target,
                                Some(cur),
                                session,
                                inv_map,
                                dirty_inv_slots,
                                container_dirty,
                            );
                        }
                    }
                    (None, None) => {}
                }
            } else if event.button == 1 {
                match (cursor.clone(), slot_stack) {
                    (None, Some(s)) => {
                        let take = s.count().div_ceil(2);
                        let left = s.count() - take;
                        let mut taken = s.clone();
                        let _ = taken.set_count(take);
                        *cursor = Some(taken);
                        if left > 0 {
                            let mut rem = s;
                            let _ = rem.set_count(left);
                            write_target(
                                target,
                                Some(rem),
                                session,
                                inv_map,
                                dirty_inv_slots,
                                container_dirty,
                            );
                        } else {
                            write_target(
                                target,
                                None,
                                session,
                                inv_map,
                                dirty_inv_slots,
                                container_dirty,
                            );
                        }
                    }
                    (Some(cur), None) => {
                        if is_container && is_nested_forbidden(&cur, host, enforce_nesting) {
                            return;
                        }
                        let mut place_one = cur.clone();
                        let _ = place_one.set_count(1);
                        write_target(
                            target,
                            Some(place_one),
                            session,
                            inv_map,
                            dirty_inv_slots,
                            container_dirty,
                        );
                        if cur.count() > 1 {
                            let mut rem = cur;
                            let _ = rem.set_count(rem.count() - 1);
                            *cursor = Some(rem);
                        } else {
                            *cursor = None;
                        }
                    }
                    (Some(cur), Some(s)) => {
                        if is_container && is_nested_forbidden(&cur, host, enforce_nesting) {
                            return;
                        }
                        if stacks_mergeable(&cur, &s) {
                            let max = effective_max_stack(host, &s);
                            if s.count() < max {
                                let mut next = s;
                                let _ = next.set_count(next.count() + 1);
                                write_target(
                                    target,
                                    Some(next),
                                    session,
                                    inv_map,
                                    dirty_inv_slots,
                                    container_dirty,
                                );
                                if cur.count() > 1 {
                                    let mut rem = cur;
                                    let _ = rem.set_count(rem.count() - 1);
                                    *cursor = Some(rem);
                                } else {
                                    *cursor = None;
                                }
                            }
                        } else {
                            *cursor = Some(s);
                            write_target(
                                target,
                                Some(cur),
                                session,
                                inv_map,
                                dirty_inv_slots,
                                container_dirty,
                            );
                        }
                    }
                    (None, None) => {}
                }
            }
        }
        // ClickType.QUICK_MOVE (Shift-click)
        1 => {
            let Some(mut moving) = read_target(target, session, inv_map) else {
                return;
            };
            let orig_count = moving.count();
            let mut remaining = orig_count;
            match target {
                SlotTarget::Container(_) => {
                    // Move into player inv: hotbar reverse (8..=0) then main inv reverse (35..=9)
                    let mut order: Vec<u32> = (0..=8).rev().chain((9..=35).rev()).collect();
                    order.retain(|s| !session.source.matches_player_inv(session.player, *s));
                    // Pass 1: merge stacks
                    for inv_s in &order {
                        if remaining == 0 {
                            break;
                        }
                        if let Some(Some(existing)) = inv_map.get(inv_s)
                            && stacks_mergeable(&moving, existing)
                        {
                            let max = effective_max_stack(host, existing);
                            let space = max.saturating_sub(existing.count());
                            let add = remaining.min(space);
                            if add > 0 {
                                let mut next = existing.clone();
                                let _ = next.set_count(next.count() + add);
                                inv_map.insert(*inv_s, Some(next));
                                dirty_inv_slots.push(*inv_s);
                                remaining -= add;
                            }
                        }
                    }
                    // Pass 2: empty slots
                    if remaining > 0 {
                        for inv_s in &order {
                            if remaining == 0 {
                                break;
                            }
                            if inv_map.get(inv_s).and_then(|v| v.as_ref()).is_none() {
                                let mut placed = moving.clone();
                                let _ = placed.set_count(remaining);
                                inv_map.insert(*inv_s, Some(placed));
                                dirty_inv_slots.push(*inv_s);
                                remaining = 0;
                            }
                        }
                    }
                    if remaining != orig_count {
                        let next_src = if remaining > 0 {
                            let _ = moving.set_count(remaining);
                            Some(moving)
                        } else {
                            None
                        };
                        write_target(
                            target,
                            next_src,
                            session,
                            inv_map,
                            dirty_inv_slots,
                            container_dirty,
                        );
                    }
                }
                SlotTarget::PlayerInv(_) => {
                    if is_nested_forbidden(&moving, host, enforce_nesting) {
                        return;
                    }
                    // Pass 1: merge into existing stacks 0..usable
                    for c in 0..usable {
                        if remaining == 0 {
                            break;
                        }
                        if let Some(existing) = session.container_slots[c].clone()
                            && stacks_mergeable(&moving, &existing)
                        {
                            let max = effective_max_stack(host, &existing);
                            let space = max.saturating_sub(existing.count());
                            let add = remaining.min(space);
                            if add > 0 {
                                let mut next = existing;
                                let _ = next.set_count(next.count() + add);
                                session.container_slots[c] = Some(next);
                                *container_dirty = true;
                                remaining -= add;
                            }
                        }
                    }
                    // Pass 2: empty slots 0..usable
                    if remaining > 0 {
                        for c in 0..usable {
                            if remaining == 0 {
                                break;
                            }
                            if session.container_slots[c].is_none() {
                                let mut placed = moving.clone();
                                let _ = placed.set_count(remaining);
                                session.container_slots[c] = Some(placed);
                                *container_dirty = true;
                                remaining = 0;
                            }
                        }
                    }
                    if remaining != orig_count {
                        let next_src = if remaining > 0 {
                            let _ = moving.set_count(remaining);
                            Some(moving)
                        } else {
                            None
                        };
                        write_target(
                            target,
                            next_src,
                            session,
                            inv_map,
                            dirty_inv_slots,
                            container_dirty,
                        );
                    }
                }
            }
        }
        // ClickType.SWAP (hotbar 0..=8 or offhand 40)
        2 => {
            let swap_inv = if event.button == 40 {
                40u32
            } else if (0..=8).contains(&event.button) {
                event.button as u32
            } else {
                return;
            };
            if session.source.matches_player_inv(session.player, swap_inv) {
                return;
            }
            let a = read_target(target, session, inv_map);
            let b = inv_map.get(&swap_inv).cloned().flatten();
            if matches!(target, SlotTarget::Container(_))
                && let Some(ref b_stack) = b
                && is_nested_forbidden(b_stack, host, enforce_nesting)
            {
                return;
            }
            write_target(target, b, session, inv_map, dirty_inv_slots, container_dirty);
            inv_map.insert(swap_inv, a);
            dirty_inv_slots.push(swap_inv);
        }
        // ClickType.CLONE (creative middle click)
        3 => {
            if player.is_creative(host).unwrap_or(false)
                && cursor.is_none()
                && let Some(mut s) = read_target(target, session, inv_map)
            {
                let max = effective_max_stack(host, &s);
                let _ = s.set_count(max);
                *cursor = Some(s);
            }
        }
        // ClickType.THROW (Q / Ctrl+Q)
        4 => {
            if cursor.is_some() {
                return;
            }
            let Some(mut s) = read_target(target, session, inv_map) else {
                return;
            };
            if event.button == 1 {
                write_target(target, None, session, inv_map, dirty_inv_slots, container_dirty);
                pending_drops.push(s);
            } else if event.button == 0 {
                let mut one = s.clone();
                let _ = one.set_count(1);
                if s.count() > 1 {
                    let _ = s.set_count(s.count() - 1);
                    write_target(
                        target,
                        Some(s),
                        session,
                        inv_map,
                        dirty_inv_slots,
                        container_dirty,
                    );
                } else {
                    write_target(target, None, session, inv_map, dirty_inv_slots, container_dirty);
                }
                pending_drops.push(one);
            }
        }
        // ClickType.PICKUP_ALL (double click)
        6 => {
            if event.button != 0 {
                return;
            }
            let Some(mut cur) = cursor.clone() else {
                return;
            };
            let max = effective_max_stack(host, &cur);
            if cur.count() >= max {
                return;
            }
            // Vanilla two-pass rule: collect partial stacks first, then full stacks.
            for full_pass in [false, true] {
                for c in 0..usable {
                    if cur.count() >= max {
                        break;
                    }
                    let take = match session.container_slots[c].as_ref() {
                        Some(existing)
                            if (existing.count() == max) == full_pass
                                && stacks_mergeable(&cur, existing) =>
                        {
                            existing.count().min(max - cur.count())
                        }
                        _ => continue,
                    };
                    let _ = cur.set_count(cur.count() + take);
                    if let Some(existing) = session.container_slots[c].as_mut() {
                        if existing.count() > take {
                            let _ = existing.set_count(existing.count() - take);
                        } else {
                            session.container_slots[c] = None;
                        }
                    }
                    *container_dirty = true;
                }
                for inv_s in
                    (0..36u32).filter(|s| !session.source.matches_player_inv(session.player, *s))
                {
                    if cur.count() >= max {
                        break;
                    }
                    let take = match inv_map.get(&inv_s).and_then(|o| o.as_ref()) {
                        Some(existing)
                            if (existing.count() == max) == full_pass
                                && stacks_mergeable(&cur, existing) =>
                        {
                            existing.count().min(max - cur.count())
                        }
                        _ => continue,
                    };
                    let _ = cur.set_count(cur.count() + take);
                    if let Some(Some(existing)) = inv_map.get_mut(&inv_s) {
                        if existing.count() > take {
                            let _ = existing.set_count(existing.count() - take);
                        } else {
                            inv_map.insert(inv_s, None);
                        }
                    }
                    dirty_inv_slots.push(inv_s);
                }
            }
            *cursor = Some(cur);
        }
        _ => {}
    }
}

#[allow(clippy::too_many_arguments)]
fn distribute_drag(
    host: &dyn Host,
    session: &mut VirtualSession,
    inv_map: &mut HashMap<u32, Option<ItemStack>>,
    cursor: &mut Option<ItemStack>,
    dirty_inv_slots: &mut Vec<u32>,
    container_dirty: &mut bool,
    mode: u8,
    slots: &[usize],
) {
    let Some(mut cur) = cursor.clone() else {
        return;
    };
    if slots.is_empty() {
        return;
    }
    let per_slot = match mode {
        0 => (cur.count() / (slots.len() as u32)).max(1),
        1 => 1,
        _ => return,
    };
    let mut remaining = cur.count();
    for &raw_slot in slots {
        if remaining == 0 {
            break;
        }
        let Some(target) = map_menu_slot(session, raw_slot as i32) else {
            continue;
        };
        let existing = match target {
            SlotTarget::Container(c) => session.container_slots.get(c).cloned().flatten(),
            SlotTarget::PlayerInv(i) => inv_map.get(&i).cloned().flatten(),
        };
        let add = match existing {
            None => per_slot.min(remaining).min(effective_max_stack(host, &cur)),
            Some(ref ex) if stacks_mergeable(&cur, ex) => {
                let max = effective_max_stack(host, ex);
                per_slot.min(remaining).min(max.saturating_sub(ex.count()))
            }
            Some(_) => 0,
        };
        if add == 0 {
            continue;
        }
        let next = match existing {
            None => {
                let mut s = cur.clone();
                let _ = s.set_count(add);
                Some(s)
            }
            Some(mut ex) => {
                let _ = ex.set_count(ex.count() + add);
                Some(ex)
            }
        };
        match target {
            SlotTarget::Container(c) => {
                session.container_slots[c] = next;
                *container_dirty = true;
            }
            SlotTarget::PlayerInv(i) => {
                inv_map.insert(i, next);
                dirty_inv_slots.push(i);
            }
        }
        remaining -= add;
    }
    *cursor = if remaining > 0 {
        let _ = cur.set_count(remaining);
        Some(cur)
    } else {
        None
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::prelude::{ItemsHost, PlayersHost};
    use mod_api::{Identifier, testing::FakeHost};

    fn setup_host() -> FakeHost {
        let mut host = FakeHost::new();
        let _ = host.registries.resolve_items([
            Identifier::parse("minecraft:shulker_box").unwrap(),
            Identifier::parse("minecraft:red_shulker_box").unwrap(),
            Identifier::parse("minecraft:stone").unwrap(),
            Identifier::parse("minecraft:diamond").unwrap(),
            Identifier::parse("minecraft:apple").unwrap(),
            Identifier::parse("minecraft:ender_chest").unwrap(),
        ]);
        host
    }

    fn item(host: &FakeHost, id: &str, count: u32) -> ItemStack {
        let key = host.item_key(&Identifier::parse(id).unwrap()).unwrap();
        ItemStack::new(key, count).unwrap()
    }

    fn fake_player(host: &mut FakeHost, uuid: u128) -> PlayerRef {
        let level = host.level.level();
        host.players.join(uuid, (uuid & 0xFFFF) as u32 + 1, level);
        host.player(uuid).expect("joined fake player")
    }

    fn make_session(host: &FakeHost, uuid: u128, source_slot: u32) -> VirtualSession {
        VirtualSession {
            player: uuid,
            window: 7,
            source: SourcePlace::PlayerInv {
                player: uuid,
                slot: source_slot,
            },
            expected_source: item(host, "minecraft:shulker_box", 1),
            kind: SessionKind::ShulkerBox,
            container_slots: vec![None; 27],
            drag_mode: None,
            drag_slots: Vec::new(),
        }
    }

    fn click_ev(uuid: u128, slot: i32, button: i32, mode: i32) -> MenuClickedEvent {
        MenuClickedEvent {
            uuid,
            window: 7,
            slot,
            button,
            mode,
        }
    }

    #[test]
    fn map_menu_slot_maps_container_main_and_hotbar_correctly() {
        let host = setup_host();
        let session = make_session(&host, 1, 0);
        assert!(matches!(map_menu_slot(&session, 0), Some(SlotTarget::Container(0))));
        assert!(matches!(map_menu_slot(&session, 26), Some(SlotTarget::Container(26))));
        assert!(matches!(map_menu_slot(&session, 27), Some(SlotTarget::PlayerInv(9))));
        assert!(matches!(map_menu_slot(&session, 53), Some(SlotTarget::PlayerInv(35))));
        assert!(matches!(map_menu_slot(&session, 54), Some(SlotTarget::PlayerInv(0))));
        assert!(matches!(map_menu_slot(&session, 62), Some(SlotTarget::PlayerInv(8))));
        assert!(map_menu_slot(&session, -1).is_none());
        assert!(map_menu_slot(&session, 63).is_none());
    }

    #[test]
    fn left_click_pick_place_merge_and_swap() {
        let mut host = setup_host();
        let uuid = 0xAA01u128;
        let player = fake_player(&mut host, uuid);
        let cfg = QuickShulkerConfig::default();
        let mut session = make_session(&host, uuid, 0);
        session.container_slots[0] = Some(item(&host, "minecraft:stone", 20));
        session.container_slots[1] = Some(item(&host, "minecraft:diamond", 5));

        let mut inv = HashMap::new();
        let mut cursor = None;
        let mut dirty_inv = Vec::new();
        let mut dirty_c = false;

        // Pick up 20 stone from slot 0
        apply_click(&mut host, player, &mut session, &mut inv, &mut cursor, &mut dirty_inv, &mut dirty_c, &click_ev(uuid, 0, 0, 0), &cfg);
        assert!(dirty_c);
        assert!(session.container_slots[0].is_none());
        assert_eq!(cursor.as_ref().unwrap().count(), 20);

        // Place onto slot 2
        apply_click(&mut host, player, &mut session, &mut inv, &mut cursor, &mut dirty_inv, &mut dirty_c, &click_ev(uuid, 2, 0, 0), &cfg);
        assert!(cursor.is_none());
        assert_eq!(session.container_slots[2].as_ref().unwrap().count(), 20);

        // Merge 10 more stone into slot 2 -> 30
        cursor = Some(item(&host, "minecraft:stone", 10));
        apply_click(&mut host, player, &mut session, &mut inv, &mut cursor, &mut dirty_inv, &mut dirty_c, &click_ev(uuid, 2, 0, 0), &cfg);
        assert!(cursor.is_none());
        assert_eq!(session.container_slots[2].as_ref().unwrap().count(), 30);

        // Swap apple in cursor with 5 diamonds in slot 1
        cursor = Some(item(&host, "minecraft:apple", 3));
        apply_click(&mut host, player, &mut session, &mut inv, &mut cursor, &mut dirty_inv, &mut dirty_c, &click_ev(uuid, 1, 0, 0), &cfg);
        assert_eq!(session.container_slots[1].as_ref().unwrap().item().id(&host), "minecraft:apple");
        assert_eq!(cursor.as_ref().unwrap().item().id(&host), "minecraft:diamond");
        assert_eq!(cursor.as_ref().unwrap().count(), 5);
    }

    #[test]
    fn right_click_splits_half_and_places_single_item() {
        let mut host = setup_host();
        let uuid = 0xAA02u128;
        let player = fake_player(&mut host, uuid);
        let cfg = QuickShulkerConfig::default();
        let mut session = make_session(&host, uuid, 0);
        session.container_slots[0] = Some(item(&host, "minecraft:stone", 11));

        let mut inv = HashMap::new();
        let mut cursor = None;
        let mut dirty_inv = Vec::new();
        let mut dirty_c = false;

        // Right click empty cursor on 11 stone -> cursor gets ceil(11/2)=6, slot keeps 5
        apply_click(&mut host, player, &mut session, &mut inv, &mut cursor, &mut dirty_inv, &mut dirty_c, &click_ev(uuid, 0, 1, 0), &cfg);
        assert_eq!(cursor.as_ref().unwrap().count(), 6);
        assert_eq!(session.container_slots[0].as_ref().unwrap().count(), 5);

        // Right click slot 1 -> places 1, cursor becomes 5
        apply_click(&mut host, player, &mut session, &mut inv, &mut cursor, &mut dirty_inv, &mut dirty_c, &click_ev(uuid, 1, 1, 0), &cfg);
        assert_eq!(session.container_slots[1].as_ref().unwrap().count(), 1);
        assert_eq!(cursor.as_ref().unwrap().count(), 5);
    }

    #[test]
    fn shift_quick_move_bidirectional_and_blocks_shulker_nesting() {
        let mut host = setup_host();
        let uuid = 0xAA03u128;
        let player = fake_player(&mut host, uuid);
        let cfg = QuickShulkerConfig::default();
        let mut session = make_session(&host, uuid, 0);
        session.container_slots[0] = Some(item(&host, "minecraft:diamond", 12));

        let mut inv = HashMap::new();
        inv.insert(0, Some(item(&host, "minecraft:shulker_box", 1))); // locked source slot
        inv.insert(9, Some(item(&host, "minecraft:stone", 16)));
        inv.insert(10, Some(item(&host, "minecraft:red_shulker_box", 1))); // nested shulker

        let mut cursor = None;
        let mut dirty_inv = Vec::new();
        let mut dirty_c = false;

        // Shift-click stone from player inv slot 9 (menu slot 27) into shulker
        apply_click(&mut host, player, &mut session, &mut inv, &mut cursor, &mut dirty_inv, &mut dirty_c, &click_ev(uuid, 27, 0, 1), &cfg);
        assert!(inv.get(&9).unwrap().is_none());
        assert_eq!(session.container_slots[1].as_ref().unwrap().item().id(&host), "minecraft:stone");
        assert_eq!(session.container_slots[1].as_ref().unwrap().count(), 16);

        // Shift-click nested red_shulker_box from player inv slot 10 (menu slot 28) -> MUST be blocked
        apply_click(&mut host, player, &mut session, &mut inv, &mut cursor, &mut dirty_inv, &mut dirty_c, &click_ev(uuid, 28, 0, 1), &cfg);
        assert!(inv.get(&10).unwrap().is_some());
        assert!(session.container_slots[2].is_none());

        // Shift-click diamond from container slot 0 -> moves into player inventory (not overwriting locked slot 0)
        apply_click(&mut host, player, &mut session, &mut inv, &mut cursor, &mut dirty_inv, &mut dirty_c, &click_ev(uuid, 0, 0, 1), &cfg);
        assert!(session.container_slots[0].is_none());
        assert_eq!(inv.get(&0).unwrap().as_ref().unwrap().item().id(&host), "minecraft:shulker_box");
        let moved_diamonds: u32 = inv
            .values()
            .flatten()
            .filter(|s| s.item().id(&host) == "minecraft:diamond")
            .map(ItemStack::count)
            .sum();
        assert_eq!(moved_diamonds, 12);
    }

    #[test]
    fn hotbar_number_swap_respects_locked_source_slot_and_anti_nesting() {
        let mut host = setup_host();
        let uuid = 0xAA04u128;
        let player = fake_player(&mut host, uuid);
        let cfg = QuickShulkerConfig::default();
        let mut session = make_session(&host, uuid, 0); // hotbar slot 0 is locked source
        session.container_slots[0] = Some(item(&host, "minecraft:diamond", 4));

        let mut inv = HashMap::new();
        inv.insert(0, Some(item(&host, "minecraft:shulker_box", 1)));
        inv.insert(1, Some(item(&host, "minecraft:stone", 8)));
        inv.insert(2, Some(item(&host, "minecraft:red_shulker_box", 1)));

        let mut cursor = None;
        let mut dirty_inv = Vec::new();
        let mut dirty_c = false;

        // Number key 0 (button=0) targeting locked source slot -> blocked
        apply_click(&mut host, player, &mut session, &mut inv, &mut cursor, &mut dirty_inv, &mut dirty_c, &click_ev(uuid, 0, 0, 2), &cfg);
        assert_eq!(session.container_slots[0].as_ref().unwrap().item().id(&host), "minecraft:diamond");
        assert_eq!(inv.get(&0).unwrap().as_ref().unwrap().item().id(&host), "minecraft:shulker_box");

        // Number key 2 (button=2, red_shulker_box) into container slot 0 -> blocked by anti-nesting
        apply_click(&mut host, player, &mut session, &mut inv, &mut cursor, &mut dirty_inv, &mut dirty_c, &click_ev(uuid, 0, 2, 2), &cfg);
        assert_eq!(session.container_slots[0].as_ref().unwrap().item().id(&host), "minecraft:diamond");

        // Number key 1 (button=1, stone) into container slot 0 -> succeeds and swaps!
        apply_click(&mut host, player, &mut session, &mut inv, &mut cursor, &mut dirty_inv, &mut dirty_c, &click_ev(uuid, 0, 1, 2), &cfg);
        assert_eq!(session.container_slots[0].as_ref().unwrap().item().id(&host), "minecraft:stone");
        assert_eq!(inv.get(&1).unwrap().as_ref().unwrap().item().id(&host), "minecraft:diamond");
    }

    #[test]
    fn drag_distribution_even_split_and_right_single_per_slot() {
        let mut host = setup_host();
        let uuid = 0xAA05u128;
        let player = fake_player(&mut host, uuid);
        let cfg = QuickShulkerConfig::default();
        let mut session = make_session(&host, uuid, 0);

        let mut inv = HashMap::new();
        let mut cursor = Some(item(&host, "minecraft:stone", 10));
        let mut dirty_inv = Vec::new();
        let mut dirty_c = false;

        // Left-drag (drag_type=0): start(button=0), add slots 0,1,2 (button=1), end(button=2)
        apply_click(&mut host, player, &mut session, &mut inv, &mut cursor, &mut dirty_inv, &mut dirty_c, &click_ev(uuid, -999, 0, 5), &cfg);
        for s in 0..3 {
            apply_click(&mut host, player, &mut session, &mut inv, &mut cursor, &mut dirty_inv, &mut dirty_c, &click_ev(uuid, s, 1, 5), &cfg);
        }
        apply_click(&mut host, player, &mut session, &mut inv, &mut cursor, &mut dirty_inv, &mut dirty_c, &click_ev(uuid, -999, 2, 5), &cfg);

        // 10 / 3 = 3 per slot, 1 remainder on cursor
        assert_eq!(session.container_slots[0].as_ref().unwrap().count(), 3);
        assert_eq!(session.container_slots[1].as_ref().unwrap().count(), 3);
        assert_eq!(session.container_slots[2].as_ref().unwrap().count(), 3);
        assert_eq!(cursor.as_ref().unwrap().count(), 1);

        // Right-drag (drag_type=1 => buttons 4, 5, 6) with 5 diamonds across slots 3, 4 -> 1 each, 3 left
        cursor = Some(item(&host, "minecraft:diamond", 5));
        apply_click(&mut host, player, &mut session, &mut inv, &mut cursor, &mut dirty_inv, &mut dirty_c, &click_ev(uuid, -999, 4, 5), &cfg);
        apply_click(&mut host, player, &mut session, &mut inv, &mut cursor, &mut dirty_inv, &mut dirty_c, &click_ev(uuid, 3, 5, 5), &cfg);
        apply_click(&mut host, player, &mut session, &mut inv, &mut cursor, &mut dirty_inv, &mut dirty_c, &click_ev(uuid, 4, 5, 5), &cfg);
        apply_click(&mut host, player, &mut session, &mut inv, &mut cursor, &mut dirty_inv, &mut dirty_c, &click_ev(uuid, -999, 6, 5), &cfg);

        assert_eq!(session.container_slots[3].as_ref().unwrap().count(), 1);
        assert_eq!(session.container_slots[4].as_ref().unwrap().count(), 1);
        assert_eq!(cursor.as_ref().unwrap().count(), 3);

        // Exact-depletion left-drag: 9 apples across slots 5,6,7 -> 3 each, cursor MUST be None (no dup!)
        cursor = Some(item(&host, "minecraft:apple", 9));
        apply_click(&mut host, player, &mut session, &mut inv, &mut cursor, &mut dirty_inv, &mut dirty_c, &click_ev(uuid, -999, 0, 5), &cfg);
        for s in 5..8 {
            apply_click(&mut host, player, &mut session, &mut inv, &mut cursor, &mut dirty_inv, &mut dirty_c, &click_ev(uuid, s, 1, 5), &cfg);
        }
        apply_click(&mut host, player, &mut session, &mut inv, &mut cursor, &mut dirty_inv, &mut dirty_c, &click_ev(uuid, -999, 2, 5), &cfg);
        assert_eq!(session.container_slots[5].as_ref().unwrap().count(), 3);
        assert_eq!(session.container_slots[6].as_ref().unwrap().count(), 3);
        assert_eq!(session.container_slots[7].as_ref().unwrap().count(), 3);
        assert!(cursor.is_none());
    }

    #[test]
    fn double_click_collects_matching_stacks_up_to_max() {
        let mut host = setup_host();
        let uuid = 0xAA06u128;
        let player = fake_player(&mut host, uuid);
        let cfg = QuickShulkerConfig::default();
        let mut session = make_session(&host, uuid, 0);
        session.container_slots[0] = Some(item(&host, "minecraft:stone", 20));
        session.container_slots[1] = Some(item(&host, "minecraft:stone", 30));

        let mut inv = HashMap::new();
        inv.insert(9, Some(item(&host, "minecraft:stone", 25)));
        let mut cursor = Some(item(&host, "minecraft:stone", 10));
        let mut dirty_inv = Vec::new();
        let mut dirty_c = false;

        // Mode 6 = PICKUP_ALL (double click)
        apply_click(&mut host, player, &mut session, &mut inv, &mut cursor, &mut dirty_inv, &mut dirty_c, &click_ev(uuid, 0, 0, 6), &cfg);
        assert_eq!(cursor.as_ref().unwrap().count(), 64);
        let remaining: u32 = session.container_slots.iter().flatten().map(ItemStack::count).sum::<u32>()
            + inv.values().flatten().map(ItemStack::count).sum::<u32>();
        assert_eq!(remaining, 10 + 20 + 30 + 25 - 64);
    }

    #[test]
    fn menu_manager_locks_source_slot_and_clears_on_logout() {
        let host = setup_host();
        let uuid = 0xAA07u128;
        let mgr = MenuManager::default();
        assert!(!mgr.has_open_session(uuid));
        assert!(!mgr.is_locked_player_slot(uuid, 3));

        mgr.sessions
            .lock()
            .unwrap()
            .insert(uuid, make_session(&host, uuid, 3));
        assert!(mgr.has_open_session(uuid));
        assert!(mgr.is_locked_player_slot(uuid, 3));
        assert!(!mgr.is_locked_player_slot(uuid, 4));

        mgr.clear_player(uuid);
        assert!(!mgr.has_open_session(uuid));
        assert!(!mgr.is_locked_player_slot(uuid, 3));
    }
}
