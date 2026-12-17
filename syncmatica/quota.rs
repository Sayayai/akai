use crate::config::AkaiConfig;
use crate::util::crypto::format_uuid;

use super::protocol::ServerPlacement;
use super::storage::PlacementStorage;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuotaRejectReason {
    FileTooLarge,
    ByteQuotaExceeded,
    PlayerPlacementLimit,
    GlobalPlacementLimit,
}

impl QuotaRejectReason {
    pub const fn syncmatica_message_key(self) -> &'static str {
        match self {
            Self::FileTooLarge | Self::ByteQuotaExceeded => {
                "syncmatica.error.cancelled_transmit_exceed_quota"
            }
            Self::PlayerPlacementLimit | Self::GlobalPlacementLimit => {
                "syncmatica.error.placement_limit_reached"
            }
        }
    }
}

pub fn player_used_bytes(storage: &PlacementStorage, player_uuid: u128) -> u64 {
    let target = format_uuid(player_uuid);
    storage
        .all()
        .filter(|p| p.owner.uuid == target)
        .map(|p| p.file_size_bytes)
        .fold(0u64, u64::saturating_add)
}

pub fn player_placement_count(storage: &PlacementStorage, player_uuid: u128) -> usize {
    let target = format_uuid(player_uuid);
    storage
        .all()
        .filter(|p| p.owner.uuid == target)
        .count()
}

pub fn check_can_register_placement(
    cfg: &AkaiConfig,
    storage: &PlacementStorage,
    placement: &ServerPlacement,
    player_uuid: u128,
    bypass_quota: bool,
) -> Result<(), QuotaRejectReason> {
    check_can_register_placement_with_pending(cfg, storage, placement, player_uuid, bypass_quota, 0, 0)
}

pub fn check_can_register_placement_with_pending(
    cfg: &AkaiConfig,
    storage: &PlacementStorage,
    _placement: &ServerPlacement,
    player_uuid: u128,
    bypass_quota: bool,
    pending_global: usize,
    pending_player: usize,
) -> Result<(), QuotaRejectReason> {
    if storage.len().saturating_add(pending_global) >= cfg.syncmatica.max_placements_global {
        return Err(QuotaRejectReason::GlobalPlacementLimit);
    }
    if !bypass_quota
        && player_placement_count(storage, player_uuid).saturating_add(pending_player)
            >= cfg.syncmatica.max_placements_per_player
    {
        return Err(QuotaRejectReason::PlayerPlacementLimit);
    }
    Ok(())
}

pub fn check_upload_bytes(
    cfg: &AkaiConfig,
    storage: &PlacementStorage,
    player_uuid: u128,
    incoming_total_bytes: u64,
    bypass_quota: bool,
) -> Result<(), QuotaRejectReason> {
    check_upload_bytes_with_pending(cfg, storage, player_uuid, incoming_total_bytes, 0, bypass_quota)
}

pub fn check_upload_bytes_with_pending(
    cfg: &AkaiConfig,
    storage: &PlacementStorage,
    player_uuid: u128,
    incoming_total_bytes: u64,
    other_pending_bytes: u64,
    bypass_quota: bool,
) -> Result<(), QuotaRejectReason> {
    if !bypass_quota && incoming_total_bytes > cfg.syncmatica.max_file_size_bytes {
        return Err(QuotaRejectReason::FileTooLarge);
    }
    if cfg.syncmatica.quota_enabled && !bypass_quota {
        let already = player_used_bytes(storage, player_uuid).saturating_add(other_pending_bytes);
        if already.saturating_add(incoming_total_bytes) > cfg.syncmatica.quota_limit_bytes {
            return Err(QuotaRejectReason::ByteQuotaExceeded);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::syncmatica::protocol::{
        BlockPosition, Mirror, PlayerIdentity, Rotation, ServerPlacement,
    };

    fn dummy_placement(id: &str, owner_uuid: u128, size: u64) -> ServerPlacement {
        ServerPlacement {
            id: id.to_string(),
            file_name: "test".to_string(),
            display_name: "test".to_string(),
            hash: "aaaaaaaa-bbbb-3ccc-8ddd-eeeeeeeeeeee".to_string(),
            owner: PlayerIdentity {
                uuid: format_uuid(owner_uuid),
                name: "Tester".to_string(),
            },
            last_modified_by: PlayerIdentity {
                uuid: format_uuid(owner_uuid),
                name: "Tester".to_string(),
            },
            litematic_version: None,
            data_version: None,
            origin: BlockPosition::default(),
            rotation: Rotation::None,
            mirror: Mirror::None,
            sub_region_data: Vec::new(),
            file_size_bytes: size,
            created_at_ms: 0,
        }
    }

    #[test]
    fn quota_enforces_max_file_size_byte_quota_and_bypass() {
        let mut cfg = AkaiConfig::default();
        cfg.syncmatica.max_file_size_bytes = 200;
        cfg.syncmatica.quota_enabled = true;
        cfg.syncmatica.quota_limit_bytes = 300;
        cfg.syncmatica.max_placements_per_player = 2;

        let mut storage = PlacementStorage::default();
        let alice = 0xA11Cu128;
        storage.insert(dummy_placement("00000000-0000-0000-0000-000000000001", alice, 180));

        assert_eq!(
            check_upload_bytes(&cfg, &storage, alice, 201, false),
            Err(QuotaRejectReason::FileTooLarge)
        );
        assert_eq!(
            check_upload_bytes(&cfg, &storage, alice, 150, false),
            Err(QuotaRejectReason::ByteQuotaExceeded)
        );
        assert_eq!(check_upload_bytes(&cfg, &storage, alice, 100, false), Ok(()));
        assert_eq!(check_upload_bytes(&cfg, &storage, alice, 500, true), Ok(()));
    }
}
