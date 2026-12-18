use std::collections::{HashMap, HashSet};
use std::fmt;
use std::hash::{BuildHasherDefault, Hash, Hasher};
use std::ops::Deref;
use std::sync::{OnceLock, RwLock};

use serde::{Deserialize, Deserializer, Serialize, Serializer};

// ---------------------------------------------------------------------------
// Ultra-fast zero-dependency FxHash (rustc-hash algorithm) for internal hot maps
// ---------------------------------------------------------------------------

#[derive(Default, Clone)]
pub struct FxHasher {
    hash: u64,
}

const FX_K: u64 = 0x517c_c1b7_2722_0a95;

impl FxHasher {
    #[inline(always)]
    fn add_to_hash(&mut self, i: u64) {
        self.hash = (self.hash.rotate_left(5) ^ i).wrapping_mul(FX_K);
    }
}

impl Hasher for FxHasher {
    #[inline]
    fn write(&mut self, mut bytes: &[u8]) {
        while bytes.len() >= 8 {
            let chunk = u64::from_ne_bytes(bytes[..8].try_into().unwrap());
            self.add_to_hash(chunk);
            bytes = &bytes[8..];
        }
        if bytes.len() >= 4 {
            let chunk = u32::from_ne_bytes(bytes[..4].try_into().unwrap()) as u64;
            self.add_to_hash(chunk);
            bytes = &bytes[4..];
        }
        if bytes.len() >= 2 {
            let chunk = u16::from_ne_bytes(bytes[..2].try_into().unwrap()) as u64;
            self.add_to_hash(chunk);
            bytes = &bytes[2..];
        }
        if let Some(&b) = bytes.first() {
            self.add_to_hash(b as u64);
        }
    }

    #[inline(always)]
    fn write_u8(&mut self, i: u8) {
        self.add_to_hash(i as u64);
    }
    #[inline(always)]
    fn write_u16(&mut self, i: u16) {
        self.add_to_hash(i as u64);
    }
    #[inline(always)]
    fn write_u32(&mut self, i: u32) {
        self.add_to_hash(i as u64);
    }
    #[inline(always)]
    fn write_u64(&mut self, i: u64) {
        self.add_to_hash(i);
    }
    #[inline(always)]
    fn write_usize(&mut self, i: usize) {
        self.add_to_hash(i as u64);
    }
    #[inline(always)]
    fn finish(&self) -> u64 {
        self.hash
    }
}

pub type FxBuildHasher = BuildHasherDefault<FxHasher>;
pub type FxHashMap<K, V> = HashMap<K, V, FxBuildHasher>;
pub type FxHashSet<K> = HashSet<K, FxBuildHasher>;

// ---------------------------------------------------------------------------
// Interned 2-byte `Copy` dimension key — makes `BlockCoord` 16 bytes & `Copy`!
// ---------------------------------------------------------------------------

const DIM_OVERWORLD: &str = "minecraft:overworld";
const DIM_NETHER: &str = "minecraft:the_nether";
const DIM_END: &str = "minecraft:the_end";

struct CustomDimInterner {
    by_name: FxHashMap<&'static str, u16>,
    names: Vec<&'static str>,
}

fn custom_dim_interner() -> &'static RwLock<CustomDimInterner> {
    static INTERNER: OnceLock<RwLock<CustomDimInterner>> = OnceLock::new();
    INTERNER.get_or_init(|| {
        RwLock::new(CustomDimInterner {
            by_name: FxHashMap::default(),
            names: Vec::new(),
        })
    })
}

/// Compact 2-byte interned dimension identifier (`Copy`, zero heap allocation on clone).
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DimKey(u16);

impl DimKey {
    pub const OVERWORLD: Self = Self(0);
    pub const NETHER: Self = Self(1);
    pub const END: Self = Self(2);

    #[inline]
    pub fn intern(dim: &str) -> Self {
        match dim {
            DIM_OVERWORLD => Self(0),
            DIM_NETHER => Self(1),
            DIM_END => Self(2),
            other => {
                {
                    let guard = custom_dim_interner().read().unwrap_or_else(|e| e.into_inner());
                    if let Some(&id) = guard.by_name.get(other) {
                        return Self(id);
                    }
                }
                let mut guard = custom_dim_interner().write().unwrap_or_else(|e| e.into_inner());
                if let Some(&id) = guard.by_name.get(other) {
                    return Self(id);
                }
                let next_idx = guard.names.len() + 3;
                let id = u16::try_from(next_idx).unwrap_or(u16::MAX);
                let leaked: &'static str = Box::leak(other.to_owned().into_boxed_str());
                guard.names.push(leaked);
                guard.by_name.insert(leaked, id);
                Self(id)
            }
        }
    }

    #[inline]
    pub fn as_str(self) -> &'static str {
        match self.0 {
            0 => DIM_OVERWORLD,
            1 => DIM_NETHER,
            2 => DIM_END,
            idx => {
                let guard = custom_dim_interner().read().unwrap_or_else(|e| e.into_inner());
                guard
                    .names
                    .get((idx - 3) as usize)
                    .copied()
                    .unwrap_or(DIM_OVERWORLD)
            }
        }
    }
}

impl Default for DimKey {
    #[inline]
    fn default() -> Self {
        Self::OVERWORLD
    }
}

impl Deref for DimKey {
    type Target = str;
    #[inline]
    fn deref(&self) -> &str {
        self.as_str()
    }
}

impl AsRef<str> for DimKey {
    #[inline]
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl fmt::Display for DimKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl fmt::Debug for DimKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.as_str(), f)
    }
}

impl From<&str> for DimKey {
    #[inline]
    fn from(s: &str) -> Self {
        Self::intern(s)
    }
}

impl From<String> for DimKey {
    #[inline]
    fn from(s: String) -> Self {
        Self::intern(&s)
    }
}

impl From<&String> for DimKey {
    #[inline]
    fn from(s: &String) -> Self {
        Self::intern(s.as_str())
    }
}

impl PartialEq<str> for DimKey {
    #[inline]
    fn eq(&self, other: &str) -> bool {
        self.as_str() == other
    }
}

impl PartialEq<&str> for DimKey {
    #[inline]
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}

impl PartialEq<String> for DimKey {
    #[inline]
    fn eq(&self, other: &String) -> bool {
        self.as_str() == other.as_str()
    }
}

impl Serialize for DimKey {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for DimKey {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = std::borrow::Cow::<'de, str>::deserialize(deserializer)?;
        Ok(Self::intern(s.as_ref()))
    }
}

impl rusqlite::ToSql for DimKey {
    #[inline]
    fn to_sql(&self) -> rusqlite::Result<rusqlite::types::ToSqlOutput<'_>> {
        Ok(rusqlite::types::ToSqlOutput::Borrowed(
            rusqlite::types::ValueRef::Text(self.as_str().as_bytes()),
        ))
    }
}

/// Canonical 3D block coordinate scoped by interned dimension identifier (16 bytes, `Copy`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct BlockCoord {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub dim: DimKey,
}

impl Hash for BlockCoord {
    #[inline(always)]
    fn hash<H: Hasher>(&self, state: &mut H) {
        let xz = (self.x as u32 as u64) | ((self.z as u32 as u64) << 32);
        let yd = (self.y as u32 as u64) | ((self.dim.0 as u64) << 32);
        state.write_u64(xz);
        state.write_u64(yd);
    }
}

impl BlockCoord {
    #[inline]
    pub fn new(dim: impl AsRef<str>, x: i32, y: i32, z: i32) -> Self {
        Self {
            dim: DimKey::intern(dim.as_ref()),
            x,
            y,
            z,
        }
    }

    #[inline]
    pub fn from_array(dim: impl AsRef<str>, pos: [i32; 3]) -> Self {
        Self::new(dim, pos[0], pos[1], pos[2])
    }

    #[inline]
    pub fn to_array(&self) -> [i32; 3] {
        [self.x, self.y, self.z]
    }

    #[inline]
    pub fn offset(&self, facing: Facing, dist: i32) -> Self {
        let (dx, dy, dz) = facing.delta();
        Self {
            dim: self.dim,
            x: self.x.saturating_add(dx.saturating_mul(dist)),
            y: self.y.saturating_add(dy.saturating_mul(dist)),
            z: self.z.saturating_add(dz.saturating_mul(dist)),
        }
    }

    #[inline]
    pub fn neighbors_6(&self) -> [Self; 6] {
        [
            Self { dim: self.dim, x: self.x, y: self.y, z: self.z.saturating_sub(1) },
            Self { dim: self.dim, x: self.x, y: self.y, z: self.z.saturating_add(1) },
            Self { dim: self.dim, x: self.x.saturating_add(1), y: self.y, z: self.z },
            Self { dim: self.dim, x: self.x.saturating_sub(1), y: self.y, z: self.z },
            Self { dim: self.dim, x: self.x, y: self.y.saturating_add(1), z: self.z },
            Self { dim: self.dim, x: self.x, y: self.y.saturating_sub(1), z: self.z },
        ]
    }

    #[inline]
    pub fn manhattan_distance(&self, other: &Self) -> Option<i64> {
        if self.dim != other.dim {
            return None;
        }
        Some(
            (i64::from(self.x) - i64::from(other.x)).abs()
                + (i64::from(self.y) - i64::from(other.y)).abs()
                + (i64::from(self.z) - i64::from(other.z)).abs(),
        )
    }

    #[inline]
    pub fn distance_sq(&self, other: &Self) -> Option<i64> {
        if self.dim != other.dim {
            return None;
        }
        let dx = i64::from(self.x) - i64::from(other.x);
        let dy = i64::from(self.y) - i64::from(other.y);
        let dz = i64::from(self.z) - i64::from(other.z);
        Some(dx * dx + dy * dy + dz * dz)
    }

    pub fn key_string(&self) -> String {
        format!("{}:{},{},{}", self.dim.as_str(), self.x, self.y, self.z)
    }

    pub fn parse_key(s: &str) -> Option<Self> {
        let (dim, coords) = s.rsplit_once(':')?;
        if dim.is_empty() {
            return None;
        }
        let mut parts = coords.split(',');
        let x = parts.next()?.parse().ok()?;
        let y = parts.next()?.parse().ok()?;
        let z = parts.next()?.parse().ok()?;
        if parts.next().is_some() {
            return None;
        }
        Some(Self::new(dim, x, y, z))
    }
}

/// 6-way block facing direction (matches Networks `NetworkDirectional` / `FacingPreset`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Facing {
    #[default]
    North,
    South,
    East,
    West,
    Up,
    Down,
}

impl Facing {
    pub const ALL: [Facing; 6] = [
        Facing::North,
        Facing::South,
        Facing::East,
        Facing::West,
        Facing::Up,
        Facing::Down,
    ];

    pub fn delta(self) -> (i32, i32, i32) {
        match self {
            Facing::North => (0, 0, -1),
            Facing::South => (0, 0, 1),
            Facing::East => (1, 0, 0),
            Facing::West => (-1, 0, 0),
            Facing::Up => (0, 1, 0),
            Facing::Down => (0, -1, 0),
        }
    }

    pub fn opposite(self) -> Self {
        match self {
            Facing::North => Facing::South,
            Facing::South => Facing::North,
            Facing::East => Facing::West,
            Facing::West => Facing::East,
            Facing::Up => Facing::Down,
            Facing::Down => Facing::Up,
        }
    }

    pub fn cycle(self) -> Self {
        match self {
            Facing::North => Facing::East,
            Facing::East => Facing::South,
            Facing::South => Facing::West,
            Facing::West => Facing::Up,
            Facing::Up => Facing::Down,
            Facing::Down => Facing::North,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Facing::North => "north",
            Facing::South => "south",
            Facing::East => "east",
            Facing::West => "west",
            Facing::Up => "up",
            Facing::Down => "down",
        }
    }

    pub fn from_name(s: &str) -> Option<Self> {
        let t = s.trim();
        if t.eq_ignore_ascii_case("north") || t.eq_ignore_ascii_case("n") {
            Some(Facing::North)
        } else if t.eq_ignore_ascii_case("south") || t.eq_ignore_ascii_case("s") {
            Some(Facing::South)
        } else if t.eq_ignore_ascii_case("east") || t.eq_ignore_ascii_case("e") {
            Some(Facing::East)
        } else if t.eq_ignore_ascii_case("west") || t.eq_ignore_ascii_case("w") {
            Some(Facing::West)
        } else if t.eq_ignore_ascii_case("up") || t.eq_ignore_ascii_case("u") {
            Some(Facing::Up)
        } else if t.eq_ignore_ascii_case("down") || t.eq_ignore_ascii_case("d") {
            Some(Facing::Down)
        } else {
            None
        }
    }
}

/// All node types from `Networks` (`io.github.sefiraat.networks.network.NodeType`)
/// and `NetworksExpansion` (including CellNet, Drawers, Chains, Assembly, Workbenches).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeType {
    // Core Networks nodes
    Controller,
    Bridge,
    StorageMonitor,
    Import,
    Export,
    Grid,
    Cell,
    Grabber,
    Pusher,
    Cutter,
    Paster,
    Vacuum,
    Purger,
    Crafter,
    PowerNode,
    PowerOutlet,
    PowerDisplay,
    Encoder,
    GreedyBlock,
    WirelessTransmitter,
    WirelessReceiver,

    // NetworksExpansion nodes
    AdvancedGreedyBlock,
    AdvancedImport,
    AdvancedExport,
    AdvancedPurger,
    Transfer,
    TransferPusher,
    TransferGrabber,
    LineTransfer,
    LineTransferPusher,
    LineTransferGrabber,
    LineTransferVanillaPusher,
    LineTransferVanillaGrabber,
    InputOnlyMonitor,
    OutputOnlyMonitor,
    Decoder,
    LinePowerOutlet,
    QuantumManager,
    DrawerManager,
    CrafterManager,
    FlowViewer,
    AdvancedVacuum,
    AdvancedWirelessTransmitter,
    ItemDifferenter,
    StorageCardConverter,
    FacingPresetter,
    VisualGrid,
    HangingGrid,
    SwitchingMonitor,
    SmartGrabber,

    // Storage & Unit blocks
    QuantumStorage,
    NetworksDrawer,
    SimpleStorageChest,

    // CellNet / Drive / EnderDrive
    CellDrive,
    EnderDrive,
    DriveMonitor,
    CellCleaner,
    CellConverter,
    CellQuantumConverter,

    // Chain Transport Framework
    ChainGrabber,
    ChainPusher,
    ChainTransceiver,

    // Assembly Automation
    AssemblyDrive,
    AssemblyMonitor,
    AssemblyWorkshop,

    // Utility / Workbenches / Misc
    NetworkCraftingTable,
    ExpansionWorkbench,
    QuantumWorkbench,
    StorageUnitUpgradeTable,
    DueMachine,
    Offsetter,
}

impl NodeType {
    /// Returns true if this node counts against `NetworkRoot`'s max node limit.
    pub fn counts_as_network_node(self) -> bool {
        !matches!(
            self,
            NodeType::HangingGrid
                | NodeType::SwitchingMonitor
                | NodeType::QuantumStorage
                | NodeType::NetworksDrawer
                | NodeType::SimpleStorageChest
                | NodeType::NetworkCraftingTable
                | NodeType::ExpansionWorkbench
                | NodeType::QuantumWorkbench
                | NodeType::StorageUnitUpgradeTable
                | NodeType::CellCleaner
                | NodeType::CellConverter
                | NodeType::CellQuantumConverter
        )
    }

    /// Returns true if this block propagates network connectivity to its 6 neighbors.
    pub fn propagates_network(self) -> bool {
        matches!(
            self,
            NodeType::Controller
                | NodeType::Bridge
                | NodeType::StorageMonitor
                | NodeType::InputOnlyMonitor
                | NodeType::OutputOnlyMonitor
                | NodeType::Import
                | NodeType::Export
                | NodeType::AdvancedImport
                | NodeType::AdvancedExport
                | NodeType::Grid
                | NodeType::VisualGrid
                | NodeType::Cell
                | NodeType::Grabber
                | NodeType::Pusher
                | NodeType::SmartGrabber
                | NodeType::Cutter
                | NodeType::Paster
                | NodeType::Vacuum
                | NodeType::AdvancedVacuum
                | NodeType::Purger
                | NodeType::AdvancedPurger
                | NodeType::Crafter
                | NodeType::PowerNode
                | NodeType::PowerOutlet
                | NodeType::LinePowerOutlet
                | NodeType::PowerDisplay
                | NodeType::Encoder
                | NodeType::Decoder
                | NodeType::GreedyBlock
                | NodeType::AdvancedGreedyBlock
                | NodeType::WirelessTransmitter
                | NodeType::AdvancedWirelessTransmitter
                | NodeType::WirelessReceiver
                | NodeType::Transfer
                | NodeType::TransferPusher
                | NodeType::TransferGrabber
                | NodeType::LineTransfer
                | NodeType::LineTransferPusher
                | NodeType::LineTransferGrabber
                | NodeType::LineTransferVanillaPusher
                | NodeType::LineTransferVanillaGrabber
                | NodeType::QuantumManager
                | NodeType::DrawerManager
                | NodeType::CrafterManager
                | NodeType::FlowViewer
                | NodeType::CellDrive
                | NodeType::EnderDrive
                | NodeType::DriveMonitor
                | NodeType::ChainGrabber
                | NodeType::ChainPusher
                | NodeType::ChainTransceiver
                | NodeType::AssemblyDrive
                | NodeType::AssemblyMonitor
                | NodeType::AssemblyWorkshop
                | NodeType::DueMachine
                | NodeType::Offsetter
        )
    }

    pub fn is_storage_monitor(self) -> bool {
        matches!(
            self,
            NodeType::StorageMonitor | NodeType::InputOnlyMonitor | NodeType::OutputOnlyMonitor
        )
    }

    pub fn is_wireless_transmitter(self) -> bool {
        matches!(
            self,
            NodeType::WirelessTransmitter | NodeType::AdvancedWirelessTransmitter
        )
    }
}

/// Canonical item identity used across QuantumStorage, Drawers, Cells, Grids, Crafters, and Transfers.
/// Works seamlessly with both vanilla items (`minecraft:diamond`, etc.) and custom NetworksExpansion items
/// tagged with `custom_item_id` (e.g. `NTW_CONTROLLER`).
fn serialize_arc_str<S>(v: &std::sync::Arc<str>, s: S) -> Result<S::Ok, S::Error>
where
    S: serde::Serializer,
{
    s.serialize_str(v.as_ref())
}

fn serialize_opt_arc_str<S>(v: &Option<std::sync::Arc<str>>, s: S) -> Result<S::Ok, S::Error>
where
    S: serde::Serializer,
{
    match v {
        Some(inner) => s.serialize_some(inner.as_ref()),
        None => s.serialize_none(),
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(from = "ItemKeyRaw")]
pub struct ItemKey {
    /// Vanilla Minecraft item identifier, e.g. `"minecraft:diamond"` (Arc-shared for O(1) clone).
    #[serde(serialize_with = "serialize_arc_str")]
    pub item_id: std::sync::Arc<str>,
    /// Optional NetworksExpansion / Akai custom item ID stored in `custom_data`.
    #[serde(default, skip_serializing_if = "Option::is_none", serialize_with = "serialize_opt_arc_str")]
    pub custom_item_id: Option<std::sync::Arc<str>>,
    /// Optional custom display name (plain or JSON text).
    #[serde(default, skip_serializing_if = "Option::is_none", serialize_with = "serialize_opt_arc_str")]
    pub display_name: Option<std::sync::Arc<str>>,
    /// Optional lore lines.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lore: Vec<String>,
    /// Canonical serialized component/NBT bytes (excluding stack count).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub nbt_bytes: Vec<u8>,
    /// Deterministic precomputed 64-bit FNV-1a fingerprint for O(1) hashing & fast equality.
    #[serde(default)]
    pub fingerprint: u64,
}

#[derive(Deserialize)]
struct ItemKeyRaw {
    item_id: String,
    #[serde(default)]
    custom_item_id: Option<String>,
    #[serde(default)]
    display_name: Option<String>,
    #[serde(default)]
    lore: Vec<String>,
    #[serde(default)]
    nbt_bytes: Vec<u8>,
    #[serde(default)]
    #[allow(dead_code)]
    fingerprint: u64,
}

impl From<ItemKeyRaw> for ItemKey {
    fn from(raw: ItemKeyRaw) -> Self {
        let mut key = Self {
            item_id: std::sync::Arc::from(raw.item_id),
            custom_item_id: raw.custom_item_id.map(std::sync::Arc::from),
            display_name: raw.display_name.map(std::sync::Arc::from),
            lore: raw.lore,
            nbt_bytes: raw.nbt_bytes,
            fingerprint: 0,
        };
        key.recompute_fingerprint();
        key
    }
}

impl PartialEq for ItemKey {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        if self.fingerprint != other.fingerprint {
            return false;
        }
        self.item_id == other.item_id
            && self.custom_item_id == other.custom_item_id
            && self.display_name == other.display_name
            && self.lore == other.lore
            && self.nbt_bytes == other.nbt_bytes
    }
}

impl Eq for ItemKey {}

impl Hash for ItemKey {
    #[inline(always)]
    fn hash<H: Hasher>(&self, state: &mut H) {
        state.write_u64(self.fingerprint);
    }
}

#[inline]
fn fnv1a_update(mut h: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

impl ItemKey {
    pub fn vanilla(item_id: impl AsRef<str>) -> Self {
        let item_id = std::sync::Arc::from(normalize_item_id(item_id.as_ref()));
        let mut key = Self {
            item_id,
            custom_item_id: None,
            display_name: None,
            lore: Vec::new(),
            nbt_bytes: Vec::new(),
            fingerprint: 0,
        };
        key.recompute_fingerprint();
        key
    }

    pub fn custom(
        vanilla_material: impl AsRef<str>,
        custom_item_id: impl Into<String>,
        display_name: Option<String>,
    ) -> Self {
        let mut key = Self {
            item_id: std::sync::Arc::from(normalize_item_id(vanilla_material.as_ref())),
            custom_item_id: Some(std::sync::Arc::from(custom_item_id.into())),
            display_name: display_name.map(std::sync::Arc::from),
            lore: Vec::new(),
            nbt_bytes: Vec::new(),
            fingerprint: 0,
        };
        key.recompute_fingerprint();
        key
    }

    pub fn with_display_name(mut self, display_name: impl Into<String>) -> Self {
        self.display_name = Some(std::sync::Arc::from(display_name.into()));
        self.recompute_fingerprint();
        self
    }

    pub fn with_nbt(mut self, nbt_bytes: Vec<u8>) -> Self {
        self.nbt_bytes = nbt_bytes;
        self.recompute_fingerprint();
        self
    }

    pub fn with_lore(mut self, lore: Vec<String>) -> Self {
        self.lore = lore;
        self.recompute_fingerprint();
        self
    }

    /// Computes a deterministic 64-bit FNV-1a fingerprint (stable across Rust releases & platforms).
    pub fn recompute_fingerprint(&mut self) {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        h = fnv1a_update(h, self.item_id.as_bytes());
        h = fnv1a_update(h, &[0xff]);
        if let Some(cid) = &self.custom_item_id {
            h = fnv1a_update(h, &[1]);
            h = fnv1a_update(h, cid.as_bytes());
        } else {
            h = fnv1a_update(h, &[0]);
        }
        h = fnv1a_update(h, &[0xff]);
        if let Some(name) = &self.display_name {
            h = fnv1a_update(h, &[1]);
            h = fnv1a_update(h, name.as_bytes());
        } else {
            h = fnv1a_update(h, &[0]);
        }
        h = fnv1a_update(h, &[0xff]);
        h = fnv1a_update(h, &(self.lore.len() as u32).to_le_bytes());
        for line in &self.lore {
            h = fnv1a_update(h, line.as_bytes());
            h = fnv1a_update(h, &[0xfe]);
        }
        h = fnv1a_update(h, &[0xff]);
        h = fnv1a_update(h, &self.nbt_bytes);
        self.fingerprint = h;
    }

    /// Returns true if `self` matches `other` under the requested `MatchOption`.
    #[inline]
    pub fn matches(&self, other: &Self, option: MatchOption) -> bool {
        match option {
            MatchOption::Exact => self == other,
            MatchOption::MaterialOnly => self.item_id == other.item_id,
            MatchOption::CustomIdOrMaterial => match (&self.custom_item_id, &other.custom_item_id) {
                (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
                (None, None) => self.item_id == other.item_id,
                _ => false,
            },
            MatchOption::IgnoreLore => {
                self.item_id == other.item_id
                    && self.custom_item_id == other.custom_item_id
                    && self.display_name == other.display_name
                    && self.nbt_bytes == other.nbt_bytes
            }
        }
    }

    /// Human-readable short label for search & display.
    pub fn searchable_name(&self) -> String {
        if let Some(name) = &self.display_name {
            name.to_string()
        } else if let Some(cid) = &self.custom_item_id {
            cid.to_string()
        } else {
            self.item_id
                .strip_prefix("minecraft:")
                .unwrap_or(&self.item_id)
                .replace('_', " ")
        }
    }

    /// Standard vanilla max stack size approximation.
    pub fn max_stack_size(&self) -> i32 {
        let base = self
            .item_id
            .strip_prefix("minecraft:")
            .unwrap_or(&self.item_id);
        if base.ends_with("_sword")
            || base.ends_with("_pickaxe")
            || base.ends_with("_axe")
            || base.ends_with("_shovel")
            || base.ends_with("_hoe")
            || base.ends_with("_helmet")
            || base.ends_with("_chestplate")
            || base.ends_with("_leggings")
            || base.ends_with("_boots")
            || base.ends_with("shulker_box")
            || base.starts_with("music_disc_")
            || matches!(
                base,
                "bow"
                    | "crossbow"
                    | "trident"
                    | "shield"
                    | "elytra"
                    | "flint_and_steel"
                    | "shears"
                    | "fishing_rod"
                    | "potion"
                    | "splash_potion"
                    | "lingering_potion"
                    | "enchanted_book"
                    | "water_bucket"
                    | "lava_bucket"
                    | "milk_bucket"
                    | "totem_of_undying"
                    | "spyglass"
                    | "bundle"
                    | "chest_minecart"
                    | "debug_stick"
            )
        {
            1
        } else if matches!(
            base,
            "ender_pearl" | "snowball" | "egg" | "bucket" | "honey_bottle" | "armor_stand"
        ) || base.ends_with("_sign")
            || base.ends_with("_banner")
        {
            16
        } else {
            64
        }
    }
}

pub fn normalize_item_id(id: &str) -> String {
    let trimmed = id.trim().to_ascii_lowercase();
    if trimmed.contains(':') {
        trimmed
    } else {
        format!("minecraft:{trimmed}")
    }
}

/// An item type paired with an arbitrary `i64` quantity (supports Quantum Storage & Drawers).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredItemStack {
    pub key: ItemKey,
    pub amount: i64,
}

impl StoredItemStack {
    pub fn new(key: ItemKey, amount: i64) -> Self {
        Self {
            key,
            amount: amount.max(0),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.amount <= 0
    }
}

/// Item comparison strategy (mirrors `MatchOption` / `MatchMode` in NetworksExpansion).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum MatchOption {
    #[default]
    Exact,
    MaterialOnly,
    CustomIdOrMaterial,
    IgnoreLore,
}

impl MatchOption {
    pub fn cycle(self) -> Self {
        match self {
            MatchOption::Exact => MatchOption::CustomIdOrMaterial,
            MatchOption::CustomIdOrMaterial => MatchOption::MaterialOnly,
            MatchOption::MaterialOnly => MatchOption::IgnoreLore,
            MatchOption::IgnoreLore => MatchOption::Exact,
        }
    }
}

/// Whitelist vs Blacklist filter mode (mirrors `FilterMode`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum FilterMode {
    #[default]
    Whitelist,
    Blacklist,
}

impl FilterMode {
    pub fn toggle(self) -> Self {
        match self {
            FilterMode::Whitelist => FilterMode::Blacklist,
            FilterMode::Blacklist => FilterMode::Whitelist,
        }
    }
}

/// Storage access permission mode (mirrors `AccessMode`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AccessMode {
    #[default]
    ReadWrite,
    InputOnly,
    OutputOnly,
    Locked,
}

impl AccessMode {
    pub fn allows_input(self) -> bool {
        matches!(self, AccessMode::ReadWrite | AccessMode::InputOnly)
    }

    pub fn allows_output(self) -> bool {
        matches!(self, AccessMode::ReadWrite | AccessMode::OutputOnly)
    }
}

/// Grid display sort order (mirrors `GridCache.SortOrder`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SortOrder {
    #[default]
    AmountDesc,
    AmountAsc,
    Alphabetical,
    ItemId,
}

impl SortOrder {
    pub fn cycle(self) -> Self {
        match self {
            SortOrder::AmountDesc => SortOrder::AmountAsc,
            SortOrder::AmountAsc => SortOrder::Alphabetical,
            SortOrder::Alphabetical => SortOrder::ItemId,
            SortOrder::ItemId => SortOrder::AmountDesc,
        }
    }
}

/// Quick transfer click mode in NewStyle Grids (mirrors `QuickTransferMode`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum QuickTransferMode {
    #[default]
    Single,
    HalfStack,
    FullStack,
    CustomAmount,
    AllMatching,
}

/// Supported recipe workbench types (mirrors `CraftType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CraftType {
    #[default]
    CraftingTable,
    ExpansionWorkbench,
    QuantumWorkbench,
    EnhancedCraftingTable,
    AncientAltar,
    ArmorForge,
    Compressor,
    GrindStone,
    Juicer,
    MagicWorkbench,
    OreCrusher,
    PressureChamber,
    Smeltery,
}

/// Chain transport distribution mode (mirrors `WorkMode`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum WorkMode {
    #[default]
    RoundRobin,
    Priority,
    Balanced,
}

/// Transfer direction mode for point/line transfer machines.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TransferDirection {
    Push,
    Grab,
    #[default]
    Both,
}

/// Request to withdraw items from a `NetworkRoot`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemRequest {
    pub key: ItemKey,
    pub amount: i64,
    #[serde(default)]
    pub match_option: MatchOption,
}

impl ItemRequest {
    pub fn new(key: ItemKey, amount: i64) -> Self {
        Self {
            key,
            amount: amount.max(0),
            match_option: MatchOption::Exact,
        }
    }

    pub fn with_match(mut self, option: MatchOption) -> Self {
        self.match_option = option;
        self
    }
}

/// Request from a Grid UI (includes player UUID & requested amount).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GridItemRequest {
    pub player_uuid: u128,
    pub request: ItemRequest,
}

/// Real-time item flow statistics for `ItemFlowViewer`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemFlowRecord {
    pub key: ItemKey,
    pub total_in: i64,
    pub total_out: i64,
    pub last_updated_ms: i64,
}

impl ItemFlowRecord {
    pub fn net_delta(&self) -> i64 {
        self.total_in.saturating_sub(self.total_out)
    }
}

/// Unified persisted state for any placed NetworksExpansion block.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NetworkMachineData {
    pub coord: BlockCoord,
    /// Exact NetworksExpansion item ID (e.g. `"NTW_CONTROLLER"`, `"NTW_QUANTUM_STORAGE_1"`).
    pub item_id: String,
    pub node_type: NodeType,
    pub owner_uuid: Option<String>,
    pub facing: Facing,
    pub filter_mode: FilterMode,
    pub match_option: MatchOption,
    pub access_mode: AccessMode,
    pub template_items: Vec<Option<ItemKey>>,
    pub max_distance: i32,
    pub tick_interval: u32,
    pub tick_counter: u32,
    pub power_stored: i64,
    pub power_capacity: i64,
    pub power_rate: i64,
    pub custom_amount: i32,
    pub transport_mode: TransferDirection,
    pub work_mode: WorkMode,
    pub extra: serde_json::Value,
}

impl NetworkMachineData {
    pub fn new(coord: BlockCoord, item_id: impl Into<String>, node_type: NodeType) -> Self {
        Self {
            coord,
            item_id: item_id.into(),
            node_type,
            owner_uuid: None,
            facing: Facing::North,
            filter_mode: FilterMode::Whitelist,
            match_option: MatchOption::Exact,
            access_mode: AccessMode::ReadWrite,
            template_items: Vec::new(),
            max_distance: 32,
            tick_interval: 1,
            tick_counter: 0,
            power_stored: 0,
            power_capacity: 0,
            power_rate: 0,
            custom_amount: 64,
            transport_mode: TransferDirection::Both,
            work_mode: WorkMode::RoundRobin,
            extra: serde_json::Value::Object(serde_json::Map::new()),
        }
    }
}
