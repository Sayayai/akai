use std::sync::Mutex;

use mod_api::{
    ContainerClickEvent, Flow, HostTransaction, ItemPlace, ItemResource, ItemStack,
    MenuSlotBacking, PlayerRef, ServerHost, SoundSource,
};

use crate::config::QuickShulkerConfig;
use crate::permissions::{self, QUICKSHULKER_USE};

use super::container_nbt::{is_nested_forbidden, read_container_slots, write_container_slots};
use super::menu_engine::{
    MenuManager, SourcePlace, effective_max_stack, read_source_stack,
    resolve_player_inv_slot_in_container, stacks_mergeable, write_source_stack,
};
use super::registry::{classify_item, has_unopened_loot_table, is_shulker_box_id};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PendingContainerActionKind {
    Open,
    Bundle,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingContainerAction {
    pub player: u128,
    pub window: i32,
    pub slot: i32,
    pub kind: PendingContainerActionKind,
}

/// Queue of container-click QuickShulker actions deferred until `ServerTickEnd`.
///
/// Horizon invokes `Hooks::container_click` while the clicking player is swapped in (`as_guest`),
/// during which `player.container_menu(host)` returns `None` (preventing block/ender container
/// slot resolution) and cancelling the click immediately resends the old window right after the
/// hook returns. Deferring execution to `ServerTickEnd` runs outside `as_guest` on the very same
/// server tick (<1 ms later), where `player.container_menu(host)`, `menu.slot_backing`,
/// `host.open_menu`, and `player.open_station` all operate cleanly on both player inventories
/// (`window == 0`) and open containers (`window != 0`, e.g., chests, barrels, ender chests).
#[derive(Default)]
pub struct PendingContainerQueue {
    actions: Mutex<Vec<PendingContainerAction>>,
}

impl PendingContainerQueue {
    pub fn push(&self, action: PendingContainerAction) {
        let mut guard = self.actions.lock().unwrap_or_else(|e| e.into_inner());
        guard.retain(|existing| existing.player != action.player);
        guard.push(action);
    }

    pub fn drain(&self) -> Vec<PendingContainerAction> {
        let mut guard = self.actions.lock().unwrap_or_else(|e| e.into_inner());
        std::mem::take(&mut *guard)
    }

    pub fn clear_player(&self, uuid: u128) {
        let mut guard = self.actions.lock().unwrap_or_else(|e| e.into_inner());
        guard.retain(|a| a.player != uuid);
    }

    pub fn len(&self) -> usize {
        self.actions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Handles right-clicks inside player inventory or containers (quick open or bundle insertion).
pub fn handle_container_click(
    host: &mut dyn ServerHost,
    event: &mut ContainerClickEvent<'_>,
    cfg: &QuickShulkerConfig,
    menus: &MenuManager,
    pending: &PendingContainerQueue,
) -> Flow {
    let Some(player) = host.player(event.player) else {
        return Flow::Continue;
    };
    if player.is_spectator(host).unwrap_or(false) {
        return Flow::Continue;
    }
    let has_use_perm = permissions::has_perm(host, player, &QUICKSHULKER_USE);
    handle_container_click_with_perm(host, event, cfg, menus, pending, has_use_perm)
}

pub fn handle_container_click_with_perm(
    host: &mut dyn ServerHost,
    event: &mut ContainerClickEvent<'_>,
    cfg: &QuickShulkerConfig,
    menus: &MenuManager,
    pending: &PendingContainerQueue,
    has_use_perm: bool,
) -> Flow {
    if !cfg.enabled || event.slot < 0 {
        return Flow::Continue;
    }

    // Keep source slot locked while a QuickShulker window is already open.
    if matches!(
        menus.on_container_click_guard(host, event, cfg),
        Flow::Cancel
    ) {
        return Flow::Cancel;
    }

    // Only right-click with pickup mode (`mode == 0 && button == 1`) triggers inventory quick-open or bundling.
    if event.mode != 0 || event.button != 1 {
        return Flow::Continue;
    }

    // Never intercept clicks inside an active QuickShulker chest menu itself (`menu_clicked` handles that).
    if menus.has_open_session(event.player) {
        return Flow::Continue;
    }

    if !has_use_perm {
        return Flow::Continue;
    }
    let Some(player) = host.player(event.player) else {
        return Flow::Continue;
    };

    // Prefer the authoritative `event.clicked` stack passed by Horizon (available for both window 0
    // and open block/ender containers even while `as_guest` is active), falling back to player
    // inventory slot lookup for window 0.
    let clicked_stack = match event.clicked {
        Some(stack) => stack.clone(),
        None if event.window == 0 => {
            let Some(inv_slot) =
                resolve_player_inv_slot_in_container(host, player, event.window, event.slot)
            else {
                return Flow::Continue;
            };
            let src = SourcePlace::PlayerInv {
                player: event.player,
                slot: inv_slot,
            };
            let Some(stack) = read_source_stack(&src, host) else {
                return Flow::Continue;
            };
            stack
        }
        None => return Flow::Continue,
    };

    // Case A: Cursor is empty -> open clicked shulker/station/ender chest if enabled.
    if event.carried.is_none() {
        let allowed_in_window = if event.window == 0 {
            cfg.right_click_in_inventory
        } else {
            cfg.right_click_in_inventory || cfg.right_click_container_shulker
        };
        if !allowed_in_window {
            return Flow::Continue;
        }
        if classify_item(host, &clicked_stack, cfg).is_none() {
            return Flow::Continue;
        }
        pending.push(PendingContainerAction {
            player: event.player,
            window: event.window,
            slot: event.slot,
            kind: PendingContainerActionKind::Open,
        });
        event.cancelled = true;
        return Flow::Cancel;
    }

    // Case B: Cursor has items -> try bundling into clicked shulker box.
    if !cfg.enable_bundling || !cfg.shulker_box {
        return Flow::Continue;
    }
    let Some(cursor_stack) = event.carried else {
        return Flow::Continue;
    };
    let clicked_id = clicked_stack.item().id(host);
    if !is_shulker_box_id(&clicked_id)
        || clicked_stack.count() != 1
        || has_unopened_loot_table(&clicked_stack)
    {
        return Flow::Continue;
    }
    if is_nested_forbidden(cursor_stack, host, cfg.prevent_nesting) {
        return Flow::Continue;
    }

    pending.push(PendingContainerAction {
        player: event.player,
        window: event.window,
        slot: event.slot,
        kind: PendingContainerActionKind::Bundle,
    });
    event.cancelled = true;
    Flow::Cancel
}

/// Flushes deferred QuickShulker inventory/container actions at `ServerTickEnd` (outside `as_guest`).
pub fn flush_pending_actions(
    host: &mut dyn ServerHost,
    cfg: &QuickShulkerConfig,
    menus: &MenuManager,
    pending: &PendingContainerQueue,
) {
    let actions = pending.drain();
    if !cfg.enabled || actions.is_empty() {
        return;
    }

    for action in actions {
        if menus.has_open_session(action.player) {
            continue;
        }
        let Some(player) = host.player(action.player) else {
            continue;
        };
        if player.is_spectator(host).unwrap_or(false)
            || !permissions::has_perm(host, player, &QUICKSHULKER_USE)
        {
            continue;
        }

        let Some((source, clicked_stack, is_player_slot)) =
            resolve_click_source(host, player, action.window, action.slot, cfg)
        else {
            continue;
        };

        match action.kind {
            PendingContainerActionKind::Open => {
                let allowed = if is_player_slot {
                    cfg.right_click_in_inventory
                } else {
                    cfg.right_click_container_shulker
                };
                if !allowed {
                    continue;
                }
                if !is_player_slot
                    && (!is_shulker_box_id(&clicked_stack.item().id(host))
                        || clicked_stack.count() != 1)
                {
                    continue;
                }
                let _ = menus.open_target(host, player, source, clicked_stack, cfg);
            }
            PendingContainerActionKind::Bundle => {
                if !cfg.enable_bundling || !cfg.shulker_box {
                    continue;
                }
                let Some(menu) = player.container_menu(host) else {
                    continue;
                };
                if menu.container_id(host) != Some(action.window) {
                    continue;
                }
                let Some(cursor_stack) = menu.carried(host).flatten() else {
                    continue;
                };
                let clicked_id = clicked_stack.item().id(host);
                if !is_shulker_box_id(&clicked_id)
                    || clicked_stack.count() != 1
                    || has_unopened_loot_table(&clicked_stack)
                {
                    continue;
                }
                if menus.is_source_open(&source)
                    || is_nested_forbidden(&cursor_stack, host, cfg.prevent_nesting)
                {
                    continue;
                }

                let mut shulker = clicked_stack.clone();
                let (changed, remainder) = bundle_into_shulker(&mut shulker, &cursor_stack, host);
                if !changed {
                    continue;
                }

                // Deduct cursor FIRST inside a transaction so a cursor failure can never dupe items
                // into the shulker box; if writing the shulker subsequently fails, refund the cursor.
                let cursor_place = ItemPlace::PlayerCursor { menu };
                let tx_ok = host
                    .transaction(|host, tx| {
                        if let Some(old_res) = cursor_place.resource(host) {
                            let old_amt = cursor_place.amount(host);
                            if old_amt > 0
                                && cursor_place.extract(host, tx, &old_res, old_amt) != old_amt
                            {
                                return Err(());
                            }
                        }
                        if let Some(ref rem) = remainder {
                            let res = ItemResource::of(rem);
                            let inserted =
                                ItemPlace::Strict(Box::new(ItemPlace::PlayerCursor { menu }))
                                    .insert(host, tx, &res, rem.count());
                            if inserted != rem.count() {
                                return Err(());
                            }
                        }
                        Ok(())
                    })
                    .is_ok();
                if !tx_ok {
                    continue;
                }
                if !write_source_stack(&source, host, Some(shulker)) {
                    let remainder_count = remainder.as_ref().map(|r| r.count()).unwrap_or(0);
                    let restored = host
                        .transaction(|host, tx| {
                            if let Some(old_res) = cursor_place.resource(host) {
                                let old_amt = cursor_place.amount(host);
                                if old_amt > 0
                                    && cursor_place.extract(host, tx, &old_res, old_amt) != old_amt
                                {
                                    return Err(());
                                }
                            }
                            let res = ItemResource::of(&cursor_stack);
                            let inserted =
                                ItemPlace::Strict(Box::new(ItemPlace::PlayerCursor { menu }))
                                    .insert(host, tx, &res, cursor_stack.count());
                            if inserted != cursor_stack.count() {
                                return Err(());
                            }
                            Ok(())
                        })
                        .is_ok();
                    if !restored {
                        let deducted = cursor_stack.count().saturating_sub(remainder_count);
                        if deducted > 0 {
                            let mut to_drop = cursor_stack;
                            let _ = to_drop.set_count(deducted);
                            let _ = player.drop_stack(host, to_drop, false);
                        }
                    }
                    continue;
                }

                if cfg.play_sounds {
                    let _ = player.play_sound(
                        host,
                        "minecraft:item.bundle.insert",
                        SoundSource::Players,
                        0.8,
                        1.0,
                    );
                }
            }
        }
    }
}

/// Inserts as much of `incoming` as fits into `shulker` (27 slots), returning `(did_insert, remainder)`.
pub fn bundle_into_shulker(
    shulker: &mut ItemStack,
    incoming: &ItemStack,
    host: &dyn mod_api::Host,
) -> (bool, Option<ItemStack>) {
    if incoming.count() == 0 {
        return (false, None);
    }
    let mut slots = read_container_slots(shulker, host, 27);
    let mut left = incoming.count();

    // Pass 1: merge with matching partial stacks.
    for slot in &mut slots {
        if left == 0 {
            break;
        }
        if let Some(existing) = slot.as_mut()
            && stacks_mergeable(existing, incoming)
        {
            let max = effective_max_stack(host, existing);
            let space = max.saturating_sub(existing.count());
            let add = left.min(space);
            if add > 0 {
                let _ = existing.set_count(existing.count() + add);
                left -= add;
            }
        }
    }

    // Pass 2: place remainder into first empty slot.
    if left > 0 {
        for slot in &mut slots {
            if slot.is_none() {
                let max = effective_max_stack(host, incoming);
                let add = left.min(max);
                if add > 0 {
                    let mut chunk = incoming.clone();
                    let _ = chunk.set_count(add);
                    *slot = Some(chunk);
                    left -= add;
                }
                if left == 0 {
                    break;
                }
            }
        }
    }

    if left == incoming.count() {
        return (false, Some(incoming.clone()));
    }
    if write_container_slots(shulker, host, &slots, 27).is_err() {
        return (false, Some(incoming.clone()));
    }

    let remainder = if left > 0 {
        let mut rem = incoming.clone();
        let _ = rem.set_count(left);
        Some(rem)
    } else {
        None
    };
    (true, remainder)
}

/// Resolves `(SourcePlace, ItemStack, is_player_inventory_slot)` outside `as_guest`.
pub(crate) fn resolve_click_source(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    window: i32,
    raw_slot: i32,
    cfg: &QuickShulkerConfig,
) -> Option<(SourcePlace, ItemStack, bool)> {
    if raw_slot < 0 {
        return None;
    }
    let uuid = player.uuid();

    if let Some(menu) = player.container_menu(host) {
        if menu.container_id(host) != Some(window) {
            return None;
        }
        let (src, is_player_slot) = match menu.slot_backing(host, raw_slot as usize)? {
            MenuSlotBacking::Player(idx) => (
                SourcePlace::PlayerInv {
                    player: uuid,
                    slot: idx as u32,
                },
                true,
            ),
            MenuSlotBacking::Ender(idx) if cfg.right_click_container_shulker => (
                SourcePlace::EnderSlot {
                    player: uuid,
                    slot: idx as u32,
                },
                false,
            ),
            MenuSlotBacking::BlockEntity { level, pos, slot }
                if cfg.right_click_container_shulker =>
            {
                (SourcePlace::BlockSlot { level, pos, slot }, false)
            }
            MenuSlotBacking::Entity { entity, slot } if cfg.right_click_container_shulker => (
                SourcePlace::EntitySlot {
                    entity: entity.id(),
                    slot,
                },
                false,
            ),
            _ => return None,
        };
        let stack = read_source_stack(&src, host)?;
        return Some((src, stack, is_player_slot));
    }

    // Fallback for window 0 in lightweight unit tests without a live container menu handle.
    if window == 0
        && let Some(inv_slot) = resolve_player_inv_slot_in_container(host, player, window, raw_slot)
    {
        let src = SourcePlace::PlayerInv {
            player: uuid,
            slot: inv_slot,
        };
        let stack = read_source_stack(&src, host)?;
        return Some((src, stack, true));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::prelude::ItemsHost;
    use mod_api::{Identifier, testing::FakeHost};

    #[test]
    fn bundling_fills_partial_stacks_then_empty_slots() {
        let mut host = FakeHost::new();
        let _ = host.registries.resolve_items([
            Identifier::parse("minecraft:shulker_box").unwrap(),
            Identifier::parse("minecraft:cobblestone").unwrap(),
        ]);
        let shulker_key = host
            .item_key(&Identifier::parse("minecraft:shulker_box").unwrap())
            .unwrap();
        let cobble_key = host
            .item_key(&Identifier::parse("minecraft:cobblestone").unwrap())
            .unwrap();

        let mut shulker = ItemStack::new(shulker_key, 1).unwrap();
        let initial = ItemStack::new(cobble_key, 60).unwrap();
        let mut slots = vec![None; 27];
        slots[0] = Some(initial);
        write_container_slots(&mut shulker, &host, &slots, 27).unwrap();

        let incoming = ItemStack::new(cobble_key, 10).unwrap();
        let (changed, rem) = bundle_into_shulker(&mut shulker, &incoming, &host);
        assert!(changed);
        assert!(rem.is_none());

        let updated = read_container_slots(&shulker, &host, 27);
        assert_eq!(updated[0].as_ref().map(|s| s.count()), Some(64));
        assert_eq!(updated[1].as_ref().map(|s| s.count()), Some(6));
    }

    #[test]
    fn pending_queue_deduplicates_per_player_and_clears_on_logout() {
        let q = PendingContainerQueue::default();
        q.push(PendingContainerAction {
            player: 1,
            window: 0,
            slot: 36,
            kind: PendingContainerActionKind::Open,
        });
        q.push(PendingContainerAction {
            player: 1,
            window: 2,
            slot: 5,
            kind: PendingContainerActionKind::Open,
        });
        q.push(PendingContainerAction {
            player: 2,
            window: 3,
            slot: 0,
            kind: PendingContainerActionKind::Bundle,
        });
        assert_eq!(q.len(), 2);

        q.clear_player(2);
        let drained = q.drain();
        assert_eq!(drained.len(), 1);
        assert_eq!(drained[0].player, 1);
        assert_eq!(drained[0].window, 2);
        assert_eq!(drained[0].slot, 5);
        assert!(q.is_empty());
    }
}
