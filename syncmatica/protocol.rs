
use serde::{Deserialize, Serialize};

use crate::util::wire::{WireReader, WireWriter};

pub const CHANNEL_SYNCMATICA: &str = "syncmatica:main";
pub const SYNCMATICA_VERSION: &str = "0.3.14-akai";
pub const MAX_CHUNK_SIZE: usize = 16_384;
pub const MAX_WIRE_CHUNK_LEN: usize = 65_536;

/// All 18 Syncmatica Play sub-channels under `syncmatica:main`.
/// Note: `Message` is intentionally spelled `syncmatica:mesage` (single `s`) for upstream compat.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PacketType {
    RegisterMetadata,
    CancelShare,
    RequestDownload,
    SendLitematic,
    ReceivedLitematic,
    FinishedLitematic,
    CancelLitematic,
    RemoveSyncmatic,
    RegisterVersion,
    ConfirmUser,
    FeatureRequest,
    Feature,
    Modify,
    ModifyRequest,
    ModifyRequestDeny,
    ModifyRequestAccept,
    ModifyFinish,
    Message,
}

impl PacketType {
    pub const ALL: [PacketType; 18] = [
        Self::RegisterMetadata,
        Self::CancelShare,
        Self::RequestDownload,
        Self::SendLitematic,
        Self::ReceivedLitematic,
        Self::FinishedLitematic,
        Self::CancelLitematic,
        Self::RemoveSyncmatic,
        Self::RegisterVersion,
        Self::ConfirmUser,
        Self::FeatureRequest,
        Self::Feature,
        Self::Modify,
        Self::ModifyRequest,
        Self::ModifyRequestDeny,
        Self::ModifyRequestAccept,
        Self::ModifyFinish,
        Self::Message,
    ];

    pub const fn identifier(self) -> &'static str {
        match self {
            Self::RegisterMetadata => "syncmatica:register_metadata",
            Self::CancelShare => "syncmatica:cancel_share",
            Self::RequestDownload => "syncmatica:request_download",
            Self::SendLitematic => "syncmatica:send_litematic",
            Self::ReceivedLitematic => "syncmatica:received_litematic",
            Self::FinishedLitematic => "syncmatica:finished_litematic",
            Self::CancelLitematic => "syncmatica:cancel_litematic",
            Self::RemoveSyncmatic => "syncmatica:remove_syncmatic",
            Self::RegisterVersion => "syncmatica:register_version",
            Self::ConfirmUser => "syncmatica:confirm_user",
            Self::FeatureRequest => "syncmatica:feature_request",
            Self::Feature => "syncmatica:feature",
            Self::Modify => "syncmatica:modify",
            Self::ModifyRequest => "syncmatica:modify_request",
            Self::ModifyRequestDeny => "syncmatica:modify_request_deny",
            Self::ModifyRequestAccept => "syncmatica:modify_request_accept",
            Self::ModifyFinish => "syncmatica:modify_finish",
            Self::Message => "syncmatica:mesage",
        }
    }

    pub fn from_identifier(id: &str) -> Option<Self> {
        match id {
            "syncmatica:register_metadata" => Some(Self::RegisterMetadata),
            "syncmatica:cancel_share" => Some(Self::CancelShare),
            "syncmatica:request_download" => Some(Self::RequestDownload),
            "syncmatica:send_litematic" => Some(Self::SendLitematic),
            "syncmatica:received_litematic" => Some(Self::ReceivedLitematic),
            "syncmatica:finished_litematic" => Some(Self::FinishedLitematic),
            "syncmatica:cancel_litematic" => Some(Self::CancelLitematic),
            "syncmatica:remove_syncmatic" => Some(Self::RemoveSyncmatic),
            "syncmatica:register_version" => Some(Self::RegisterVersion),
            "syncmatica:confirm_user" => Some(Self::ConfirmUser),
            "syncmatica:feature_request" => Some(Self::FeatureRequest),
            "syncmatica:feature" => Some(Self::Feature),
            "syncmatica:modify" => Some(Self::Modify),
            "syncmatica:modify_request" => Some(Self::ModifyRequest),
            "syncmatica:modify_request_deny" => Some(Self::ModifyRequestDeny),
            "syncmatica:modify_request_accept" => Some(Self::ModifyRequestAccept),
            "syncmatica:modify_finish" => Some(Self::ModifyFinish),
            "syncmatica:mesage" => Some(Self::Message),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Feature {
    Core,
    Feature,
    Modify,
    Message,
    Quota,
    Debug,
    CoreEx,
    Version,
    DisplayName,
}

impl Feature {
    pub const ALL: [Feature; 9] = [
        Self::Core,
        Self::Feature,
        Self::Modify,
        Self::Message,
        Self::Quota,
        Self::Debug,
        Self::CoreEx,
        Self::Version,
        Self::DisplayName,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Core => "CORE",
            Self::Feature => "FEATURE",
            Self::Modify => "MODIFY",
            Self::Message => "MESSAGE",
            Self::Quota => "QUOTA",
            Self::Debug => "DEBUG",
            Self::CoreEx => "CORE_EX",
            Self::Version => "VERSION",
            Self::DisplayName => "DISPLAY_NAME",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim() {
            "CORE" => Some(Self::Core),
            "FEATURE" => Some(Self::Feature),
            "MODIFY" => Some(Self::Modify),
            "MESSAGE" => Some(Self::Message),
            "QUOTA" => Some(Self::Quota),
            "DEBUG" => Some(Self::Debug),
            "CORE_EX" => Some(Self::CoreEx),
            "VERSION" => Some(Self::Version),
            "DISPLAY_NAME" => Some(Self::DisplayName),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FeatureSet {
    bits: u16,
}

impl FeatureSet {
    const fn bit(feature: Feature) -> u16 {
        match feature {
            Feature::Core => 1 << 0,
            Feature::Feature => 1 << 1,
            Feature::Modify => 1 << 2,
            Feature::Message => 1 << 3,
            Feature::Quota => 1 << 4,
            Feature::Debug => 1 << 5,
            Feature::CoreEx => 1 << 6,
            Feature::Version => 1 << 7,
            Feature::DisplayName => 1 << 8,
        }
    }

    pub const fn empty() -> Self {
        Self { bits: 0 }
    }

    pub const fn server_supported() -> Self {
        Self {
            bits: (1 << 0)
                | (1 << 1)
                | (1 << 2)
                | (1 << 3)
                | (1 << 4)
                | (1 << 5)
                | (1 << 6)
                | (1 << 7)
                | (1 << 8),
        }
    }

    pub fn from_version_string(version: &str) -> Option<Self> {
        let trimmed = version.trim();
        if trimmed == "0.1" || trimmed.starts_with("0.1.") {
            Some(Self {
                bits: Self::bit(Feature::Core),
            })
        } else {
            None
        }
    }

    pub fn from_wire_string(raw: &str) -> Self {
        let mut set = Self::empty();
        for line in raw.lines() {
            if let Some(f) = Feature::parse(line) {
                set.insert(f);
            }
        }
        set
    }

    pub fn to_wire_string(&self) -> String {
        Feature::ALL
            .iter()
            .copied()
            .filter(|f| self.has(*f))
            .map(Feature::as_str)
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub const fn intersect(&self, other: &Self) -> Self {
        Self {
            bits: self.bits & other.bits,
        }
    }

    pub const fn has(&self, feature: Feature) -> bool {
        (self.bits & Self::bit(feature)) != 0
    }

    pub fn insert(&mut self, feature: Feature) {
        self.bits |= Self::bit(feature);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageType {
    Success,
    Info,
    Warning,
    Error,
}

impl MessageType {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Success => "SUCCESS",
            Self::Info => "INFO",
            Self::Warning => "WARNING",
            Self::Error => "ERROR",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Rotation {
    #[default]
    None,
    #[serde(rename = "CLOCKWISE_90")]
    Clockwise90,
    #[serde(rename = "CLOCKWISE_180")]
    Clockwise180,
    #[serde(rename = "COUNTERCLOCKWISE_90")]
    Counterclockwise90,
}

impl Rotation {
    pub const fn ordinal(self) -> i32 {
        match self {
            Self::None => 0,
            Self::Clockwise90 => 1,
            Self::Clockwise180 => 2,
            Self::Counterclockwise90 => 3,
        }
    }

    pub fn from_ordinal(ord: i32) -> Result<Self, String> {
        match ord {
            0 => Ok(Self::None),
            1 => Ok(Self::Clockwise90),
            2 => Ok(Self::Clockwise180),
            3 => Ok(Self::Counterclockwise90),
            _ => Err(format!("invalid Rotation ordinal: {ord}")),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Mirror {
    #[default]
    None,
    #[serde(rename = "LEFT_RIGHT")]
    LeftRight,
    #[serde(rename = "FRONT_BACK")]
    FrontBack,
}

impl Mirror {
    pub const fn ordinal(self) -> i32 {
        match self {
            Self::None => 0,
            Self::LeftRight => 1,
            Self::FrontBack => 2,
        }
    }

    pub fn from_ordinal(ord: i32) -> Result<Self, String> {
        match ord {
            0 => Ok(Self::None),
            1 => Ok(Self::LeftRight),
            2 => Ok(Self::FrontBack),
            _ => Err(format!("invalid Mirror ordinal: {ord}")),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerIdentity {
    pub uuid: String,
    pub name: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlockPosition {
    pub dimension: String,
    pub position: [i32; 3],
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubRegionPlacement {
    pub name: String,
    pub position: [i32; 3],
    pub rotation: Rotation,
    pub mirror: Mirror,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerPlacement {
    pub id: String,
    pub file_name: String,
    pub display_name: String,
    pub hash: String,
    pub owner: PlayerIdentity,
    pub last_modified_by: PlayerIdentity,
    pub litematic_version: Option<i32>,
    pub data_version: Option<i32>,
    pub origin: BlockPosition,
    pub rotation: Rotation,
    pub mirror: Mirror,
    #[serde(default)]
    pub sub_region_data: Vec<SubRegionPlacement>,
    #[serde(default)]
    pub file_size_bytes: u64,
    #[serde(default)]
    pub created_at_ms: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModifyData {
    pub origin: BlockPosition,
    pub rotation: Rotation,
    pub mirror: Mirror,
    pub sub_region_data: Vec<SubRegionPlacement>,
}

pub fn encode_envelope(pkt_type: PacketType, body: &[u8]) -> Vec<u8> {
    let mut w = WireWriter::with_capacity(body.len() + 48);
    let _ = w.write_identifier(pkt_type.identifier());
    w.write_bytes(body);
    w.into_bytes()
}

pub fn decode_envelope(payload: &[u8]) -> Result<(PacketType, &[u8]), String> {
    let mut r = WireReader::new(payload);
    let sub_id = r.read_identifier()?;
    let pkt_type = PacketType::from_identifier(&sub_id)
        .ok_or_else(|| format!("unknown Syncmatica sub-channel: {sub_id}"))?;
    Ok((pkt_type, r.read_rest()))
}

pub fn encode_metadata(
    placement: &ServerPlacement,
    features: &FeatureSet,
    w: &mut WireWriter,
) -> Result<(), String> {
    let id = crate::util::crypto::parse_uuid(&placement.id)
        .ok_or_else(|| format!("invalid placement uuid {}", placement.id))?;
    let hash = crate::util::crypto::parse_uuid(&placement.hash)
        .ok_or_else(|| format!("invalid placement hash {}", placement.hash))?;

    w.write_uuid(id);
    w.write_utf(&placement.file_name, 32_767)?;
    w.write_uuid(hash);

    if features.has(Feature::DisplayName) {
        w.write_utf(&placement.display_name, 32_767)?;
    }

    if features.has(Feature::CoreEx) {
        let owner_uuid = crate::util::crypto::parse_uuid(&placement.owner.uuid).unwrap_or(0);
        let mod_uuid =
            crate::util::crypto::parse_uuid(&placement.last_modified_by.uuid).unwrap_or(owner_uuid);
        w.write_uuid(owner_uuid);
        w.write_utf(&placement.owner.name, 32_767)?;
        w.write_uuid(mod_uuid);
        w.write_utf(&placement.last_modified_by.name, 32_767)?;
    }

    if features.has(Feature::Version) {
        w.write_varint(placement.litematic_version.unwrap_or(0));
        w.write_varint(placement.data_version.unwrap_or(0));
    }

    encode_position_data(
        &placement.origin,
        placement.rotation,
        placement.mirror,
        &placement.sub_region_data,
        features,
        w,
    )
}

pub fn decode_metadata(
    r: &mut WireReader<'_>,
    features: &FeatureSet,
    fallback_player_uuid: u128,
    fallback_player_name: &str,
) -> Result<ServerPlacement, String> {
    let id = r.read_uuid()?;
    let raw_name = r.read_utf(32_767)?;
    let file_name = clean_file_name(&raw_name)?;
    let hash = r.read_uuid()?;

    let display_name = if features.has(Feature::DisplayName) {
        r.read_utf(128)?
    } else {
        file_name.clone()
    };

    let (owner, last_modified_by) = if features.has(Feature::CoreEx) {
        let owner_uuid = r.read_uuid()?;
        let owner_name = r.read_utf(64)?;
        let mod_uuid = r.read_uuid()?;
        let mod_name = r.read_utf(64)?;
        (
            PlayerIdentity {
                uuid: crate::util::crypto::format_uuid(owner_uuid),
                name: owner_name,
            },
            PlayerIdentity {
                uuid: crate::util::crypto::format_uuid(mod_uuid),
                name: mod_name,
            },
        )
    } else {
        let fallback = PlayerIdentity {
            uuid: crate::util::crypto::format_uuid(fallback_player_uuid),
            name: fallback_player_name.to_string(),
        };
        (fallback.clone(), fallback)
    };

    let (litematic_version, data_version) = if features.has(Feature::Version) {
        (Some(r.read_varint()?), Some(r.read_varint()?))
    } else {
        (None, None)
    };

    let modify = decode_position_data(r, features)?;

    Ok(ServerPlacement {
        id: crate::util::crypto::format_uuid(id),
        file_name,
        display_name,
        hash: crate::util::crypto::format_uuid(hash),
        owner,
        last_modified_by,
        litematic_version,
        data_version,
        origin: modify.origin,
        rotation: modify.rotation,
        mirror: modify.mirror,
        sub_region_data: modify.sub_region_data,
        file_size_bytes: 0,
        created_at_ms: 0,
    })
}

pub fn encode_position_data(
    origin: &BlockPosition,
    rotation: Rotation,
    mirror: Mirror,
    sub_regions: &[SubRegionPlacement],
    features: &FeatureSet,
    w: &mut WireWriter,
) -> Result<(), String> {
    w.write_block_pos(origin.position);
    w.write_utf(&origin.dimension, 128)?;
    w.write_i32_be(rotation.ordinal());
    w.write_i32_be(mirror.ordinal());

    if features.has(Feature::CoreEx) {
        w.write_i32_be(i32::try_from(sub_regions.len()).map_err(|_| "too many sub-regions")?);
        for sub in sub_regions {
            w.write_utf(&sub.name, 128)?;
            w.write_block_pos(sub.position);
            w.write_i32_be(sub.rotation.ordinal());
            w.write_i32_be(sub.mirror.ordinal());
        }
    }
    Ok(())
}

pub fn decode_position_data(
    r: &mut WireReader<'_>,
    features: &FeatureSet,
) -> Result<ModifyData, String> {
    let position = r.read_block_pos()?;
    let dimension = r.read_utf(128)?;
    let rotation = Rotation::from_ordinal(r.read_i32_be()?)?;
    let mirror = Mirror::from_ordinal(r.read_i32_be()?)?;

    let mut sub_region_data = Vec::new();
    if features.has(Feature::CoreEx) {
        let count = r.read_i32_be()?;
        if !(0..=256).contains(&count) {
            return Err(format!("invalid sub-region count {count}"));
        }
        let count_usize = count as usize;
        if count_usize > r.remaining() / 17 {
            return Err(format!("sub-region count {count} exceeds remaining payload"));
        }
        sub_region_data.reserve(count_usize);
        for _ in 0..count_usize {
            let name = r.read_utf(128)?;
            let sub_pos = r.read_block_pos()?;
            let sub_rot = Rotation::from_ordinal(r.read_i32_be()?)?;
            let sub_mir = Mirror::from_ordinal(r.read_i32_be()?)?;
            sub_region_data.push(SubRegionPlacement {
                name,
                position: sub_pos,
                rotation: sub_rot,
                mirror: sub_mir,
            });
        }
    }

    Ok(ModifyData {
        origin: BlockPosition {
            dimension,
            position,
        },
        rotation,
        mirror,
        sub_region_data,
    })
}

/// Sanitize a Syncmatica filename, rejecting path traversal or invalid empty stems.
pub fn clean_file_name(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim().replace('\0', "");
    let base = trimmed
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .trim_end_matches(".litematic")
        .trim();
    let cleaned: String = base
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|'))
        .take(128)
        .collect();
    let cleaned = cleaned.trim().trim_end_matches('.').trim();
    if cleaned.is_empty() || cleaned == "." || cleaned == ".." || cleaned.contains("..") {
        return Err(format!("invalid Syncmatica filename: {raw:?}"));
    }
    let upper = cleaned.to_ascii_uppercase();
    let stem = upper.split('.').next().unwrap_or("");
    if matches!(
        stem,
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    ) {
        return Err(format!("reserved Syncmatica filename: {raw:?}"));
    }
    Ok(cleaned.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_18_packet_types_and_mesage_typo_round_trip() {
        assert_eq!(PacketType::ALL.len(), 18);
        assert_eq!(PacketType::Message.identifier(), "syncmatica:mesage");
        for pkt in PacketType::ALL {
            let wire = encode_envelope(pkt, &[1, 2, 3]);
            let (decoded, rest) = decode_envelope(&wire).unwrap();
            assert_eq!(decoded, pkt);
            assert_eq!(rest, &[1, 2, 3]);
        }
    }

    #[test]
    fn feature_set_version_fallback_and_wire_serialization() {
        let legacy = FeatureSet::from_version_string("0.1").unwrap();
        assert!(legacy.has(Feature::Core));
        assert!(!legacy.has(Feature::CoreEx));
        assert!(FeatureSet::from_version_string("0.1.5").is_some());
        assert!(FeatureSet::from_version_string("0.3.14").is_none());

        let full = FeatureSet::server_supported();
        let encoded = full.to_wire_string();
        let parsed = FeatureSet::from_wire_string(&encoded);
        assert_eq!(parsed, full);
    }

    #[test]
    fn metadata_and_modify_data_wire_round_trip() {
        let features = FeatureSet::server_supported();
        let placement = ServerPlacement {
            id: "11111111-2222-3333-4444-555555555555".to_string(),
            file_name: "iron_farm".to_string(),
            display_name: "Iron Farm v2".to_string(),
            hash: "aaaaaaaa-bbbb-3ccc-8ddd-eeeeeeeeeeee".to_string(),
            owner: PlayerIdentity {
                uuid: "00000000-0000-0000-0000-000000000001".to_string(),
                name: "Alice".to_string(),
            },
            last_modified_by: PlayerIdentity {
                uuid: "00000000-0000-0000-0000-000000000002".to_string(),
                name: "Bob".to_string(),
            },
            litematic_version: Some(7),
            data_version: Some(4189),
            origin: BlockPosition {
                dimension: "minecraft:overworld".to_string(),
                position: [-120, 64, 512],
            },
            rotation: Rotation::Clockwise90,
            mirror: Mirror::FrontBack,
            sub_region_data: vec![SubRegionPlacement {
                name: "KillChamber".to_string(),
                position: [12, -4, 8],
                rotation: Rotation::Counterclockwise90,
                mirror: Mirror::LeftRight,
            }],
            file_size_bytes: 0,
            created_at_ms: 0,
        };

        let mut w = WireWriter::new();
        encode_metadata(&placement, &features, &mut w).unwrap();
        let raw = w.into_bytes();

        let mut r = WireReader::new(&raw);
        let decoded = decode_metadata(&mut r, &features, 1, "Fallback").unwrap();
        assert_eq!(decoded, placement);
        assert_eq!(r.remaining(), 0);
    }

    #[test]
    fn clean_file_name_blocks_windows_reserved_and_illegal_chars() {
        assert!(clean_file_name("CON").is_err());
        assert!(clean_file_name("nul.litematic").is_err());
        assert!(clean_file_name("COM1.litematic").is_err());
        assert_eq!(clean_file_name("my:base*v1?.litematic").unwrap(), "mybasev1");
    }
}
