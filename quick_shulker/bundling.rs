use mod_api::{
    ContainerClickEvent, Flow, HostTransaction, ItemPlace, ItemResource, ItemStack, PlayerRef,
    ServerHost, SoundSource,
};

use crate::config::QuickShulkerConfig;
use crate::permissions::{self, QUICKSHULKER_USE};

use super::container_nbt::{is_nested_forbidden, read_container_slots, write_container_slots};
use super::menu_engine::{
    MenuManager, SourcePlace, effective_max_stack, read_source_stack,
    resolve_player_inv_slot_in_container, stacks_mergeable, write_source_stack,
};
use super::registry::is_shulker_box_id;

/// Handles right-clicks inside player inventory or containers (quick open or bundle insertion).
pub fn handle_container_click(
    host: &mut dyn ServerHost,
    event: &mut ContainerClickEvent<'_>,
    cfg: &QuickShulkerConfig,
    menus: &MenuManager,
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

    let Some(player) = host.player(event.player) else {
        return Flow::Continue;
    };
    if !permissions::has_perm(host, player, &QUICKSHULKER_USE) {
        return Flow::Continue;
    }

    let Some((source, clicked_stack)) =
        resolve_click_source(host, player, event.window, event.slot, cfg)
    else {
        return Flow::Continue;
    };

    // Case A: Cursor is empty -> open clicked shulker/station/ender chest if enabled.
    if event.carried.is_none() {
        if !cfg.right_click_in_inventory {
            return Flow::Continue;
        }
        if menus.open_target(
            host,
            player,
            source,
            clicked_stack,
            cfg,
        ) {
            event.cancelled = true;
            return Flow::Cancel;
        }
        return Flow::Continue;
    }

    // Case B: Cursor has items -> try bundling into clicked shulker box.
    if !cfg.enable_bundling || !cfg.shulker_box {
        return Flow::Continue;
    }
    let Some(cursor_stack) = event.carried else {
        return Flow::Continue;
    };
    let clicked_id = clicked_stack.item().id(host);
    if !is_shulker_box_id(&clicked_id) || clicked_stack.count() != 1 {
        return Flow::Continue;
    }
    if is_nested_forbidden(cursor_stack, host, cfg.prevent_nesting) {
        return Flow::Continue;
    }

    let mut shulker = clicked_stack.clone();
    let (changed, remainder) = bundle_into_shulker(&mut shulker, cursor_stack, host);
    if !changed {
        return Flow::Continue;
    }

    if !write_source_stack(&source, host, Some(shulker)) {
        return Flow::Continue;
    }

    if let Some(menu) = player.container_menu(host) {
        let cursor_place = ItemPlace::PlayerCursor { menu };
        let _ = host.transaction(|host, tx| {
            if let Some(old_res) = cursor_place.resource(host) {
                let old_amt = cursor_place.amount(host);
                if old_amt > 0 {
                    cursor_place.extract(host, tx, &old_res, old_amt);
                }
            }
            if let Some(ref rem) = remainder {
                let res = ItemResource::of(rem);
                let inserted = ItemPlace::Strict(Box::new(ItemPlace::PlayerCursor { menu }))
                    .insert(host, tx, &res, rem.count());
                if inserted != rem.count() {
                    return Err(());
                }
            }
            Ok(())
        });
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

    event.cancelled = true;
    Flow::Cancel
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

fn resolve_click_source(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    window: i32,
    raw_slot: i32,
    cfg: &QuickShulkerConfig,
) -> Option<(SourcePlace, ItemStack)> {
    let uuid = player.uuid();
    if let Some(inv_slot) = resolve_player_inv_slot_in_container(host, player, window, raw_slot) {
        let src = SourcePlace::PlayerInv {
            player: uuid,
            slot: inv_slot,
        };
        let stack = read_source_stack(&src, host)?;
        return Some((src, stack));
    }

    if window != 0
        && cfg.right_click_container_shulker
        && let Some(menu) = player.container_menu(host)
    {
        let src = match menu.slot_backing(host, raw_slot as usize)? {
            mod_api::MenuSlotBacking::Ender(idx) => SourcePlace::EnderSlot {
                player: uuid,
                slot: idx as u32,
            },
            mod_api::MenuSlotBacking::BlockEntity { level, pos, slot } => SourcePlace::BlockSlot {
                level,
                pos,
                slot,
            },
            mod_api::MenuSlotBacking::Entity { entity, slot } => SourcePlace::EntitySlot {
                entity: entity.id(),
                slot,
            },
            _ => return None,
        };
        let stack = read_source_stack(&src, host)?;
        return Some((src, stack));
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
}
