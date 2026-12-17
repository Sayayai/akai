use mod_api::{PayloadBytes, PayloadId, PlayerRef, ServerHost};

use crate::config::QuickShulkerConfig;
use crate::permissions::{self, QUICKSHULKER_USE};

use super::bundling::resolve_click_source;
use super::menu_engine::{MenuManager, SourcePlace, read_source_stack};
use super::registry::is_shulker_box_id;

/// `quickshulkermore` (26.3 Fabric/NeoForge) custom payload channel IDs.
pub const CHANNEL_OPEN_SHULKER: &str = "quickshulker:open_shulker_packet";
pub const CHANNEL_OPEN_CONTAINER_SHULKER: &str = "quickshulker:open_container_shulker_packet";
pub const CHANNEL_CONTAINER_POLICY: &str = "quickshulker:container_policy";
pub const CHANNEL_CONTAINER_POLICY_V3: &str = "quickshulker:container_policy_v3";
pub const CHANNEL_OPEN_INV: &str = "quickshulker:open_inv";

pub const ALL_QUICKSHULKER_CHANNELS: &[&str] = &[
    CHANNEL_OPEN_SHULKER,
    CHANNEL_OPEN_CONTAINER_SHULKER,
    CHANNEL_CONTAINER_POLICY,
    CHANNEL_CONTAINER_POLICY_V3,
    CHANNEL_OPEN_INV,
];

/// Decodes `quickshulker:open_shulker_packet` (`i32` big-endian slot index).
pub fn decode_open_shulker(payload: &[u8]) -> Result<i32, String> {
    if payload.len() != 4 {
        return Err(format!(
            "open_shulker_packet invalid length: {} bytes (expected 4)",
            payload.len()
        ));
    }
    Ok(i32::from_be_bytes([
        payload[0], payload[1], payload[2], payload[3],
    ]))
}

/// Decodes `quickshulker:open_container_shulker_packet` (`i32` big-endian syncId, `i32` big-endian slotId).
pub fn decode_open_container_shulker(payload: &[u8]) -> Result<(i32, i32), String> {
    if payload.len() != 8 {
        return Err(format!(
            "open_container_shulker_packet invalid length: {} bytes (expected 8)",
            payload.len()
        ));
    }
    let sync_id = i32::from_be_bytes([payload[0], payload[1], payload[2], payload[3]]);
    let slot_id = i32::from_be_bytes([payload[4], payload[5], payload[6], payload[7]]);
    Ok((sync_id, slot_id))
}

/// Encodes `quickshulker:container_policy` (`bool enabled`, `bool creativeOnly`).
pub fn encode_container_policy(enabled: bool, creative_only: bool) -> Vec<u8> {
    vec![u8::from(enabled), u8::from(creative_only)]
}

/// Encodes `quickshulker:container_policy_v3` (`bool enabled`, `bool creativeOnly`, `i32 mask`, `i32 creativeMask`).
pub fn encode_container_policy_v3(
    enabled: bool,
    creative_only: bool,
    mask: i32,
    creative_mask: i32,
) -> Vec<u8> {
    let mut out = Vec::with_capacity(10);
    out.push(u8::from(enabled));
    out.push(u8::from(creative_only));
    out.extend_from_slice(&mask.to_be_bytes());
    out.extend_from_slice(&creative_mask.to_be_bytes());
    out
}

/// Sends `quickshulker:container_policy` and `quickshulker:container_policy_v3` on login so
/// `quickshulkermore` clients recognize server support while keeping unsupported extra portable
/// containers (chests/barrels/furnaces) cleanly disabled (`mask = 0`).
pub fn send_login_policies(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    cfg: &QuickShulkerConfig,
) {
    if !cfg.enabled {
        return;
    }
    let _ = player.send_payload(
        host,
        &PayloadId(CHANNEL_CONTAINER_POLICY.to_string()),
        PayloadBytes(encode_container_policy(false, false)),
    );
    let _ = player.send_payload(
        host,
        &PayloadId(CHANNEL_CONTAINER_POLICY_V3.to_string()),
        PayloadBytes(encode_container_policy_v3(false, false, 0, 0)),
    );
}

/// Dispatches an incoming `quickshulker:*` C2S payload from a modded client.
pub fn handle_c2s_payload(
    channel: &str,
    payload: &[u8],
    host: &mut dyn ServerHost,
    player: PlayerRef,
    cfg: &QuickShulkerConfig,
    menus: &MenuManager,
) -> Result<(), String> {
    if !cfg.enabled
        || player.is_spectator(host).unwrap_or(false)
        || !permissions::has_perm(host, player, &QUICKSHULKER_USE)
    {
        return Ok(());
    }
    if player
        .container_menu(host)
        .and_then(|m| m.carried(host))
        .flatten()
        .is_some()
    {
        return Ok(());
    }

    match channel {
        CHANNEL_OPEN_SHULKER => {
            let slot = decode_open_shulker(payload)?;
            handle_open_shulker(host, player, slot, cfg, menus);
            Ok(())
        }
        CHANNEL_OPEN_CONTAINER_SHULKER => {
            let (sync_id, slot_id) = decode_open_container_shulker(payload)?;
            handle_open_container_shulker(host, player, sync_id, slot_id, cfg, menus);
            Ok(())
        }
        _ => Ok(()),
    }
}

fn handle_open_shulker(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    slot: i32,
    cfg: &QuickShulkerConfig,
    menus: &MenuManager,
) {
    let uuid = player.uuid();
    // Negative slot means "currently selected hotbar slot" (keybind while holding).
    if slot < 0 {
        if !cfg.right_click_in_hand {
            return;
        }
        if cfg.require_sneak_in_hand && !player.is_secondary_use_active(host).unwrap_or(false) {
            return;
        }
        let Some(selected) = player
            .selected_slot(host)
            .and_then(|s| u32::try_from(s).ok())
            .filter(|s| *s < 9)
        else {
            return;
        };
        let source = SourcePlace::PlayerInv {
            player: uuid,
            slot: selected,
        };
        if menus.handle_source_reclick(host, player, &source, cfg) {
            return;
        }
        if let Some(stack) = read_source_stack(&source, host) {
            let _ = menus.open_target(host, player, source, stack, cfg);
        }
        return;
    }

    // First try resolving `slot` as a screen slot in the active container menu (default for
    // `quickshulkermore` `ClientUtil.getSlotId`, e.g. 9..45 in InventoryMenu).
    let active_window = player
        .container_menu(host)
        .and_then(|m| m.container_id(host))
        .unwrap_or(0);
    let Some((source, stack, is_player_slot)) =
        resolve_click_source(host, player, active_window, slot, cfg)
    else {
        return;
    };
    if menus.handle_source_reclick(host, player, &source, cfg) {
        return;
    }
    let allowed = if is_player_slot {
        let is_hand_slot = active_window == 0
            && match source {
                SourcePlace::PlayerInv { slot: s, .. } => {
                    s == 40 || player.selected_slot(host).is_some_and(|sel| sel as u32 == s)
                }
                _ => false,
            };
        cfg.right_click_in_inventory || (is_hand_slot && cfg.right_click_in_hand)
    } else {
        cfg.right_click_container_shulker
            && is_shulker_box_id(&stack.item().id(host))
            && stack.count() == 1
    };
    if allowed {
        let _ = menus.open_target(host, player, source, stack, cfg);
    }
}

fn handle_open_container_shulker(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    sync_id: i32,
    slot_id: i32,
    cfg: &QuickShulkerConfig,
    menus: &MenuManager,
) {
    if slot_id < 0 {
        return;
    }
    let Some((source, stack, is_player_slot)) =
        resolve_click_source(host, player, sync_id, slot_id, cfg)
    else {
        return;
    };
    if menus.handle_source_reclick(host, player, &source, cfg) {
        return;
    }
    let allowed = if is_player_slot {
        cfg.right_click_in_inventory
    } else {
        cfg.right_click_container_shulker
            && is_shulker_box_id(&stack.item().id(host))
            && stack.count() == 1
    };
    if !allowed {
        return;
    }
    let _ = menus.open_target(host, player, source, stack, cfg);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_codecs_match_quickshulkermore_26_3_spec() {
        assert_eq!(decode_open_shulker(&36i32.to_be_bytes()).unwrap(), 36);
        assert_eq!(decode_open_shulker(&(-1i32).to_be_bytes()).unwrap(), -1);
        assert!(decode_open_shulker(&[0, 1]).is_err());

        let mut buf = Vec::new();
        buf.extend_from_slice(&5i32.to_be_bytes());
        buf.extend_from_slice(&13i32.to_be_bytes());
        assert_eq!(decode_open_container_shulker(&buf).unwrap(), (5, 13));
        assert!(decode_open_container_shulker(&[0, 0, 0, 1]).is_err());

        assert_eq!(encode_container_policy(false, false), vec![0, 0]);
        assert_eq!(encode_container_policy(true, true), vec![1, 1]);
        assert_eq!(
            encode_container_policy_v3(false, false, 0, 0),
            vec![0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
        );
        assert_eq!(
            encode_container_policy_v3(true, false, 0x3FFF, 0x0001),
            vec![1, 0, 0, 0, 0x3F, 0xFF, 0, 0, 0, 1]
        );
    }
}
