use crate::util::i18n;
pub mod nbt_codec;
pub mod textures;
pub mod trade_lore;

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use mod_api::{
    EntityInteractEvent, Flow, Hand, InteractionResult, ItemStack, NbtUpgradeError, PlayerRef,
    RightClickBlockEvent, ServerHost, SoundSource,
};

use crate::config::{GeneralConfig, QuickVillagerConfig};
use crate::permissions::{
    self, QUICKVILLAGER_BYPASS_COOLDOWN, QUICKVILLAGER_PICKUP, QUICKVILLAGER_PLACE,
};
use crate::util::crypto::random_uuid;
use crate::util::nbt::get_i32;
use crate::util::text;

use nbt_codec::{decode_villager_item, encode_villager_item};
use trade_lore::is_baby;

#[derive(Default)]
pub struct QuickVillagerModule {
    cooldowns: Mutex<HashMap<u128, Instant>>,
}

impl QuickVillagerModule {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn on_player_logged_out(&self, _uuid: u128) {
        // Keep active cooldowns across relogs to prevent disconnect-relog bypass; prune expired only.
        let now = Instant::now();
        self.cooldowns
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|_, until| *until > now);
    }

    pub fn on_entity_interact(
        &self,
        host: &mut dyn ServerHost,
        event: &mut EntityInteractEvent<'_>,
        cfg: &QuickVillagerConfig,
        general: &GeneralConfig,
    ) -> Option<InteractionResult> {
        if !cfg.enabled {
            return None;
        }
        let player = host.players().acting_player()?;

        // Branch 1: Vehicle placement if player is holding a captured QuickVillager item and clicks a boat/minecart.
        if cfg.allow_vehicle_placement
            && is_mountable_vehicle(event.kind)
            && let Some(stack) = event.stack
            && let Some(payload) = decode_villager_item(stack)
        {
            if !permissions::has_perm(host, player, &QUICKVILLAGER_PLACE) {
                let _ = player.tell(
                    host,
                    text::error(
                        &general.message_prefix,
                        &i18n::get_for_player(player.uuid(), "quick_villager.no_place_permission"),
                    ),
                );
                return Some(InteractionResult::Fail);
            }
            if cfg.require_shift_place && !player.is_secondary_use_active(host).unwrap_or(false) {
                return None;
            }
            if event.entity < 0 || player.is_spectator(host).unwrap_or(false) {
                return None;
            }
            let vehicle = host.entity(event.entity as u32)?;
            let pos = vehicle.position(host)?;
            let Some(spawned_id) = self.consume_and_summon(
                host,
                player,
                event.hand,
                stack,
                event.dimension,
                pos,
                payload,
                cfg,
                general,
            ) else {
                return Some(InteractionResult::Fail);
            };
            if let Some(mob) = host.entity(spawned_id) {
                let _ = mob.start_riding(host, vehicle, true);
            }
            if cfg.play_sounds {
                let _ = player.play_sound(
                    host,
                    "minecraft:entity.villager.ambient",
                    SoundSource::Players,
                    0.8,
                    1.0,
                );
            }
            return Some(InteractionResult::SuccessServer);
        }

        // Branch 2: Entity pickup (Main hand only, supported entity type)
        if event.hand != Hand::Main || !is_supported_entity(event.kind, cfg) {
            return None;
        }
        if !permissions::has_perm(host, player, &QUICKVILLAGER_PICKUP) {
            return None;
        }
        if cfg.require_sneak && !player.is_secondary_use_active(host).unwrap_or(false) {
            return None;
        }

        if event.entity < 0 || player.is_spectator(host).unwrap_or(false) {
            return None;
        }
        let target = host.entity(event.entity as u32)?;
        if !target.added_to_level(host) {
            return None;
        }
        if let Some(living) = host.living(target)
            && !living.health(host).is_some_and(|hp| hp.is_finite() && hp > 0.0)
        {
            return None;
        }

        // Distance guard
        let p_pos = player.entity().position(host)?;
        let e_pos = target.position(host)?;
        let dx = p_pos[0] - e_pos[0];
        let dy = p_pos[1] - e_pos[1];
        let dz = p_pos[2] - e_pos[2];
        let dist_sq = dx * dx + dy * dy + dz * dz;
        if !(dist_sq.is_finite() && cfg.max_pickup_distance.is_finite() && cfg.max_pickup_distance >= 0.0 && dist_sq <= cfg.max_pickup_distance * cfg.max_pickup_distance) {
            return Some(InteractionResult::Fail);
        }

        // Refuse if actively trading
        if let Some(merchant) = host.merchant(target)
            && merchant.trading_player(host).is_some()
        {
            let _ = player.tell(
                host,
                text::warn(
                    &general.message_prefix,
                    &i18n::get_for_player(player.uuid(), "quick_villager.trading_locked"),
                ),
            );
            return Some(InteractionResult::Fail);
        }

        // Cooldown check
        if cfg.cooldown_seconds > 0 && !permissions::has_perm(host, player, &QUICKVILLAGER_BYPASS_COOLDOWN) {
            let now = Instant::now();
            let guard = self.cooldowns.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(&until) = guard.get(&player.uuid())
                && now < until
            {
                let secs = until.duration_since(now).as_secs().max(1);
                drop(guard);
                let _ = player.tell(
                    host,
                    text::warn(
                        &general.message_prefix,
                        i18n::fmt_for_player(
                            player.uuid(),
                            "quick_villager.cooldown",
                            &[("secs", &secs.to_string())],
                        ),
                    ),
                );
                return Some(InteractionResult::Fail);
            }
        }

        let raw_nbt = target.nbt(host)?;

        // Specific entity rule checks
        if is_baby(&raw_nbt) && !cfg.allow_baby_villager {
            return Some(InteractionResult::Fail);
        }
        if !cfg.allow_named_entities && raw_nbt.contains_key(&"CustomName".into()) {
            return Some(InteractionResult::Fail);
        }
        if event.kind == "minecraft:zombie_villager"
            && !cfg.allow_curing_zombie_villager
            && get_i32(&raw_nbt, "ConversionTime").is_some_and(|t| t > 0)
        {
            return Some(InteractionResult::Fail);
        }

        // Inventory fullness check BEFORE discarding entity when configured to deny
        let has_free_slot = count_free_main_slots(player, host) > 0;
        if !has_free_slot && cfg.inventory_full_action.eq_ignore_ascii_case("deny") {
            let _ = player.tell(
                host,
                text::warn(
                    &general.message_prefix,
                    &i18n::get_for_player(player.uuid(), "quick_villager.inventory_full"),
                ),
            );
            return Some(InteractionResult::Fail);
        }

        let pickup_uid = crate::util::crypto::format_uuid(random_uuid());
        let player_lang = i18n::player_language(player.uuid());
        let item = match encode_villager_item(host, event.kind, &raw_nbt, &pickup_uid, cfg, &player_lang) {
            Ok(stack) => stack,
            Err(reason) => {
                let _ = player.tell(host, text::error(&general.message_prefix, reason));
                return Some(InteractionResult::Fail);
            }
        };

        // Atomic pickup: discard entity BEFORE granting item so double-click/trade races cannot duplicate.
        if !target.discard(host) {
            return Some(InteractionResult::Fail);
        }

        if has_free_slot {
            if player.give_stack(host, item.clone()).is_err()
                && let Err(err) = player.drop_stack(host, item, false)
            {
                log::error!(
                    "[akai] QuickVillager give_stack & drop_stack both failed for {:032x}: {err:?}",
                    player.uuid()
                );
            }
        } else if let Err(err) = player.drop_stack(host, item, false) {
            log::error!(
                "[akai] QuickVillager drop_stack failed after discard for {:032x}: {err:?}",
                player.uuid()
            );
        }

        if cfg.cooldown_seconds > 0 {
            self.cooldowns.lock().unwrap_or_else(|e| e.into_inner()).insert(
                player.uuid(),
                Instant::now() + Duration::from_secs(cfg.cooldown_seconds),
            );
        }

        if cfg.play_sounds {
            let _ = player.play_sound(
                host,
                "minecraft:entity.item.pickup",
                SoundSource::Players,
                0.7,
                1.0,
            );
        }

        Some(InteractionResult::SuccessServer)
    }

    pub fn on_right_click_block(
        &self,
        host: &mut dyn ServerHost,
        event: &mut RightClickBlockEvent<'_>,
        cfg: &QuickVillagerConfig,
        general: &GeneralConfig,
    ) -> Flow {
        let Some(stack) = event.click.stack else {
            return Flow::Continue;
        };
        let Some(payload) = decode_villager_item(stack) else {
            return Flow::Continue;
        };
        // Never allow vanilla to place a QuickVillager player_head as a skull block (which strips custom_data).
        if !cfg.enabled {
            event.cancelled = true;
            *event.cancellation_result = InteractionResult::Fail;
            return Flow::Cancel;
        }
        let Some(player) = host.player(event.click.player) else {
            event.cancelled = true;
            *event.cancellation_result = InteractionResult::Fail;
            return Flow::Cancel;
        };
        if player.is_spectator(host).unwrap_or(false)
            || (cfg.require_shift_place && !player.is_secondary_use_active(host).unwrap_or(false))
        {
            event.cancelled = true;
            *event.cancellation_result = InteractionResult::Fail;
            return Flow::Cancel;
        }
        if !permissions::has_perm(host, player, &QUICKVILLAGER_PLACE) {
            let _ = player.tell(
                host,
                text::error(
                    &general.message_prefix,
                    &i18n::get_for_player(player.uuid(), "quick_villager.no_place_permission"),
                ),
            );
            event.cancelled = true;
            *event.cancellation_result = InteractionResult::Fail;
            return Flow::Cancel;
        }

        let Some(dim_id) = player.dimension(host) else {
            event.cancelled = true;
            *event.cancellation_result = InteractionResult::Fail;
            return Flow::Cancel;
        };
        let dim_str = dim_id.to_string();
        let face = event.click.hit.face;
        let y_adjust = if face == [0, -1, 0] { -1 } else { 0 };
        let place_pos = [
            f64::from(event.click.pos[0].saturating_add(face[0])) + 0.5,
            f64::from(event.click.pos[1].saturating_add(face[1]).saturating_add(y_adjust)),
            f64::from(event.click.pos[2].saturating_add(face[2])) + 0.5,
        ];

        if self
            .consume_and_summon(
                host,
                player,
                event.click.hand,
                stack,
                &dim_str,
                place_pos,
                payload,
                cfg,
                general,
            )
            .is_some()
        {
            if cfg.play_sounds {
                let _ = player.play_sound(
                    host,
                    "minecraft:entity.villager.yes",
                    SoundSource::Players,
                    0.8,
                    1.0,
                );
            }
            *event.cancellation_result = InteractionResult::SuccessServer;
            event.cancelled = true;
            return Flow::Cancel;
        }

        *event.cancellation_result = InteractionResult::Fail;
        event.cancelled = true;
        Flow::Cancel
    }

    #[allow(clippy::too_many_arguments)]
    fn consume_and_summon(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        hand: Hand,
        clicked_stack: &ItemStack,
        dimension: &str,
        pos: [f64; 3],
        payload: nbt_codec::DecodedVillagerPayload,
        cfg: &QuickVillagerConfig,
        general: &GeneralConfig,
    ) -> Option<u32> {
        let entity_type = payload.entity_type;
        if entity_type != "minecraft:villager"
            && entity_type != "minecraft:zombie_villager"
            && entity_type != "minecraft:wandering_trader"
        {
            return None;
        }

        if clicked_stack.item().id(host) != "minecraft:player_head" {
            return None;
        }
        let mut summon_nbt = payload.entity_nbt;
        if payload.data_version > 0 {
            match host.upgrade_entity_nbt(payload.data_version, summon_nbt.clone()) {
                Ok(upgraded) => summon_nbt = upgraded,
                Err(err @ NbtUpgradeError::NegativeVersion(_))
                | Err(err @ NbtUpgradeError::FutureVersion(_)) => {
                    let _ = player.tell(
                        host,
                        text::error(
                            &general.message_prefix,
                            i18n::fmt_for_player(
                                player.uuid(),
                                "quick_villager.corrupt_item",
                                &[("err", &format!("{err:?}"))],
                            ),
                        ),
                    );
                    return None;
                }
                Err(err) => {
                    let _ = player.tell(
                        host,
                        text::error(
                            &general.message_prefix,
                            i18n::fmt_for_player(
                                player.uuid(),
                                "quick_villager.corrupt_item",
                                &[("err", &format!("{err:?}"))],
                            ),
                        ),
                    );
                    return None;
                }
            }
        }

        // Exact hand slot resolution for atomic consume-before-summon.
        let slot = match hand {
            Hand::Main => u32::try_from(player.selected_slot(host)?).ok().filter(|s| *s < 9)?,
            Hand::Off => 40u32,
        };
        let is_creative = player.is_creative(host).unwrap_or(false);
        let should_consume = !is_creative || cfg.consume_in_creative;

        let orig_slot_stack = player
            .inventory_slots(host)?
            .into_iter()
            .find(|(s, _)| *s == slot)
            .map(|(_, st)| st)?;
        // Verify the slot still holds this exact villager head and is a single-item stack.
        let slot_payload = decode_villager_item(&orig_slot_stack)?;
        if slot_payload.pickup_uid != payload.pickup_uid || orig_slot_stack.count() != 1 {
            return None;
        }

        if should_consume {
            if player.set_inventory_slot(host, slot, None).is_err() {
                return None;
            }
        }

        match host.summon(dimension, &entity_type, pos, summon_nbt) {
            Some(eid) => Some(eid),
            None => {
                if should_consume {
                    if player.set_inventory_slot(host, slot, Some(orig_slot_stack.clone())).is_err()
                        && player.give_stack(host, orig_slot_stack.clone()).is_err()
                        && let Err(err) = player.drop_stack(host, orig_slot_stack, false)
                    {
                        log::error!(
                            "[akai] QuickVillager failed to restore head after summon failure for {:032x}: {err:?}",
                            player.uuid()
                        );
                    }
                } else {
                    let _ = clicked_stack;
                }
                let _ = player.tell(
                    host,
                    text::error(
                        &general.message_prefix,
                        &i18n::get_for_player(player.uuid(), "quick_villager.summon_failed"),
                    ),
                );
                None
            }
        }
    }
}

fn is_supported_entity(kind: &str, cfg: &QuickVillagerConfig) -> bool {
    match kind {
        "minecraft:villager" => cfg.allow_villager,
        "minecraft:zombie_villager" => cfg.allow_zombie_villager,
        "minecraft:wandering_trader" => cfg.allow_wandering_trader,
        _ => false,
    }
}

fn is_mountable_vehicle(kind: &str) -> bool {
    kind.ends_with("_boat")
        || kind.ends_with("_chest_boat")
        || kind == "minecraft:bamboo_raft"
        || kind == "minecraft:bamboo_chest_raft"
        || kind == "minecraft:minecart"
        || kind == "minecraft:camel"
}

fn count_free_main_slots(player: PlayerRef, host: &dyn mod_api::Host) -> usize {
    let Some(slots) = player.inventory_slots(host) else {
        return 0;
    };
    let occupied = slots.iter().filter(|(s, _)| *s < 36).count();
    36usize.saturating_sub(occupied)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supported_entities_and_vehicles_respect_config() {
        let mut cfg = QuickVillagerConfig::default();
        assert!(is_supported_entity("minecraft:villager", &cfg));
        assert!(is_supported_entity("minecraft:zombie_villager", &cfg));
        assert!(is_supported_entity("minecraft:wandering_trader", &cfg));
        assert!(!is_supported_entity("minecraft:cow", &cfg));

        cfg.allow_wandering_trader = false;
        assert!(!is_supported_entity("minecraft:wandering_trader", &cfg));

        assert!(is_mountable_vehicle("minecraft:oak_boat"));
        assert!(is_mountable_vehicle("minecraft:bamboo_raft"));
        assert!(is_mountable_vehicle("minecraft:minecart"));
        assert!(!is_mountable_vehicle("minecraft:chest_minecart"));
    }
}
