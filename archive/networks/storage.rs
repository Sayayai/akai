use super::types::{FxHashMap, FxHashSet};

use serde::{Deserialize, Serialize};

use super::types::{AccessMode, BlockCoord, ItemKey, ItemRequest, MatchOption, StoredItemStack};

// ============================================================================
// Constants & Shared Helpers
// ============================================================================

/// Exact Networks Quantum Storage tier capacities (Tier 0 ..= Tier 8).
pub const QUANTUM_TIER_LIMITS: [i64; 9] = [
    64,            // Tier 0
    4_096,         // Tier 1
    32_768,        // Tier 2
    262_144,       // Tier 3
    2_097_152,     // Tier 4
    16_777_216,    // Tier 5
    134_217_728,   // Tier 6
    1_073_741_824, // Tier 7
    i32::MAX as i64, // Tier 8 (2_147_483_647)
];

/// Maximum number of item types a Cell can be upgraded to by default (`CellLedger.getMaxUnitCount()`).
pub const CELL_DEFAULT_MAX_ITEM_TYPES: usize = 64;

/// Maximum serialized NBT byte length accepted by a Cell (`CellAcceptRules.MAX_ITEM_BYTES`).
pub const CELL_MAX_ITEM_NBT_BYTES: usize = 128 * 1024;

/// Maximum number of Cells held by a single `CellDriveState`.
pub const CELL_DRIVE_MAX_CELLS: usize = 10;

/// Default slot count for `NetworkCellState` (double chest = 54 slots).
pub const NETWORK_CELL_SLOTS: usize = 54;

/// Default slot count for `SimpleStorageChestState` (54 slots).
pub const SIMPLE_STORAGE_CHEST_SLOTS: usize = 54;

#[inline]
fn contains_ascii_ignore_case(haystack: &str, needle: &[u8]) -> bool {
    let h = haystack.as_bytes();
    if needle.is_empty() || h.len() < needle.len() {
        return false;
    }
    h.windows(needle.len())
        .any(|w| w.eq_ignore_ascii_case(needle))
}

#[inline]
fn starts_with_ascii_ignore_case(haystack: &str, prefix: &[u8]) -> bool {
    let h = haystack.as_bytes();
    h.len() >= prefix.len() && h[..prefix.len()].eq_ignore_ascii_case(prefix)
}

/// Returns true if `key` represents a Quantum Storage item (used for anti-nesting checks).
#[inline]
pub fn is_quantum_storage_item(key: &ItemKey) -> bool {
    key.custom_item_id
        .as_deref()
        .is_some_and(|id| contains_ascii_ignore_case(id, b"quantum_storage"))
}

/// Cell acceptance rules mirroring `CellAcceptRules.java`.
pub struct CellAcceptRules;

impl CellAcceptRules {
    /// Rejects items whose serialized component/NBT payload exceeds 128 KiB.
    #[inline]
    pub fn is_nbt_oversized(key: &ItemKey) -> bool {
        key.nbt_bytes.len() > CELL_MAX_ITEM_NBT_BYTES
    }

    /// Rejects already-initialized storage cells from being nested inside another cell.
    /// Excludes non-cell CellNet machine blocks (`CELL_DRIVE`, `CELL_CLEANER`, `CELL_CONVERTER`, etc.).
    #[inline]
    pub fn is_used_cell(key: &ItemKey) -> bool {
        if key.nbt_bytes.is_empty() {
            return false;
        }
        let Some(id) = key.custom_item_id.as_deref() else {
            return false;
        };
        if !starts_with_ascii_ignore_case(id, b"NTW_EXPANSION_CELL") {
            return false;
        }
        let rest = &id["NTW_EXPANSION_CELL".len()..];
        if rest.is_empty() {
            return true;
        }
        let Some(suffix) = rest.strip_prefix('_') else {
            return false;
        };
        suffix.eq_ignore_ascii_case("INFINITY")
            || (!suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_digit()))
    }

    /// Returns true if the item is permitted to enter a Cell.
    #[inline]
    pub fn can_accept(key: &ItemKey) -> bool {
        !Self::is_nbt_oversized(key) && !Self::is_used_cell(key)
    }
}

// ============================================================================
// 1. QuantumStorageState
// ============================================================================

/// State for `NetworkQuantumStorage` (Tiers 0..=8) and `AdvancedQuantumStorage`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuantumStorageState {
    pub item: Option<ItemKey>,
    pub amount: i64,
    pub limit: i64,
    pub void_excess: bool,
    pub locked: bool,
    pub supports_custom_max: bool,
}

impl QuantumStorageState {
    /// Creates a new empty Quantum Storage with the given limit.
    pub fn new(limit: i64, supports_custom_max: bool) -> Self {
        Self {
            item: None,
            amount: 0,
            limit: limit.max(1),
            void_excess: false,
            locked: false,
            supports_custom_max,
        }
    }

    /// Creates a standard Networks Quantum Storage for `tier` (`0..=8`).
    /// Tiers above 8 clamp to Tier 8 (`i32::MAX`).
    pub fn for_tier(tier: u8) -> Self {
        let idx = (tier as usize).min(QUANTUM_TIER_LIMITS.len() - 1);
        Self::new(QUANTUM_TIER_LIMITS[idx], false)
    }

    /// Creates an `AdvancedQuantumStorage` supporting custom limits up to `i32::MAX`.
    pub fn advanced(limit: i64) -> Self {
        Self::new(limit.clamp(1, i32::MAX as i64), true)
    }

    /// Returns remaining storable capacity (never negative).
    #[inline]
    pub fn available_space(&self) -> i64 {
        self.limit.saturating_sub(self.amount).max(0)
    }

    /// Returns true if this Quantum Storage has no bound item and zero stored items.
    pub fn is_empty(&self) -> bool {
        self.item.is_none() && self.amount <= 0
    }

    /// Returns true if this Quantum Storage currently holds an item matching `key`.
    pub fn matches_item(&self, key: &ItemKey, match_opt: MatchOption) -> bool {
        self.item
            .as_ref()
            .map(|existing| existing.matches(key, match_opt))
            .unwrap_or(false)
    }

    /// Deposits `count` of `key`.
    /// Returns the number of items accepted (including excess voided when `void_excess` is enabled
    /// and the item matches).
    pub fn deposit(
        &mut self,
        key: &ItemKey,
        count: i64,
        match_opt: MatchOption,
        ban_quantum_in_quantum: bool,
    ) -> i64 {
        if count <= 0 {
            return 0;
        }
        if ban_quantum_in_quantum && is_quantum_storage_item(key) {
            return 0;
        }

        if let Some(existing) = &self.item {
            if !existing.matches(key, match_opt) {
                return 0;
            }
            let added = count.min(self.available_space());
            self.amount = self.amount.saturating_add(added);
            if self.void_excess { count } else { added }
        } else {
            if self.locked {
                return 0;
            }
            let added = count.min(self.limit.max(0));
            if added > 0 || self.void_excess {
                self.item = Some(key.clone());
                self.amount = added;
            }
            if self.void_excess { count } else { added }
        }
    }

    /// Withdraws up to `req.amount` matching `req.key` under `req.match_option`.
    /// Clears `self.item` when `amount` reaches 0 unless `self.locked` is true.
    pub fn withdraw(&mut self, req: &ItemRequest) -> i64 {
        self.withdraw_key(&req.key, req.amount, req.match_option)
    }

    /// Zero-clone withdrawal by borrowed `&ItemKey`.
    pub fn withdraw_key(&mut self, key: &ItemKey, amount: i64, match_opt: MatchOption) -> i64 {
        if amount <= 0 || self.amount <= 0 {
            return 0;
        }
        let matches = self
            .item
            .as_ref()
            .is_some_and(|existing| existing.matches(key, match_opt));
        if !matches {
            return 0;
        }

        let taken = amount.min(self.amount);
        self.amount = self.amount.saturating_sub(taken);
        if self.amount <= 0 {
            self.amount = 0;
            if !self.locked {
                self.item = None;
            }
        }
        taken
    }

    /// Locks or unlocks the bound item type. Unlocking an empty storage clears the item slot.
    pub fn set_locked(&mut self, locked: bool) {
        self.locked = locked;
        if !self.locked && self.amount <= 0 {
            self.item = None;
        }
    }

    /// Toggles `void_excess` and returns the new state.
    pub fn toggle_void_excess(&mut self) -> bool {
        self.void_excess = !self.void_excess;
        self.void_excess
    }

    /// Sets a custom capacity limit if `supports_custom_max` is true.
    /// Accepts limits in `1..=i32::MAX`; values above `i32::MAX` are clamped to `i32::MAX`.
    /// Returns `true` if updated, `false` if unsupported or `new_limit < 1`.
    pub fn set_custom_limit(&mut self, new_limit: i64) -> bool {
        if !self.supports_custom_max || new_limit < 1 {
            return false;
        }
        self.limit = new_limit.min(i32::MAX as i64).max(self.amount);
        true
    }
}

// ============================================================================
// 2. DrawerState (NetworksDrawer / Cargo Storage Units 1..=13)
// ============================================================================

/// Exact `StorageUnitType` tiers from `com.balugaq.netex.api.enums.StorageUnitType`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StorageUnitType {
    Tiny,
    Mini,
    Small,
    Medium,
    Large,
    Enhanced,
    Advanced,
    Extra,
    Ultra,
    EndGameBasic,
    EndGameIntermediate,
    EndGameAdvanced,
    EndGameMax,
}

impl StorageUnitType {
    pub const ALL: [StorageUnitType; 13] = [
        StorageUnitType::Tiny,
        StorageUnitType::Mini,
        StorageUnitType::Small,
        StorageUnitType::Medium,
        StorageUnitType::Large,
        StorageUnitType::Enhanced,
        StorageUnitType::Advanced,
        StorageUnitType::Extra,
        StorageUnitType::Ultra,
        StorageUnitType::EndGameBasic,
        StorageUnitType::EndGameIntermediate,
        StorageUnitType::EndGameAdvanced,
        StorageUnitType::EndGameMax,
    ];

    /// 1-based tier number (`1..=13`).
    pub fn tier(self) -> u8 {
        match self {
            StorageUnitType::Tiny => 1,
            StorageUnitType::Mini => 2,
            StorageUnitType::Small => 3,
            StorageUnitType::Medium => 4,
            StorageUnitType::Large => 5,
            StorageUnitType::Enhanced => 6,
            StorageUnitType::Advanced => 7,
            StorageUnitType::Extra => 8,
            StorageUnitType::Ultra => 9,
            StorageUnitType::EndGameBasic => 10,
            StorageUnitType::EndGameIntermediate => 11,
            StorageUnitType::EndGameAdvanced => 12,
            StorageUnitType::EndGameMax => 13,
        }
    }

    pub fn from_tier(tier: u8) -> Option<Self> {
        if (1..=13).contains(&tier) {
            Some(Self::ALL[(tier - 1) as usize])
        } else {
            None
        }
    }

    /// Maximum distinct item types stored (`32` for tiers 1..=11, `35` for tiers 12..=13).
    pub fn max_types(self) -> usize {
        match self {
            StorageUnitType::EndGameAdvanced | StorageUnitType::EndGameMax => 35,
            _ => 32,
        }
    }

    /// Maximum quantity stored per item type.
    pub fn max_each(self) -> i64 {
        match self {
            StorageUnitType::Tiny => 256,
            StorageUnitType::Mini => 1_024,
            StorageUnitType::Small => 4_096,
            StorageUnitType::Medium => 32_768,
            StorageUnitType::Large => 262_144,
            StorageUnitType::Enhanced => 2_097_152,
            StorageUnitType::Advanced => 4_194_304,
            StorageUnitType::Extra => 8_388_608,
            StorageUnitType::Ultra => 16_777_216,
            StorageUnitType::EndGameBasic => 33_554_432,
            StorageUnitType::EndGameIntermediate => 134_217_728,
            StorageUnitType::EndGameAdvanced => 1_073_741_824,
            StorageUnitType::EndGameMax => i32::MAX as i64,
        }
    }

    pub fn next(self) -> Option<Self> {
        Self::from_tier(self.tier() + 1)
    }

    pub fn previous(self) -> Option<Self> {
        if self.tier() > 1 {
            Self::from_tier(self.tier() - 1)
        } else {
            None
        }
    }
}

/// State for `NetworksDrawer` / Cargo Storage Units (Tiers 1..=13).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DrawerState {
    pub unit_type: StorageUnitType,
    pub slots: Vec<StoredItemStack>,
    pub void_excess: bool,
    pub locked: bool,
}

impl DrawerState {
    pub fn new(unit_type: StorageUnitType) -> Self {
        Self {
            unit_type,
            slots: Vec::new(),
            void_excess: false,
            locked: false,
        }
    }

    pub fn from_tier(tier: u8) -> Option<Self> {
        StorageUnitType::from_tier(tier).map(Self::new)
    }

    pub fn max_types(&self) -> usize {
        self.unit_type.max_types()
    }

    pub fn max_each(&self) -> i64 {
        self.unit_type.max_each()
    }

    /// Returns true if the drawer already has a slot (including a locked 0-amount slot) for `key`.
    pub fn has_slot_for(&self, key: &ItemKey, match_opt: MatchOption) -> bool {
        self.slots.iter().any(|s| s.key.matches(key, match_opt))
    }

    /// Deposits `count` of `key`.
    /// Returns the number of items accepted (including excess voided when `void_excess` is true).
    pub fn deposit(&mut self, key: &ItemKey, count: i64, match_opt: MatchOption) -> i64 {
        if count <= 0 {
            return 0;
        }
        let max_each = self.max_each();

        if let Some(slot) = self.slots.iter_mut().find(|s| s.key.matches(key, match_opt)) {
            let space = max_each.saturating_sub(slot.amount).max(0);
            let added = count.min(space);
            slot.amount = slot.amount.saturating_add(added);
            return if self.void_excess { count } else { added };
        }

        if self.locked || self.slots.len() >= self.max_types() {
            return 0;
        }

        let added = count.min(max_each);
        if added > 0 {
            self.slots.push(StoredItemStack::new(key.clone(), added));
        }
        if self.void_excess { count } else { added }
    }

    /// Withdraws up to `req.amount` matching `req.key` under `req.match_option`.
    /// Empty slots are removed unless `self.locked` is true.
    pub fn withdraw(&mut self, req: &ItemRequest) -> i64 {
        self.withdraw_key(&req.key, req.amount, req.match_option)
    }

    /// Zero-clone withdrawal by borrowed `&ItemKey`.
    pub fn withdraw_key(&mut self, key: &ItemKey, amount: i64, match_opt: MatchOption) -> i64 {
        if amount <= 0 {
            return 0;
        }
        let mut remaining = amount;
        for slot in &mut self.slots {
            if remaining <= 0 {
                break;
            }
            if slot.amount > 0 && slot.key.matches(key, match_opt) {
                let take = remaining.min(slot.amount);
                slot.amount = slot.amount.saturating_sub(take);
                remaining = remaining.saturating_sub(take);
            }
        }
        if !self.locked {
            self.slots.retain(|s| s.amount > 0);
        }
        amount - remaining
    }

    /// Locks or unlocks the drawer. Unlocking prunes any empty reserved slots.
    pub fn set_locked(&mut self, locked: bool) {
        self.locked = locked;
        if !self.locked {
            self.slots.retain(|s| s.amount > 0);
        }
    }

    /// Upgrades the drawer to a strictly higher `StorageUnitType`.
    /// Returns `true` on upgrade, `false` if `target` is equal or lower.
    pub fn upgrade_tier(&mut self, target: StorageUnitType) -> bool {
        if target.tier() > self.unit_type.tier() {
            self.unit_type = target;
            true
        } else {
            false
        }
    }

    /// Upgrades the drawer by one tier if not already at `EndGameMax`.
    pub fn upgrade_next(&mut self) -> bool {
        if let Some(next) = self.unit_type.next() {
            self.unit_type = next;
            true
        } else {
            false
        }
    }

    /// Counts total stored items matching `key` under `match_opt`.
    pub fn count_of(&self, key: &ItemKey, match_opt: MatchOption) -> i64 {
        self.slots
            .iter()
            .filter(|s| s.amount > 0 && s.key.matches(key, match_opt))
            .fold(0i64, |acc, s| acc.saturating_add(s.amount))
    }

    /// Returns all non-empty stored item stacks.
    pub fn all_items(&self) -> Vec<StoredItemStack> {
        self.slots
            .iter()
            .filter(|s| s.amount > 0)
            .cloned()
            .collect()
    }

    /// Returns total quantity across all slots.
    pub fn total_amount(&self) -> i64 {
        self.slots
            .iter()
            .fold(0i64, |acc, s| acc.saturating_add(s.amount.max(0)))
    }
}

// ============================================================================
// 3. CellTier, CellState, CellDriveState, EnderDriveState, EnderChannelState
// ============================================================================

/// Exact CellNet tiers from `com.ytdd9527.networksexpansion.api.cell.CellTier`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CellTier {
    T1,
    T2,
    T3,
    T4,
    T5,
    T6,
    T7,
    T8,
    T9,
    T10,
    T11,
    T12,
    T13,
    T14,
    T15,
    Unlimited,
}

impl CellTier {
    pub const ALL: [CellTier; 16] = [
        CellTier::T1,
        CellTier::T2,
        CellTier::T3,
        CellTier::T4,
        CellTier::T5,
        CellTier::T6,
        CellTier::T7,
        CellTier::T8,
        CellTier::T9,
        CellTier::T10,
        CellTier::T11,
        CellTier::T12,
        CellTier::T13,
        CellTier::T14,
        CellTier::T15,
        CellTier::Unlimited,
    ];

    /// Per-item-type capacity limit matching `CellTier.java`.
    pub fn per_type_limit(self) -> i64 {
        match self {
            CellTier::T1 => 64,
            CellTier::T2 => 256,
            CellTier::T3 => 1_024,
            CellTier::T4 => 4_096,
            CellTier::T5 => 32_768,
            CellTier::T6 => 262_144,
            CellTier::T7 => 2_097_152,
            CellTier::T8 => 16_777_216,
            CellTier::T9 => 134_217_728,
            CellTier::T10 => 1_073_741_824,
            CellTier::T11 => 2_147_483_647,
            CellTier::T12 => 34_359_738_352,
            CellTier::T13 => 549_755_813_888,
            CellTier::T14 => 8_796_093_022_208,
            CellTier::T15 => 140_737_488_355_328,
            CellTier::Unlimited => i64::MAX,
        }
    }

    /// Short display label matching `CellTier.java`.
    pub fn label(self) -> &'static str {
        match self {
            CellTier::T1 => "64",
            CellTier::T2 => "256",
            CellTier::T3 => "1K",
            CellTier::T4 => "4K",
            CellTier::T5 => "32K",
            CellTier::T6 => "262K",
            CellTier::T7 => "2M",
            CellTier::T8 => "16M",
            CellTier::T9 => "134M",
            CellTier::T10 => "1B",
            CellTier::T11 => "2.1B",
            CellTier::T12 => "34.4B",
            CellTier::T13 => "549.8B",
            CellTier::T14 => "8.8T",
            CellTier::T15 => "140.7T",
            CellTier::Unlimited => "∞",
        }
    }

    /// NetworksExpansion item ID for this Cell tier.
    pub fn item_id(self) -> &'static str {
        match self {
            CellTier::T1 => "NTW_EXPANSION_CELL_1",
            CellTier::T2 => "NTW_EXPANSION_CELL_2",
            CellTier::T3 => "NTW_EXPANSION_CELL_3",
            CellTier::T4 => "NTW_EXPANSION_CELL_4",
            CellTier::T5 => "NTW_EXPANSION_CELL_5",
            CellTier::T6 => "NTW_EXPANSION_CELL_6",
            CellTier::T7 => "NTW_EXPANSION_CELL_7",
            CellTier::T8 => "NTW_EXPANSION_CELL_8",
            CellTier::T9 => "NTW_EXPANSION_CELL_9",
            CellTier::T10 => "NTW_EXPANSION_CELL_10",
            CellTier::T11 => "NTW_EXPANSION_CELL_11",
            CellTier::T12 => "NTW_EXPANSION_CELL_12",
            CellTier::T13 => "NTW_EXPANSION_CELL_13",
            CellTier::T14 => "NTW_EXPANSION_CELL_14",
            CellTier::T15 => "NTW_EXPANSION_CELL_15",
            CellTier::Unlimited => "NTW_EXPANSION_CELL_INFINITY",
        }
    }

    /// Maximum allowed item types for this tier under a configured `max_item_types` cap.
    pub fn max_item_types_with_cap(self, cap: usize) -> usize {
        match self {
            CellTier::Unlimited => usize::MAX,
            _ => cap.clamp(1, CELL_DEFAULT_MAX_ITEM_TYPES.max(cap)),
        }
    }
}

/// Persistent state of a CellNet Storage Cell (`CellLedger` + `StorageCell`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CellState {
    pub cell_uuid: String,
    pub tier: CellTier,
    pub max_types: usize,
    pub max_total_amount: i64,
    pub void_excess: bool,
    pub items: Vec<StoredItemStack>,
}

impl CellState {
    /// Creates a new Cell with base `max_types = 1` (expandable via `upgrade_max_types`).
    pub fn new(cell_uuid: impl Into<String>, tier: CellTier) -> Self {
        Self {
            cell_uuid: cell_uuid.into(),
            tier,
            max_types: 1,
            max_total_amount: tier.per_type_limit(),
            void_excess: false,
            items: Vec::new(),
        }
    }

    /// Expands `max_types` by `by` up to `cap` (simulating Quantum Storage upgrades on a Cell).
    /// Also scales `max_total_amount` proportionally to `tier.per_type_limit() * max_types`
    /// (saturating at `i64::MAX`). Returns the actual number of types added.
    pub fn upgrade_max_types(&mut self, by: usize, cap: usize) -> usize {
        if by == 0 || self.max_types >= cap {
            return 0;
        }
        let target = self.max_types.saturating_add(by).min(cap);
        let delta = target - self.max_types;
        self.max_types = target;
        self.max_total_amount = if self.tier == CellTier::Unlimited {
            i64::MAX
        } else {
            self.tier
                .per_type_limit()
                .saturating_mul(i64::try_from(self.max_types).unwrap_or(i64::MAX))
        };
        delta
    }

    /// Returns total quantity of all items currently stored in this Cell.
    pub fn total_stored(&self) -> i64 {
        self.items
            .iter()
            .fold(0i64, |acc, s| acc.saturating_add(s.amount.max(0)))
    }

    /// Deposits `count` of `key` into this Cell, enforcing `CellAcceptRules`, per-type limit,
    /// `max_types`, and `max_total_amount`.
    pub fn deposit(&mut self, key: &ItemKey, count: i64, match_opt: MatchOption) -> i64 {
        if count <= 0 || !CellAcceptRules::can_accept(key) {
            return 0;
        }

        let per_type_limit = self.tier.per_type_limit();
        let remaining_total = self
            .max_total_amount
            .saturating_sub(self.total_stored())
            .max(0);

        if let Some(slot) = self.items.iter_mut().find(|s| s.key.matches(key, match_opt)) {
            let per_type_room = per_type_limit.saturating_sub(slot.amount).max(0);
            let room = per_type_room.min(remaining_total);
            let added = count.min(room);
            slot.amount = slot.amount.saturating_add(added);
            return if self.void_excess { count } else { added };
        }

        if self.items.len() >= self.max_types {
            return 0;
        }

        let room = per_type_limit.min(remaining_total);
        let added = count.min(room);
        if added > 0 {
            self.items.push(StoredItemStack::new(key.clone(), added));
            if self.void_excess { count } else { added }
        } else {
            0
        }
    }

    /// Withdraws up to `req.amount` matching `req.key` under `req.match_option`.
    pub fn withdraw(&mut self, req: &ItemRequest) -> i64 {
        self.withdraw_key(&req.key, req.amount, req.match_option)
    }

    /// Zero-clone withdrawal by borrowed `&ItemKey`.
    pub fn withdraw_key(&mut self, key: &ItemKey, amount: i64, match_opt: MatchOption) -> i64 {
        if amount <= 0 {
            return 0;
        }
        let mut remaining = amount;
        for slot in &mut self.items {
            if remaining <= 0 {
                break;
            }
            if slot.amount > 0 && slot.key.matches(key, match_opt) {
                let take = remaining.min(slot.amount);
                slot.amount = slot.amount.saturating_sub(take);
                remaining = remaining.saturating_sub(take);
            }
        }
        self.items.retain(|s| s.amount > 0);
        amount - remaining
    }

    /// Clears all items from this Cell (used by `CellCleaner`), returning the removed stacks.
    pub fn clear(&mut self) -> Vec<StoredItemStack> {
        std::mem::take(&mut self.items)
    }

    /// Counts items matching `key` under `match_opt`.
    pub fn count_of(&self, key: &ItemKey, match_opt: MatchOption) -> i64 {
        self.items
            .iter()
            .filter(|s| s.amount > 0 && s.key.matches(key, match_opt))
            .fold(0i64, |acc, s| acc.saturating_add(s.amount))
    }

    /// Returns all non-empty stored item stacks.
    pub fn all_items(&self) -> Vec<StoredItemStack> {
        self.items
            .iter()
            .filter(|s| s.amount > 0)
            .cloned()
            .collect()
    }
}

/// State for `CellDrive`: holds up to 10 `cell_uuid`s with ownership & player whitelist.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct CellDriveState {
    pub cell_uuids: Vec<String>,
    pub owner_uuid: Option<String>,
    pub whitelist: Vec<String>,
}

impl CellDriveState {
    pub fn new(owner_uuid: Option<String>) -> Self {
        Self {
            cell_uuids: Vec::new(),
            owner_uuid,
            whitelist: Vec::new(),
        }
    }

    /// Inserts a cell UUID if capacity (< 10) allows and it is not already mounted.
    pub fn insert_cell(&mut self, cell_uuid: impl Into<String>) -> bool {
        let id = cell_uuid.into();
        if self.cell_uuids.len() >= CELL_DRIVE_MAX_CELLS
            || self.cell_uuids.iter().any(|u| u == &id)
        {
            return false;
        }
        self.cell_uuids.push(id);
        true
    }

    /// Removes a mounted cell UUID. Returns `true` if present.
    pub fn remove_cell(&mut self, cell_uuid: &str) -> bool {
        let before = self.cell_uuids.len();
        self.cell_uuids.retain(|u| u != cell_uuid);
        self.cell_uuids.len() != before
    }

    /// Returns true if `player_uuid` is the owner, on the whitelist, or if no owner is set.
    pub fn can_access(&self, player_uuid: &str) -> bool {
        match &self.owner_uuid {
            None => true,
            Some(owner) => owner == player_uuid || self.whitelist.iter().any(|w| w == player_uuid),
        }
    }

    pub fn add_whitelist(&mut self, player_uuid: impl Into<String>) -> bool {
        let id = player_uuid.into();
        if self.whitelist.iter().any(|w| w == &id) {
            return false;
        }
        self.whitelist.push(id);
        true
    }

    pub fn remove_whitelist(&mut self, player_uuid: &str) -> bool {
        let before = self.whitelist.len();
        self.whitelist.retain(|w| w != player_uuid);
        self.whitelist.len() != before
    }
}

/// State for `EnderDrive`: links to a shared `channel_id` so multiple EnderDrives on the same
/// channel share the same virtual drive cells (`EnderChannelState`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct EnderDriveState {
    pub channel_id: Option<String>,
    pub owner_uuid: Option<String>,
    pub whitelist: Vec<String>,
}

impl EnderDriveState {
    pub fn new(channel_id: Option<String>, owner_uuid: Option<String>) -> Self {
        Self {
            channel_id,
            owner_uuid,
            whitelist: Vec::new(),
        }
    }

    pub fn bind_channel(&mut self, channel_id: impl Into<String>) {
        self.channel_id = Some(channel_id.into());
    }

    pub fn unbind_channel(&mut self) {
        self.channel_id = None;
    }

    pub fn can_access(&self, player_uuid: &str) -> bool {
        match &self.owner_uuid {
            None => true,
            Some(owner) => owner == player_uuid || self.whitelist.iter().any(|w| w == player_uuid),
        }
    }

    pub fn add_whitelist(&mut self, player_uuid: impl Into<String>) -> bool {
        let id = player_uuid.into();
        if self.whitelist.iter().any(|w| w == &id) {
            return false;
        }
        self.whitelist.push(id);
        true
    }

    pub fn remove_whitelist(&mut self, player_uuid: &str) -> bool {
        let before = self.whitelist.len();
        self.whitelist.retain(|w| w != player_uuid);
        self.whitelist.len() != before
    }
}

/// Shared virtual cell list for an EnderDrive channel.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnderChannelState {
    pub channel_id: String,
    pub cell_uuids: Vec<String>,
}

impl EnderChannelState {
    pub fn new(channel_id: impl Into<String>) -> Self {
        Self {
            channel_id: channel_id.into(),
            cell_uuids: Vec::new(),
        }
    }

    /// Attaches a cell UUID to this shared channel (no duplicates).
    pub fn insert_cell(&mut self, cell_uuid: impl Into<String>) -> bool {
        let id = cell_uuid.into();
        if self.cell_uuids.iter().any(|u| u == &id) {
            return false;
        }
        self.cell_uuids.push(id);
        true
    }

    pub fn remove_cell(&mut self, cell_uuid: &str) -> bool {
        let before = self.cell_uuids.len();
        self.cell_uuids.retain(|u| u != cell_uuid);
        self.cell_uuids.len() != before
    }
}

// ============================================================================
// CellConverter & CellQuantumConverter Helpers (Lossless Transfers)
// ============================================================================

/// Transfers items losslessly from a `QuantumStorageState` into a `CellState`.
/// Temporarily disables destination `void_excess` so items are never destroyed during conversion.
pub fn transfer_quantum_to_cell(
    quantum: &mut QuantumStorageState,
    cell: &mut CellState,
    max_amount: Option<i64>,
) -> i64 {
    let Some(key) = quantum.item.clone() else {
        return 0;
    };
    let available = quantum.amount;
    let to_try = max_amount.map_or(available, |m| m.min(available)).max(0);
    if to_try <= 0 {
        return 0;
    }

    let prev_void = cell.void_excess;
    cell.void_excess = false;
    let accepted = cell.deposit(&key, to_try, MatchOption::Exact);
    cell.void_excess = prev_void;

    if accepted > 0 {
        let withdrawn = quantum.withdraw(&ItemRequest::new(key, accepted));
        debug_assert_eq!(withdrawn, accepted);
    }
    accepted
}

/// Transfers items losslessly from a `CellState` into a `QuantumStorageState`.
pub fn transfer_cell_to_quantum(
    cell: &mut CellState,
    quantum: &mut QuantumStorageState,
    key: &ItemKey,
    max_amount: Option<i64>,
    ban_quantum_in_quantum: bool,
) -> i64 {
    let available = cell.count_of(key, MatchOption::Exact);
    let to_try = max_amount.map_or(available, |m| m.min(available)).max(0);
    if to_try <= 0 {
        return 0;
    }

    let prev_void = quantum.void_excess;
    quantum.void_excess = false;
    let accepted = quantum.deposit(key, to_try, MatchOption::Exact, ban_quantum_in_quantum);
    quantum.void_excess = prev_void;

    if accepted > 0 {
        let withdrawn = cell.withdraw(&ItemRequest::new(key.clone(), accepted));
        debug_assert_eq!(withdrawn, accepted);
    }
    accepted
}

/// Transfers items losslessly from a `DrawerState` into a `CellState`.
/// If `key` is `Some(k)`, transfers only that item; otherwise transfers all fitting items.
pub fn transfer_drawer_to_cell(
    drawer: &mut DrawerState,
    cell: &mut CellState,
    key: Option<&ItemKey>,
    max_amount: Option<i64>,
) -> i64 {
    let candidates: Vec<StoredItemStack> = match key {
        Some(k) => {
            let amt = drawer.count_of(k, MatchOption::Exact);
            if amt > 0 {
                vec![StoredItemStack::new(k.clone(), amt)]
            } else {
                Vec::new()
            }
        }
        None => drawer.all_items(),
    };

    let mut remaining_budget = max_amount;
    let mut total_moved = 0i64;
    let prev_void = cell.void_excess;
    cell.void_excess = false;

    for stack in candidates {
        let to_try = match remaining_budget {
            Some(rem) if rem <= 0 => break,
            Some(rem) => rem.min(stack.amount),
            None => stack.amount,
        };
        let accepted = cell.deposit(&stack.key, to_try, MatchOption::Exact);
        if accepted > 0 {
            let withdrawn = drawer.withdraw(&ItemRequest::new(stack.key, accepted));
            debug_assert_eq!(withdrawn, accepted);
            total_moved += accepted;
            if let Some(rem) = &mut remaining_budget {
                *rem -= accepted;
            }
        }
    }

    cell.void_excess = prev_void;
    total_moved
}

/// Transfers items losslessly from a `CellState` into a `DrawerState`.
/// If `key` is `Some(k)`, transfers only that item; otherwise transfers all fitting items.
pub fn transfer_cell_to_drawer(
    cell: &mut CellState,
    drawer: &mut DrawerState,
    key: Option<&ItemKey>,
    max_amount: Option<i64>,
) -> i64 {
    let candidates: Vec<StoredItemStack> = match key {
        Some(k) => {
            let amt = cell.count_of(k, MatchOption::Exact);
            if amt > 0 {
                vec![StoredItemStack::new(k.clone(), amt)]
            } else {
                Vec::new()
            }
        }
        None => cell.all_items(),
    };

    let mut remaining_budget = max_amount;
    let mut total_moved = 0i64;
    let prev_void = drawer.void_excess;
    drawer.void_excess = false;

    for stack in candidates {
        let to_try = match remaining_budget {
            Some(rem) if rem <= 0 => break,
            Some(rem) => rem.min(stack.amount),
            None => stack.amount,
        };
        let accepted = drawer.deposit(&stack.key, to_try, MatchOption::Exact);
        if accepted > 0 {
            let withdrawn = cell.withdraw(&ItemRequest::new(stack.key, accepted));
            debug_assert_eq!(withdrawn, accepted);
            total_moved += accepted;
            if let Some(rem) = &mut remaining_budget {
                *rem -= accepted;
            }
        }
    }

    drawer.void_excess = prev_void;
    total_moved
}

/// Transfers items losslessly from a `QuantumStorageState` into a `DrawerState`.
pub fn transfer_quantum_to_drawer(
    quantum: &mut QuantumStorageState,
    drawer: &mut DrawerState,
    max_amount: Option<i64>,
) -> i64 {
    let Some(key) = quantum.item.clone() else {
        return 0;
    };
    let to_try = max_amount
        .map_or(quantum.amount, |m| m.min(quantum.amount))
        .max(0);
    if to_try <= 0 {
        return 0;
    }

    let prev_void = drawer.void_excess;
    drawer.void_excess = false;
    let accepted = drawer.deposit(&key, to_try, MatchOption::Exact);
    drawer.void_excess = prev_void;

    if accepted > 0 {
        let withdrawn = quantum.withdraw(&ItemRequest::new(key, accepted));
        debug_assert_eq!(withdrawn, accepted);
    }
    accepted
}

/// Transfers items losslessly from a `DrawerState` into a `QuantumStorageState`.
pub fn transfer_drawer_to_quantum(
    drawer: &mut DrawerState,
    quantum: &mut QuantumStorageState,
    key: &ItemKey,
    max_amount: Option<i64>,
    ban_quantum_in_quantum: bool,
) -> i64 {
    let available = drawer.count_of(key, MatchOption::Exact);
    let to_try = max_amount.map_or(available, |m| m.min(available)).max(0);
    if to_try <= 0 {
        return 0;
    }

    let prev_void = quantum.void_excess;
    quantum.void_excess = false;
    let accepted = quantum.deposit(key, to_try, MatchOption::Exact, ban_quantum_in_quantum);
    quantum.void_excess = prev_void;

    if accepted > 0 {
        let withdrawn = drawer.withdraw(&ItemRequest::new(key.clone(), accepted));
        debug_assert_eq!(withdrawn, accepted);
    }
    accepted
}

/// Mirrors `CellQuantumConverter.convert`: extracts every item type in `cell` into one or more
/// `QuantumStorageState`s (each capped at `quantum_limit`), decrementing `cell` losslessly.
pub fn convert_cell_to_quantums(
    cell: &mut CellState,
    quantum_limit: i64,
    ban_quantum_in_quantum: bool,
) -> Vec<QuantumStorageState> {
    if quantum_limit < 1 {
        return Vec::new();
    }
    let snapshot = cell.all_items();
    let mut output = Vec::new();
    for entry in snapshot {
        let mut remaining = entry.amount;
        while remaining > 0 {
            let mut qs = QuantumStorageState::new(quantum_limit, false);
            let moved = transfer_cell_to_quantum(
                cell,
                &mut qs,
                &entry.key,
                Some(remaining.min(quantum_limit)),
                ban_quantum_in_quantum,
            );
            if moved <= 0 {
                break;
            }
            remaining -= moved;
            output.push(qs);
        }
    }
    output
}

// ============================================================================
// 4. Slotted Vanilla-like Storages (NetworkCell, SimpleStorageChest, Vanilla)
// ============================================================================

fn slotted_deposit(
    slots: &mut [Option<StoredItemStack>],
    key: &ItemKey,
    count: i64,
    match_opt: MatchOption,
) -> i64 {
    if count <= 0 {
        return 0;
    }
    let max_stack = i64::from(key.max_stack_size().max(1));
    let mut remaining = count;

    // Pass 1: merge into existing matching stacks with available room.
    for slot in slots.iter_mut() {
        if remaining <= 0 {
            break;
        }
        if let Some(existing) = slot {
            if existing.key.matches(key, match_opt) {
                let slot_max = i64::from(existing.key.max_stack_size().max(1));
                let room = (slot_max - existing.amount).max(0);
                if room > 0 {
                    let add = remaining.min(room);
                    existing.amount += add;
                    remaining -= add;
                }
            }
        }
    }

    // Pass 2: occupy empty slots up to `max_stack`.
    for slot in slots.iter_mut() {
        if remaining <= 0 {
            break;
        }
        if slot.is_none() {
            let add = remaining.min(max_stack);
            *slot = Some(StoredItemStack::new(key.clone(), add));
            remaining -= add;
        }
    }

    count - remaining
}

fn slotted_withdraw(slots: &mut [Option<StoredItemStack>], req: &ItemRequest) -> i64 {
    slotted_withdraw_key(slots, &req.key, req.amount, req.match_option)
}

fn slotted_withdraw_key(
    slots: &mut [Option<StoredItemStack>],
    key: &ItemKey,
    amount: i64,
    match_opt: MatchOption,
) -> i64 {
    if amount <= 0 {
        return 0;
    }
    let mut remaining = amount;
    for slot in slots.iter_mut() {
        if remaining <= 0 {
            break;
        }
        if let Some(existing) = slot {
            if existing.amount > 0 && existing.key.matches(key, match_opt) {
                let take = remaining.min(existing.amount);
                existing.amount = existing.amount.saturating_sub(take);
                remaining = remaining.saturating_sub(take);
                if existing.amount <= 0 {
                    *slot = None;
                }
            }
        }
    }
    amount - remaining
}

fn slotted_count(slots: &[Option<StoredItemStack>], key: &ItemKey, match_opt: MatchOption) -> i64 {
    slots
        .iter()
        .flatten()
        .filter(|s| s.amount > 0 && s.key.matches(key, match_opt))
        .fold(0i64, |acc, s| acc.saturating_add(s.amount))
}

fn slotted_all_items(slots: &[Option<StoredItemStack>]) -> Vec<StoredItemStack> {
    let mut map: FxHashMap<&ItemKey, i64> = FxHashMap::default();
    for s in slots.iter().flatten() {
        if s.amount > 0 {
            let entry = map.entry(&s.key).or_insert(0);
            *entry = entry.saturating_add(s.amount);
        }
    }
    map.into_iter()
        .map(|(key, amount)| StoredItemStack::new(key.clone(), amount))
        .collect()
}

/// 54-slot `NetworkCell` internal storage with stack merging up to `key.max_stack_size()`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetworkCellState {
    pub slots: Vec<Option<StoredItemStack>>,
}

impl Default for NetworkCellState {
    fn default() -> Self {
        Self::new()
    }
}

impl NetworkCellState {
    pub fn new() -> Self {
        Self {
            slots: vec![None; NETWORK_CELL_SLOTS],
        }
    }

    pub fn deposit(&mut self, key: &ItemKey, count: i64, match_opt: MatchOption) -> i64 {
        slotted_deposit(&mut self.slots, key, count, match_opt)
    }

    pub fn withdraw(&mut self, req: &ItemRequest) -> i64 {
        slotted_withdraw(&mut self.slots, req)
    }

    pub fn withdraw_key(&mut self, key: &ItemKey, amount: i64, match_opt: MatchOption) -> i64 {
        slotted_withdraw_key(&mut self.slots, key, amount, match_opt)
    }

    pub fn count_of(&self, key: &ItemKey, match_opt: MatchOption) -> i64 {
        slotted_count(&self.slots, key, match_opt)
    }

    pub fn all_items(&self) -> Vec<StoredItemStack> {
        slotted_all_items(&self.slots)
    }
}

/// 54-slot `SimpleStorageChest` internal storage with stack merging up to `key.max_stack_size()`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SimpleStorageChestState {
    pub slots: Vec<Option<StoredItemStack>>,
}

impl Default for SimpleStorageChestState {
    fn default() -> Self {
        Self::new()
    }
}

impl SimpleStorageChestState {
    pub fn new() -> Self {
        Self {
            slots: vec![None; SIMPLE_STORAGE_CHEST_SLOTS],
        }
    }

    pub fn with_slots(slot_count: usize) -> Self {
        Self {
            slots: vec![None; slot_count],
        }
    }

    pub fn deposit(&mut self, key: &ItemKey, count: i64, match_opt: MatchOption) -> i64 {
        slotted_deposit(&mut self.slots, key, count, match_opt)
    }

    pub fn withdraw(&mut self, req: &ItemRequest) -> i64 {
        slotted_withdraw(&mut self.slots, req)
    }

    pub fn withdraw_key(&mut self, key: &ItemKey, amount: i64, match_opt: MatchOption) -> i64 {
        slotted_withdraw_key(&mut self.slots, key, amount, match_opt)
    }

    pub fn count_of(&self, key: &ItemKey, match_opt: MatchOption) -> i64 {
        slotted_count(&self.slots, key, match_opt)
    }

    pub fn all_items(&self) -> Vec<StoredItemStack> {
        slotted_all_items(&self.slots)
    }
}

/// Snapshot of a vanilla container (chest, barrel, hopper, shulker) exposed to a network.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VanillaContainerSnapshot {
    pub slots: Vec<Option<StoredItemStack>>,
}

impl VanillaContainerSnapshot {
    pub fn new(slot_count: usize) -> Self {
        Self {
            slots: vec![None; slot_count],
        }
    }

    pub fn deposit(&mut self, key: &ItemKey, count: i64, match_opt: MatchOption) -> i64 {
        slotted_deposit(&mut self.slots, key, count, match_opt)
    }

    pub fn withdraw(&mut self, req: &ItemRequest) -> i64 {
        slotted_withdraw(&mut self.slots, req)
    }

    pub fn withdraw_key(&mut self, key: &ItemKey, amount: i64, match_opt: MatchOption) -> i64 {
        slotted_withdraw_key(&mut self.slots, key, amount, match_opt)
    }

    pub fn count_of(&self, key: &ItemKey, match_opt: MatchOption) -> i64 {
        slotted_count(&self.slots, key, match_opt)
    }

    pub fn all_items(&self) -> Vec<StoredItemStack> {
        slotted_all_items(&self.slots)
    }
}

// ============================================================================
// 5. StorageRegistry
// ============================================================================

/// Unified in-memory storage registry for all NetworksExpansion storage blocks & virtual cells.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct StorageRegistry {
    pub quantum_storages: FxHashMap<BlockCoord, QuantumStorageState>,
    pub drawers: FxHashMap<BlockCoord, DrawerState>,
    pub cells: FxHashMap<String, CellState>,
    pub cell_drives: FxHashMap<BlockCoord, CellDriveState>,
    pub ender_drives: FxHashMap<BlockCoord, EnderDriveState>,
    pub ender_channels: FxHashMap<String, EnderChannelState>,
    pub network_cells: FxHashMap<BlockCoord, NetworkCellState>,
    pub simple_chests: FxHashMap<BlockCoord, SimpleStorageChestState>,
    pub vanilla_containers: FxHashMap<BlockCoord, VanillaContainerSnapshot>,
    /// O(1) verified deposit hint: `(net_sig, item_fingerprint) -> (slice_idx, coord)` for QuantumStorage.
    #[serde(skip)]
    quantum_hint: FxHashMap<(u64, u64), (usize, BlockCoord)>,
    /// O(1) verified deposit hint: `(net_sig, item_fingerprint) -> (slice_idx, coord)` for Drawer.
    #[serde(skip)]
    drawer_hint: FxHashMap<(u64, u64), (usize, BlockCoord)>,
    /// O(1) verified withdraw hint: `(net_sig, item_fingerprint) -> (slice_idx, coord)` across all backends.
    #[serde(skip)]
    withdraw_hint: FxHashMap<(u64, u64), (usize, BlockCoord)>,
    /// Monotonically increasing mutation epoch for downstream cache invalidation.
    #[serde(skip)]
    pub storage_epoch: u64,
    /// Incremental persistence dirty sets (coords/UUIDs modified since last flush).
    #[serde(skip)]
    pub dirty_quantums: FxHashSet<BlockCoord>,
    #[serde(skip)]
    pub dirty_drawers: FxHashSet<BlockCoord>,
    #[serde(skip)]
    pub dirty_cells: FxHashSet<String>,
    /// Materialized `network_all_items` snapshot cache: `(net_sig, storage_epoch, items)`.
    #[serde(skip)]
    all_items_cache: Option<(u64, u64, Vec<StoredItemStack>)>,
}

#[inline]
fn network_storage_sig(coords: &[(BlockCoord, AccessMode)]) -> u64 {
    let len = coords.len();
    if len == 0 {
        return 0;
    }
    use std::hash::{Hash, Hasher};
    let mut h = super::types::FxHasher::default();
    len.hash(&mut h);
    coords[0].0.hash(&mut h);
    coords[len >> 1].0.hash(&mut h);
    coords[len - 1].0.hash(&mut h);
    h.finish()
}

impl StorageRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    #[inline]
    pub fn mark_quantum_dirty(&mut self, coord: BlockCoord) {
        self.dirty_quantums.insert(coord);
        self.storage_epoch = self.storage_epoch.wrapping_add(1);
    }

    #[inline]
    pub fn mark_drawer_dirty(&mut self, coord: BlockCoord) {
        self.dirty_drawers.insert(coord);
        self.storage_epoch = self.storage_epoch.wrapping_add(1);
    }

    #[inline]
    pub fn mark_cell_dirty(&mut self, uuid: &str) {
        if !self.dirty_cells.contains(uuid) {
            self.dirty_cells.insert(uuid.to_string());
        }
        self.storage_epoch = self.storage_epoch.wrapping_add(1);
    }

    pub fn has_dirty(&self) -> bool {
        !self.dirty_quantums.is_empty()
            || !self.dirty_drawers.is_empty()
            || !self.dirty_cells.is_empty()
    }

    pub fn clear_dirty(&mut self) {
        self.dirty_quantums.clear();
        self.dirty_drawers.clear();
        self.dirty_cells.clear();
    }

    pub fn clear_hints(&mut self) {
        self.quantum_hint.clear();
        self.drawer_hint.clear();
        self.withdraw_hint.clear();
        self.all_items_cache = None;
    }

    /// O(1) epoch-cached variant of [`Self::network_all_items`]: returns the cached snapshot
    /// directly without scanning any storage backends when `storage_epoch` is unchanged.
    pub fn network_all_items_cached(
        &mut self,
        storage_coords_with_modes: &[(BlockCoord, AccessMode)],
    ) -> &[StoredItemStack] {
        let sig = network_storage_sig(storage_coords_with_modes);
        let epoch = self.storage_epoch;
        let hit = matches!(&self.all_items_cache, Some((s, e, _)) if *s == sig && *e == epoch);
        if !hit {
            let fresh = self.network_all_items(storage_coords_with_modes);
            self.all_items_cache = Some((sig, epoch, fresh));
        }
        &self.all_items_cache.as_ref().unwrap().2
    }

    /// Zero-allocation slice lookup of cell UUIDs accessible through a `CellDrive` or `EnderDrive`.
    #[inline]
    pub fn drive_cell_uuids_ref(&self, coord: &BlockCoord) -> &[String] {
        if let Some(drive) = self.cell_drives.get(coord) {
            return &drive.cell_uuids;
        }
        if let Some(ender) = self.ender_drives.get(coord) {
            if let Some(ch_id) = &ender.channel_id {
                if let Some(channel) = self.ender_channels.get(ch_id) {
                    return &channel.cell_uuids;
                }
            }
        }
        &[]
    }

    /// Resolves the cell UUIDs accessible through a `CellDrive` or `EnderDrive` at `coord`.
    pub fn drive_cell_uuids(&self, coord: &BlockCoord) -> Vec<String> {
        self.drive_cell_uuids_ref(coord).to_vec()
    }

    /// Aggregates all readable items across the given network storages (respecting
    /// `AccessMode::allows_output()`, deduplicating coordinates and shared EnderChannel cells).
    pub fn network_all_items(
        &self,
        storage_coords_with_modes: &[(BlockCoord, AccessMode)],
    ) -> Vec<StoredItemStack> {
        let mut totals: FxHashMap<&ItemKey, i64> =
            FxHashMap::with_capacity_and_hasher(64, Default::default());
        let mut seen_coords: FxHashSet<BlockCoord> =
            FxHashSet::with_capacity_and_hasher(storage_coords_with_modes.len(), Default::default());
        let mut seen_cells: FxHashSet<&str> = FxHashSet::default();
        let has_qs = !self.quantum_storages.is_empty();
        let has_dr = !self.drawers.is_empty();
        let has_drives = !self.cell_drives.is_empty() || !self.ender_drives.is_empty();
        let has_nc = !self.network_cells.is_empty();
        let has_sc = !self.simple_chests.is_empty();
        let has_vc = !self.vanilla_containers.is_empty();

        for (coord, mode) in storage_coords_with_modes {
            if !mode.allows_output() || !seen_coords.insert(*coord) {
                continue;
            }

            if has_qs && let Some(qs) = self.quantum_storages.get(coord) {
                if qs.amount > 0 {
                    if let Some(item) = &qs.item {
                        let e = totals.entry(item).or_insert(0);
                        *e = e.saturating_add(qs.amount);
                    }
                }
            }

            if has_dr && let Some(drawer) = self.drawers.get(coord) {
                for s in &drawer.slots {
                    if s.amount > 0 {
                        let e = totals.entry(&s.key).or_insert(0);
                        *e = e.saturating_add(s.amount);
                    }
                }
            }

            if has_drives { for cell_uuid in self.drive_cell_uuids_ref(coord) {
                if seen_cells.insert(cell_uuid.as_str()) {
                    if let Some(cell) = self.cells.get(cell_uuid) {
                        for s in &cell.items {
                            if s.amount > 0 {
                                let e = totals.entry(&s.key).or_insert(0);
                                *e = e.saturating_add(s.amount);
                            }
                        }
                    }
                }
            }

            } if has_nc && let Some(nc) = self.network_cells.get(coord) {
                for s in nc.slots.iter().flatten() {
                    if s.amount > 0 {
                        let e = totals.entry(&s.key).or_insert(0);
                        *e = e.saturating_add(s.amount);
                    }
                }
            }

            if has_sc && let Some(sc) = self.simple_chests.get(coord) {
                for s in sc.slots.iter().flatten() {
                    if s.amount > 0 {
                        let e = totals.entry(&s.key).or_insert(0);
                        *e = e.saturating_add(s.amount);
                    }
                }
            }

            if has_vc && let Some(vc) = self.vanilla_containers.get(coord) {
                for s in vc.slots.iter().flatten() {
                    if s.amount > 0 {
                        let e = totals.entry(&s.key).or_insert(0);
                        *e = e.saturating_add(s.amount);
                    }
                }
            }
        }

        let mut result: Vec<StoredItemStack> = totals
            .into_iter()
            .filter(|(_, amt)| *amt > 0)
            .map(|(key, amount)| StoredItemStack::new(key.clone(), amount))
            .collect();
        result.sort_by(|a, b| {
            b.amount
                .cmp(&a.amount)
                .then_with(|| a.key.item_id.cmp(&b.key.item_id))
                .then_with(|| a.key.custom_item_id.cmp(&b.key.custom_item_id))
        });
        result
    }

    /// Counts distinct item types across readable storages without sorting or cloning keys.
    pub fn count_distinct_item_types(
        &self,
        storage_coords_with_modes: &[(BlockCoord, AccessMode)],
    ) -> usize {
        let mut distinct: FxHashSet<&ItemKey> = FxHashSet::default();
        let mut seen_coords: FxHashSet<BlockCoord> = FxHashSet::default();
        let mut seen_cells: FxHashSet<&str> = FxHashSet::default();

        for (coord, mode) in storage_coords_with_modes {
            if !mode.allows_output() || !seen_coords.insert(*coord) {
                continue;
            }
            if let Some(qs) = self.quantum_storages.get(coord) {
                if qs.amount > 0 {
                    if let Some(item) = &qs.item {
                        distinct.insert(item);
                    }
                }
            }
            if let Some(drawer) = self.drawers.get(coord) {
                for s in &drawer.slots {
                    if s.amount > 0 {
                        distinct.insert(&s.key);
                    }
                }
            }
            for cell_uuid in self.drive_cell_uuids_ref(coord) {
                if seen_cells.insert(cell_uuid.as_str()) {
                    if let Some(cell) = self.cells.get(cell_uuid) {
                        for s in &cell.items {
                            if s.amount > 0 {
                                distinct.insert(&s.key);
                            }
                        }
                    }
                }
            }
            if let Some(nc) = self.network_cells.get(coord) {
                for s in nc.slots.iter().flatten() {
                    if s.amount > 0 {
                        distinct.insert(&s.key);
                    }
                }
            }
            if let Some(sc) = self.simple_chests.get(coord) {
                for s in sc.slots.iter().flatten() {
                    if s.amount > 0 {
                        distinct.insert(&s.key);
                    }
                }
            }
            if let Some(vc) = self.vanilla_containers.get(coord) {
                for s in vc.slots.iter().flatten() {
                    if s.amount > 0 {
                        distinct.insert(&s.key);
                    }
                }
            }
        }
        distinct.len()
    }

    /// Deposits `amount` of `key` across the network in strict priority order:
    /// 1. Matching locked/existing Quantum Storage
    /// 2. Drawer (`NetworksDrawer`)
    /// 3. `CellDrive` / `EnderDrive`
    /// 4. Empty Quantum Storage
    /// 5. `NetworkCell`
    /// 6. `SimpleStorageChest`
    /// 7. `VanillaContainerSnapshot`
    ///
    /// Uses a two-pass strategy for `void_excess`: first fills real capacity across all
    /// priorities so items are never prematurely voided while another storage has room,
    /// then voids any remaining excess into matching `void_excess`-enabled storages.
    pub fn network_deposit(
        &mut self,
        storage_coords_with_modes: &[(BlockCoord, AccessMode)],
        key: &ItemKey,
        amount: i64,
        ban_q_in_q: bool,
    ) -> i64 {
        if amount <= 0 {
            return 0;
        }
        let mut remaining = amount;
        let mut has_void_sink = false;
        let mut has_empty_quantum = false;
        let mut first_empty_quantum: Option<BlockCoord> = None;
        let net_sig = network_storage_sig(storage_coords_with_modes);
        let hint_key = (net_sig, key.fingerprint);

        // Priority 1 Fast Path: O(1) verified QuantumStorage hint
        if !self.quantum_storages.is_empty() {
            if let Some(&(h_idx, h_coord)) = self.quantum_hint.get(&hint_key) {
                if let Some(&(c, mode)) = storage_coords_with_modes.get(h_idx) {
                    if c == h_coord && mode.allows_input() {
                        if let Some(qs) = self.quantum_storages.get_mut(&h_coord) {
                            if qs.item.is_some() && qs.matches_item(key, MatchOption::Exact) {
                                if qs.void_excess {
                                    if !(ban_q_in_q && is_quantum_storage_item(key)) {
                                        has_void_sink = true;
                                    }
                                    let prev_void = qs.void_excess;
                                    qs.void_excess = false;
                                    let accepted =
                                        qs.deposit(key, remaining, MatchOption::Exact, ban_q_in_q);
                                    qs.void_excess = prev_void;
                                    if accepted > 0 {
                                        remaining -= accepted;
                                        self.dirty_quantums.insert(h_coord);
                                        self.storage_epoch = self.storage_epoch.wrapping_add(1);
                                    }
                                } else {
                                    let accepted =
                                        qs.deposit(key, remaining, MatchOption::Exact, ban_q_in_q);
                                    if accepted > 0 {
                                        remaining -= accepted;
                                        self.dirty_quantums.insert(h_coord);
                                        self.storage_epoch = self.storage_epoch.wrapping_add(1);
                                    }
                                }
                                if remaining <= 0 {
                                    return amount;
                                }
                            }
                        }
                    }
                }
            }
        }

        // Priority 1: matching locked/existing Quantum Storage (real capacity first)
        if !self.quantum_storages.is_empty() {
            for (idx, (coord, mode)) in storage_coords_with_modes.iter().enumerate() {
                if remaining <= 0 {
                    break;
                }
                if !mode.allows_input() {
                    continue;
                }
                if let Some(qs) = self.quantum_storages.get_mut(coord) {
                    if qs.item.is_some() {
                        if qs.matches_item(key, MatchOption::Exact) {
                            if qs.void_excess {
                                if !(ban_q_in_q && is_quantum_storage_item(key)) {
                                    has_void_sink = true;
                                }
                                let prev_void = qs.void_excess;
                                qs.void_excess = false;
                                let accepted =
                                    qs.deposit(key, remaining, MatchOption::Exact, ban_q_in_q);
                                qs.void_excess = prev_void;
                                if accepted > 0 {
                                    remaining -= accepted;
                                    self.dirty_quantums.insert(*coord);
                                    self.storage_epoch = self.storage_epoch.wrapping_add(1);
                                    if self.quantum_hint.len() < 16_384 {
                                        self.quantum_hint.insert(hint_key, (idx, *coord));
                                    }
                                }
                            } else {
                                let accepted =
                                    qs.deposit(key, remaining, MatchOption::Exact, ban_q_in_q);
                                if accepted > 0 {
                                    remaining -= accepted;
                                    self.dirty_quantums.insert(*coord);
                                    self.storage_epoch = self.storage_epoch.wrapping_add(1);
                                    if self.quantum_hint.len() < 16_384 {
                                        self.quantum_hint.insert(hint_key, (idx, *coord));
                                    }
                                }
                            }
                        }
                    } else if !qs.locked {
                        has_empty_quantum = true;
                        if first_empty_quantum.is_none() {
                            first_empty_quantum = Some(*coord);
                        }
                    }
                }
            }
        }

        // Priority 2: Drawers (O(1) verified hint first, then existing/locked matching slots, then new slots)
        if remaining > 0 && !self.drawers.is_empty() {
            if let Some(&(h_idx, h_coord)) = self.drawer_hint.get(&hint_key) {
                if let Some(&(c, mode)) = storage_coords_with_modes.get(h_idx) {
                    if c == h_coord && mode.allows_input() {
                        if let Some(drawer) = self.drawers.get_mut(&h_coord) {
                            let max_each = drawer.max_each();
                            if let Some(slot) = drawer
                                .slots
                                .iter_mut()
                                .find(|s| s.key.matches(key, MatchOption::Exact))
                            {
                                if drawer.void_excess {
                                    has_void_sink = true;
                                }
                                let space = max_each.saturating_sub(slot.amount).max(0);
                                let added = remaining.min(space);
                                if added > 0 {
                                    slot.amount = slot.amount.saturating_add(added);
                                    remaining -= added;
                                    self.dirty_drawers.insert(h_coord);
                                    self.storage_epoch = self.storage_epoch.wrapping_add(1);
                                }
                            }
                        }
                    }
                }
            }
            let mut has_free_drawer = false;
            let mut first_free_drawer: Option<BlockCoord> = None;
            for (idx, (coord, mode)) in storage_coords_with_modes.iter().enumerate() {
                if remaining <= 0 {
                    break;
                }
                if !mode.allows_input() {
                    continue;
                }
                if let Some(drawer) = self.drawers.get_mut(coord) {
                    let max_each = drawer.max_each();
                    if let Some(slot) = drawer
                        .slots
                        .iter_mut()
                        .find(|s| s.key.matches(key, MatchOption::Exact))
                    {
                        if drawer.void_excess {
                            has_void_sink = true;
                        }
                        let space = max_each.saturating_sub(slot.amount).max(0);
                        let added = remaining.min(space);
                        if added > 0 {
                            slot.amount = slot.amount.saturating_add(added);
                            remaining -= added;
                            self.dirty_drawers.insert(*coord);
                            self.storage_epoch = self.storage_epoch.wrapping_add(1);
                            if self.drawer_hint.len() < 16_384 {
                                self.drawer_hint.insert(hint_key, (idx, *coord));
                            }
                        }
                    } else if !drawer.locked && drawer.slots.len() < drawer.max_types() {
                        has_free_drawer = true;
                        if first_free_drawer.is_none() {
                            first_free_drawer = Some(*coord);
                        }
                    }
                }
            }
            if remaining > 0 && has_free_drawer {
                if let Some(fc) = first_free_drawer {
                    if let Some(drawer) = self.drawers.get_mut(&fc) {
                        let accepted = if drawer.void_excess {
                            let prev_void = drawer.void_excess;
                            drawer.void_excess = false;
                            let accepted = drawer.deposit(key, remaining, MatchOption::Exact);
                            drawer.void_excess = prev_void;
                            if accepted > 0 || drawer.has_slot_for(key, MatchOption::Exact) {
                                has_void_sink = true;
                            }
                            accepted
                        } else {
                            drawer.deposit(key, remaining, MatchOption::Exact)
                        };
                        if accepted > 0 {
                            remaining -= accepted;
                            self.dirty_drawers.insert(fc);
                            self.storage_epoch = self.storage_epoch.wrapping_add(1);
                        }
                    }
                }
                if remaining > 0 {
                    for (coord, mode) in storage_coords_with_modes {
                        if remaining <= 0 {
                            break;
                        }
                        if !mode.allows_input() || Some(*coord) == first_free_drawer {
                            continue;
                        }
                        if let Some(drawer) = self.drawers.get_mut(coord) {
                            if !drawer.has_slot_for(key, MatchOption::Exact) {
                                let accepted = if drawer.void_excess {
                                    let prev_void = drawer.void_excess;
                                    drawer.void_excess = false;
                                    let accepted =
                                        drawer.deposit(key, remaining, MatchOption::Exact);
                                    drawer.void_excess = prev_void;
                                    if accepted > 0
                                        || drawer.has_slot_for(key, MatchOption::Exact)
                                    {
                                        has_void_sink = true;
                                    }
                                    accepted
                                } else {
                                    drawer.deposit(key, remaining, MatchOption::Exact)
                                };
                                if accepted > 0 {
                                    remaining -= accepted;
                                    self.dirty_drawers.insert(*coord);
                                    self.storage_epoch = self.storage_epoch.wrapping_add(1);
                                }
                            }
                        }
                    }
                }
            }
        }

        // Priority 3: CellDrive / EnderDrive (split-borrowed, zero String clones)
        if remaining > 0 && (!self.cell_drives.is_empty() || !self.ender_drives.is_empty()) {
            let mut visited_cells: FxHashSet<&str> = FxHashSet::default();
            let cell_drives = &self.cell_drives;
            let ender_drives = &self.ender_drives;
            let ender_channels = &self.ender_channels;
            let cells = &mut self.cells;
            let dirty_cells = &mut self.dirty_cells;
            let storage_epoch = &mut self.storage_epoch;
            for (coord, mode) in storage_coords_with_modes {
                if remaining <= 0 {
                    break;
                }
                if !mode.allows_input() {
                    continue;
                }
                let uuids: &[String] = if let Some(d) = cell_drives.get(coord) {
                    &d.cell_uuids
                } else if let Some(e) = ender_drives.get(coord) {
                    e.channel_id
                        .as_deref()
                        .and_then(|ch| ender_channels.get(ch))
                        .map(|c| c.cell_uuids.as_slice())
                        .unwrap_or(&[])
                } else {
                    &[]
                };
                for cell_uuid in uuids {
                    if remaining <= 0 {
                        break;
                    }
                    if !visited_cells.insert(cell_uuid.as_str()) {
                        continue;
                    }
                    if let Some(cell) = cells.get_mut(cell_uuid) {
                        let accepted = if cell.void_excess {
                            let prev_void = cell.void_excess;
                            cell.void_excess = false;
                            let accepted = cell.deposit(key, remaining, MatchOption::Exact);
                            cell.void_excess = prev_void;
                            if CellAcceptRules::can_accept(key)
                                && (accepted > 0
                                    || cell
                                        .items
                                        .iter()
                                        .any(|s| s.key.matches(key, MatchOption::Exact)))
                            {
                                has_void_sink = true;
                            }
                            accepted
                        } else {
                            cell.deposit(key, remaining, MatchOption::Exact)
                        };
                        if accepted > 0 {
                            remaining -= accepted;
                            if !dirty_cells.contains(cell_uuid.as_str()) {
                                dirty_cells.insert(cell_uuid.clone());
                            }
                            *storage_epoch = storage_epoch.wrapping_add(1);
                        }
                    }
                }
            }
        }

        // Priority 4: empty unlocked Quantum Storage
        if remaining > 0 && has_empty_quantum {
            if let Some(fc) = first_empty_quantum {
                if let Some(qs) = self.quantum_storages.get_mut(&fc) {
                    if qs.item.is_none() && !qs.locked {
                        let accepted = if qs.void_excess {
                            let prev_void = qs.void_excess;
                            qs.void_excess = false;
                            let accepted =
                                qs.deposit(key, remaining, MatchOption::Exact, ban_q_in_q);
                            qs.void_excess = prev_void;
                            if accepted > 0 && !(ban_q_in_q && is_quantum_storage_item(key)) {
                                has_void_sink = true;
                            }
                            accepted
                        } else {
                            qs.deposit(key, remaining, MatchOption::Exact, ban_q_in_q)
                        };
                        if accepted > 0 {
                            remaining -= accepted;
                            self.dirty_quantums.insert(fc);
                            self.storage_epoch = self.storage_epoch.wrapping_add(1);
                        }
                    }
                }
            }
            if remaining > 0 {
                for (coord, mode) in storage_coords_with_modes {
                    if remaining <= 0 {
                        break;
                    }
                    if !mode.allows_input() || Some(*coord) == first_empty_quantum {
                        continue;
                    }
                    if let Some(qs) = self.quantum_storages.get_mut(coord) {
                        if qs.item.is_none() && !qs.locked {
                            let accepted = if qs.void_excess {
                                let prev_void = qs.void_excess;
                                qs.void_excess = false;
                                let accepted =
                                    qs.deposit(key, remaining, MatchOption::Exact, ban_q_in_q);
                                qs.void_excess = prev_void;
                                if accepted > 0 && !(ban_q_in_q && is_quantum_storage_item(key)) {
                                    has_void_sink = true;
                                }
                                accepted
                            } else {
                                qs.deposit(key, remaining, MatchOption::Exact, ban_q_in_q)
                            };
                            if accepted > 0 {
                                remaining -= accepted;
                                self.dirty_quantums.insert(*coord);
                                self.storage_epoch = self.storage_epoch.wrapping_add(1);
                            }
                        }
                    }
                }
            }
        }

        // Priority 5: NetworkCell
        if remaining > 0 && !self.network_cells.is_empty() {
            for (coord, mode) in storage_coords_with_modes {
                if remaining <= 0 {
                    break;
                }
                if !mode.allows_input() {
                    continue;
                }
                if let Some(nc) = self.network_cells.get_mut(coord) {
                    let accepted = nc.deposit(key, remaining, MatchOption::Exact);
                    if accepted > 0 {
                        remaining -= accepted;
                        self.storage_epoch = self.storage_epoch.wrapping_add(1);
                    }
                }
            }
        }

        // Priority 6: SimpleStorageChest
        if remaining > 0 && !self.simple_chests.is_empty() {
            for (coord, mode) in storage_coords_with_modes {
                if remaining <= 0 {
                    break;
                }
                if !mode.allows_input() {
                    continue;
                }
                if let Some(sc) = self.simple_chests.get_mut(coord) {
                    let accepted = sc.deposit(key, remaining, MatchOption::Exact);
                    if accepted > 0 {
                        remaining -= accepted;
                        self.storage_epoch = self.storage_epoch.wrapping_add(1);
                    }
                }
            }
        }

        // Priority 7: VanillaContainerSnapshot
        if remaining > 0 && !self.vanilla_containers.is_empty() {
            for (coord, mode) in storage_coords_with_modes {
                if remaining <= 0 {
                    break;
                }
                if !mode.allows_input() {
                    continue;
                }
                if let Some(vc) = self.vanilla_containers.get_mut(coord) {
                    let accepted = vc.deposit(key, remaining, MatchOption::Exact);
                    if accepted > 0 {
                        remaining -= accepted;
                        self.storage_epoch = self.storage_epoch.wrapping_add(1);
                    }
                }
            }
        }

        // Pass 2: if excess remains and a matching storage has `void_excess` enabled, void remainder.
        if remaining > 0 && has_void_sink {
            return amount;
        }

        amount - remaining
    }

    /// Withdraws up to `req.amount` across all readable network storages,
    /// respecting `AccessMode::allows_output()`. Zero `ItemKey` clones.
    pub fn network_withdraw(
        &mut self,
        storage_coords_with_modes: &[(BlockCoord, AccessMode)],
        req: &ItemRequest,
    ) -> i64 {
        if req.amount <= 0 {
            return 0;
        }
        let mut remaining = req.amount;
        let mut visited_cells: FxHashSet<&str> = FxHashSet::default();

        let quantum_storages = &mut self.quantum_storages;
        let drawers = &mut self.drawers;
        let cell_drives = &self.cell_drives;
        let ender_drives = &self.ender_drives;
        let ender_channels = &self.ender_channels;
        let cells = &mut self.cells;
        let network_cells = &mut self.network_cells;
        let simple_chests = &mut self.simple_chests;
        let vanilla_containers = &mut self.vanilla_containers;

        let net_sig = network_storage_sig(storage_coords_with_modes);
        let hint_key = (net_sig, req.key.fingerprint);
        let withdraw_hint = &mut self.withdraw_hint;
        let dirty_quantums = &mut self.dirty_quantums;
        let dirty_drawers = &mut self.dirty_drawers;
        let dirty_cells = &mut self.dirty_cells;
        let storage_epoch = &mut self.storage_epoch;

        let has_qs = !quantum_storages.is_empty();
        let has_dr = !drawers.is_empty();
        let has_cd = !cell_drives.is_empty();
        let has_ed = !ender_drives.is_empty();
        let has_nc = !network_cells.is_empty();
        let has_sc = !simple_chests.is_empty();
        let has_vc = !vanilla_containers.is_empty();

        // O(1) verified withdraw hint fast path (avoids scanning hundreds of unrelated storages)
        if req.match_option == MatchOption::Exact {
            if let Some(&(h_idx, h_coord)) = withdraw_hint.get(&hint_key) {
                if let Some(&(c, mode)) = storage_coords_with_modes.get(h_idx) {
                    if c == h_coord && mode.allows_output() {
                        if has_qs {
                            if let Some(qs) = quantum_storages.get_mut(&h_coord) {
                                let took = qs.withdraw_key(&req.key, remaining, req.match_option);
                                if took > 0 {
                                    remaining -= took;
                                    dirty_quantums.insert(h_coord);
                                    *storage_epoch = storage_epoch.wrapping_add(1);
                                    if remaining <= 0 {
                                        return req.amount;
                                    }
                                }
                            }
                        }
                        if remaining > 0 && has_dr {
                            if let Some(drawer) = drawers.get_mut(&h_coord) {
                                let took = drawer.withdraw_key(&req.key, remaining, req.match_option);
                                if took > 0 {
                                    remaining -= took;
                                    dirty_drawers.insert(h_coord);
                                    *storage_epoch = storage_epoch.wrapping_add(1);
                                    if remaining <= 0 {
                                        return req.amount;
                                    }
                                }
                            }
                        }
                        if remaining > 0 && (has_cd || has_ed) {
                            let uuids: &[String] = if has_cd {
                                cell_drives
                                    .get(&h_coord)
                                    .map(|d| d.cell_uuids.as_slice())
                                    .unwrap_or(&[])
                            } else {
                                &[]
                            };
                            let uuids = if uuids.is_empty() && has_ed {
                                ender_drives
                                    .get(&h_coord)
                                    .and_then(|e| e.channel_id.as_deref())
                                    .and_then(|ch| ender_channels.get(ch))
                                    .map(|c| c.cell_uuids.as_slice())
                                    .unwrap_or(&[])
                            } else {
                                uuids
                            };
                            for cell_uuid in uuids {
                                if remaining <= 0 {
                                    break;
                                }
                                if !visited_cells.insert(cell_uuid.as_str()) {
                                    continue;
                                }
                                if let Some(cell) = cells.get_mut(cell_uuid) {
                                    let took = cell.withdraw_key(&req.key, remaining, req.match_option);
                                    if took > 0 {
                                        remaining -= took;
                                        if !dirty_cells.contains(cell_uuid.as_str()) {
                                            dirty_cells.insert(cell_uuid.clone());
                                        }
                                        *storage_epoch = storage_epoch.wrapping_add(1);
                                    }
                                }
                            }
                            if remaining <= 0 {
                                return req.amount;
                            }
                        }
                    }
                }
            }
        }

        for (idx, (coord, mode)) in storage_coords_with_modes.iter().enumerate() {
            if remaining <= 0 {
                break;
            }
            if !mode.allows_output() {
                continue;
            }

            if has_qs {
                if let Some(qs) = quantum_storages.get_mut(coord) {
                    let took = qs.withdraw_key(&req.key, remaining, req.match_option);
                    if took > 0 {
                        remaining -= took;
                        dirty_quantums.insert(*coord);
                        *storage_epoch = storage_epoch.wrapping_add(1);
                        if req.match_option == MatchOption::Exact && withdraw_hint.len() < 16_384 {
                            withdraw_hint.insert(hint_key, (idx, *coord));
                        }
                        if remaining <= 0 {
                            break;
                        }
                    }
                }
            }

            if has_dr {
                if let Some(drawer) = drawers.get_mut(coord) {
                    let took = drawer.withdraw_key(&req.key, remaining, req.match_option);
                    if took > 0 {
                        remaining -= took;
                        dirty_drawers.insert(*coord);
                        *storage_epoch = storage_epoch.wrapping_add(1);
                        if req.match_option == MatchOption::Exact && withdraw_hint.len() < 16_384 {
                            withdraw_hint.insert(hint_key, (idx, *coord));
                        }
                        if remaining <= 0 {
                            break;
                        }
                    }
                }
            }

            if has_cd || has_ed {
                let uuids: &[String] = if has_cd {
                    cell_drives
                        .get(coord)
                        .map(|d| d.cell_uuids.as_slice())
                        .unwrap_or(&[])
                } else {
                    &[]
                };
                let uuids = if uuids.is_empty() && has_ed {
                    ender_drives
                        .get(coord)
                        .and_then(|e| e.channel_id.as_deref())
                        .and_then(|ch| ender_channels.get(ch))
                        .map(|c| c.cell_uuids.as_slice())
                        .unwrap_or(&[])
                } else {
                    uuids
                };
                for cell_uuid in uuids {
                    if remaining <= 0 {
                        break;
                    }
                    if !visited_cells.insert(cell_uuid.as_str()) {
                        continue;
                    }
                    if let Some(cell) = cells.get_mut(cell_uuid) {
                        let took = cell.withdraw_key(&req.key, remaining, req.match_option);
                        if took > 0 {
                            remaining -= took;
                            if !dirty_cells.contains(cell_uuid.as_str()) {
                                dirty_cells.insert(cell_uuid.clone());
                            }
                            *storage_epoch = storage_epoch.wrapping_add(1);
                            if req.match_option == MatchOption::Exact && withdraw_hint.len() < 16_384 {
                                withdraw_hint.insert(hint_key, (idx, *coord));
                            }
                        }
                    }
                }
            }

            if remaining > 0 && has_nc {
                if let Some(nc) = network_cells.get_mut(coord) {
                    remaining -= nc.withdraw_key(&req.key, remaining, req.match_option);
                }
            }

            if remaining > 0 && has_sc {
                if let Some(sc) = simple_chests.get_mut(coord) {
                    remaining -= sc.withdraw_key(&req.key, remaining, req.match_option);
                }
            }

            if remaining > 0 && has_vc {
                if let Some(vc) = vanilla_containers.get_mut(coord) {
                    remaining -= vc.withdraw_key(&req.key, remaining, req.match_option);
                }
            }
        }

        req.amount - remaining
    }

    /// Counts matching items across all readable network storages,
    /// respecting `AccessMode::allows_output()`, deduplicating coordinates and shared cells.
    pub fn network_count(
        &self,
        storage_coords_with_modes: &[(BlockCoord, AccessMode)],
        key: &ItemKey,
        match_opt: MatchOption,
    ) -> i64 {
        let mut total = 0i64;
        let mut seen_coords: FxHashSet<BlockCoord> =
            FxHashSet::with_capacity_and_hasher(storage_coords_with_modes.len(), Default::default());
        let mut seen_cells: FxHashSet<&str> = FxHashSet::default();

        for (coord, mode) in storage_coords_with_modes {
            if !mode.allows_output() || !seen_coords.insert(*coord) {
                continue;
            }

            if let Some(qs) = self.quantum_storages.get(coord) {
                if qs.amount > 0 && qs.matches_item(key, match_opt) {
                    total = total.saturating_add(qs.amount);
                }
            }

            if let Some(drawer) = self.drawers.get(coord) {
                total = total.saturating_add(drawer.count_of(key, match_opt));
            }

            for cell_uuid in self.drive_cell_uuids_ref(coord) {
                if seen_cells.insert(cell_uuid.as_str()) {
                    if let Some(cell) = self.cells.get(cell_uuid) {
                        total = total.saturating_add(cell.count_of(key, match_opt));
                    }
                }
            }

            if let Some(nc) = self.network_cells.get(coord) {
                total = total.saturating_add(nc.count_of(key, match_opt));
            }

            if let Some(sc) = self.simple_chests.get(coord) {
                total = total.saturating_add(sc.count_of(key, match_opt));
            }

            if let Some(vc) = self.vanilla_containers.get(coord) {
                total = total.saturating_add(vc.count_of(key, match_opt));
            }
        }

        total
    }
}

// ============================================================================
// Unit Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn coord(x: i32) -> BlockCoord {
        BlockCoord::new("minecraft:overworld", x, 64, 0)
    }

    fn diamond() -> ItemKey {
        ItemKey::vanilla("minecraft:diamond")
    }

    fn emerald() -> ItemKey {
        ItemKey::vanilla("minecraft:emerald")
    }

    fn pearl() -> ItemKey {
        ItemKey::vanilla("minecraft:ender_pearl")
    }

    fn sword() -> ItemKey {
        ItemKey::vanilla("minecraft:diamond_sword")
    }

    fn quantum_item() -> ItemKey {
        ItemKey::custom(
            "minecraft:chest",
            "NTW_QUANTUM_STORAGE_1",
            Some("Quantum Storage 1".into()),
        )
    }

    #[test]
    fn quantum_storage_tiers_and_custom_limit() {
        let expected = [
            (0, 64),
            (1, 4_096),
            (2, 32_768),
            (3, 262_144),
            (4, 2_097_152),
            (5, 16_777_216),
            (6, 134_217_728),
            (7, 1_073_741_824),
            (8, 2_147_483_647),
        ];
        for (tier, cap) in expected {
            let mut qs = QuantumStorageState::for_tier(tier);
            assert_eq!(qs.limit, cap);
            assert_eq!(qs.available_space(), cap);
            assert!(!qs.supports_custom_max);
            assert!(!qs.set_custom_limit(100));
        }

        let mut adv = QuantumStorageState::advanced(500);
        assert!(adv.supports_custom_max);
        assert_eq!(adv.limit, 500);
        assert!(adv.set_custom_limit(10_000));
        assert_eq!(adv.limit, 10_000);
        assert!(adv.set_custom_limit(i64::MAX));
        assert_eq!(adv.limit, i32::MAX as i64);
        assert!(!adv.set_custom_limit(0));
    }

    #[test]
    fn quantum_storage_void_lock_and_anti_nesting() {
        let mut qs = QuantumStorageState::for_tier(0); // limit 64
        let d = diamond();
        let e = emerald();
        let q_item = quantum_item();

        // Anti-nesting blocks Quantum Storage items when enabled
        assert_eq!(qs.deposit(&q_item, 1, MatchOption::Exact, true), 0);
        assert!(qs.is_empty());

        // Deposit up to limit without void_excess
        assert_eq!(qs.deposit(&d, 100, MatchOption::Exact, true), 64);
        assert_eq!(qs.amount, 64);
        assert_eq!(qs.available_space(), 0);
        assert_eq!(qs.deposit(&e, 10, MatchOption::Exact, true), 0);

        // Toggle void_excess: matching excess is accepted & voided, non-matching still rejected
        assert!(qs.toggle_void_excess());
        assert_eq!(qs.deposit(&d, 50, MatchOption::Exact, true), 50);
        assert_eq!(qs.amount, 64);
        assert_eq!(qs.deposit(&e, 50, MatchOption::Exact, true), 0);

        // Lock preserves item binding even at amount 0
        qs.set_locked(true);
        assert_eq!(qs.withdraw(&ItemRequest::new(d.clone(), 64)), 64);
        assert_eq!(qs.amount, 0);
        assert_eq!(qs.item, Some(d.clone()));
        assert_eq!(qs.deposit(&e, 10, MatchOption::Exact, true), 0);
        assert_eq!(qs.deposit(&d, 10, MatchOption::Exact, true), 10);

        // Unlocking when empty clears item
        assert_eq!(qs.withdraw(&ItemRequest::new(d.clone(), 10)), 10);
        qs.set_locked(false);
        assert_eq!(qs.item, None);
    }

    #[test]
    fn drawers_all_13_tiers_lock_void_and_upgrade() {
        let expected: [(u8, usize, i64); 13] = [
            (1, 32, 256),
            (2, 32, 1_024),
            (3, 32, 4_096),
            (4, 32, 32_768),
            (5, 32, 262_144),
            (6, 32, 2_097_152),
            (7, 32, 4_194_304),
            (8, 32, 8_388_608),
            (9, 32, 16_777_216),
            (10, 32, 33_554_432),
            (11, 32, 134_217_728),
            (12, 35, 1_073_741_824),
            (13, 35, 2_147_483_647),
        ];

        for (tier, max_types, max_each) in expected {
            let d = DrawerState::from_tier(tier).expect("valid tier");
            assert_eq!(d.max_types(), max_types);
            assert_eq!(d.max_each(), max_each);
        }
        assert!(DrawerState::from_tier(0).is_none());
        assert!(DrawerState::from_tier(14).is_none());

        let mut drawer = DrawerState::new(StorageUnitType::Tiny);
        assert_eq!(drawer.deposit(&diamond(), 300, MatchOption::Exact), 256);
        assert_eq!(drawer.count_of(&diamond(), MatchOption::Exact), 256);

        // Void excess on matching slot
        drawer.void_excess = true;
        assert_eq!(drawer.deposit(&diamond(), 100, MatchOption::Exact), 100);
        assert_eq!(drawer.count_of(&diamond(), MatchOption::Exact), 256);
        drawer.void_excess = false;

        // Lock keeps 0-amount slot and blocks new item types
        drawer.set_locked(true);
        assert_eq!(drawer.withdraw(&ItemRequest::new(diamond(), 256)), 256);
        assert_eq!(drawer.slots.len(), 1);
        assert_eq!(drawer.deposit(&emerald(), 10, MatchOption::Exact), 0);
        assert_eq!(drawer.deposit(&diamond(), 50, MatchOption::Exact), 50);

        // Upgrade tier expands capacity
        assert!(!drawer.upgrade_tier(StorageUnitType::Tiny));
        assert!(drawer.upgrade_tier(StorageUnitType::Mini));
        assert_eq!(drawer.max_each(), 1_024);
        assert_eq!(drawer.deposit(&diamond(), 1_000, MatchOption::Exact), 974);
        assert_eq!(drawer.count_of(&diamond(), MatchOption::Exact), 1_024);
    }

    #[test]
    fn cells_drives_ender_channels_and_cleaner() {
        let mut cell = CellState::new("cell-1", CellTier::T1);
        assert_eq!(cell.max_types, 1);
        assert_eq!(cell.max_total_amount, 64);

        assert_eq!(cell.deposit(&diamond(), 40, MatchOption::Exact), 40);
        // Second item type rejected until upgraded
        assert_eq!(cell.deposit(&emerald(), 10, MatchOption::Exact), 0);

        // Upgrade max_types with cap
        assert_eq!(cell.upgrade_max_types(2, 64), 2);
        assert_eq!(cell.max_types, 3);
        assert_eq!(cell.max_total_amount, 192);
        assert_eq!(cell.deposit(&emerald(), 64, MatchOption::Exact), 64);
        // Per-type cap still 64
        assert_eq!(cell.deposit(&emerald(), 10, MatchOption::Exact), 0);

        // Oversized NBT rejected by CellAcceptRules
        let oversized = ItemKey::vanilla("minecraft:written_book")
            .with_nbt(vec![0u8; CELL_MAX_ITEM_NBT_BYTES + 1]);
        assert_eq!(cell.deposit(&oversized, 1, MatchOption::Exact), 0);

        // CellDrive capacity = 10 & whitelist
        let mut drive = CellDriveState::new(Some("owner-1".into()));
        assert!(drive.can_access("owner-1"));
        assert!(!drive.can_access("guest-1"));
        assert!(drive.add_whitelist("guest-1"));
        assert!(drive.can_access("guest-1"));
        for i in 0..10 {
            assert!(drive.insert_cell(format!("cell-{i}")));
        }
        assert!(!drive.insert_cell("cell-10")); // max 10
        assert!(!drive.insert_cell("cell-0")); // duplicate

        // CellCleaner clears cell
        let cleared = cell.clear();
        assert_eq!(cleared.len(), 2);
        assert!(cell.all_items().is_empty());

        // EnderDrive channel sharing via StorageRegistry
        let mut reg = StorageRegistry::new();
        let mut shared_cell = CellState::new("ender-cell-1", CellTier::T4);
        shared_cell.deposit(&diamond(), 120, MatchOption::Exact);
        reg.cells.insert("ender-cell-1".into(), shared_cell);

        let mut ch = EnderChannelState::new("ch-alpha");
        ch.insert_cell("ender-cell-1");
        reg.ender_channels.insert("ch-alpha".into(), ch);

        let ed1 = coord(1);
        let ed2 = coord(2);
        reg.ender_drives.insert(
            ed1.clone(),
            EnderDriveState::new(Some("ch-alpha".into()), None),
        );
        reg.ender_drives.insert(
            ed2.clone(),
            EnderDriveState::new(Some("ch-alpha".into()), None),
        );

        // Both EnderDrives see the same channel without double-counting
        let both = vec![
            (ed1.clone(), AccessMode::ReadWrite),
            (ed2.clone(), AccessMode::ReadWrite),
        ];
        assert_eq!(
            reg.network_count(&both, &diamond(), MatchOption::Exact),
            120
        );
        // Depositing via ed1 is visible from ed2
        assert_eq!(
            reg.network_deposit(
                &[(ed1.clone(), AccessMode::ReadWrite)],
                &diamond(),
                30,
                true
            ),
            30
        );
        assert_eq!(
            reg.network_count(
                &[(ed2.clone(), AccessMode::ReadWrite)],
                &diamond(),
                MatchOption::Exact
            ),
            150
        );
    }

    #[test]
    fn converters_transfer_losslessly() {
        let mut qs = QuantumStorageState::for_tier(1); // 4096
        qs.deposit(&diamond(), 500, MatchOption::Exact, true);

        let mut cell = CellState::new("c-conv", CellTier::T2); // 256 per type
        cell.void_excess = true; // Must NOT void items during conversion!

        let moved = transfer_quantum_to_cell(&mut qs, &mut cell, None);
        assert_eq!(moved, 256);
        assert_eq!(qs.amount, 244);
        assert_eq!(cell.count_of(&diamond(), MatchOption::Exact), 256);
        assert!(cell.void_excess); // Flag restored

        // Cell -> Drawer lossless
        let mut drawer = DrawerState::new(StorageUnitType::Tiny); // 256 each
        let moved2 = transfer_cell_to_drawer(&mut cell, &mut drawer, None, Some(100));
        assert_eq!(moved2, 100);
        assert_eq!(cell.count_of(&diamond(), MatchOption::Exact), 156);
        assert_eq!(drawer.count_of(&diamond(), MatchOption::Exact), 100);

        // CellQuantumConverter: split 156 diamonds into 64-limit quantums -> 64 + 64 + 28
        let quantums = convert_cell_to_quantums(&mut cell, 64, true);
        assert_eq!(quantums.len(), 3);
        let sum: i64 = quantums.iter().map(|q| q.amount).sum();
        assert_eq!(sum, 156);
        assert!(cell.all_items().is_empty());
    }

    #[test]
    fn slotted_storages_respect_max_stack_size() {
        let mut nc = NetworkCellState::new();
        assert_eq!(nc.slots.len(), 54);
        // Ender pearls stack to 16 -> 35 pearls occupy 3 slots (16, 16, 3)
        assert_eq!(nc.deposit(&pearl(), 35, MatchOption::Exact), 35);
        let occupied: Vec<i64> = nc
            .slots
            .iter()
            .flatten()
            .map(|s| s.amount)
            .collect();
        assert_eq!(occupied, vec![16, 16, 3]);

        // Unstackable sword (max_stack = 1) occupies 2 separate slots
        let mut sc = SimpleStorageChestState::new();
        assert_eq!(sc.deposit(&sword(), 2, MatchOption::Exact), 2);
        let sword_slots: Vec<i64> = sc.slots.iter().flatten().map(|s| s.amount).collect();
        assert_eq!(sword_slots, vec![1, 1]);
        assert_eq!(sc.withdraw(&ItemRequest::new(sword(), 1)), 1);
        assert_eq!(sc.count_of(&sword(), MatchOption::Exact), 1);
    }

    #[test]
    fn registry_deposit_priority_and_access_modes() {
        let mut reg = StorageRegistry::new();

        let c_empty_q = coord(1);
        let c_match_q = coord(2);
        let c_drawer = coord(3);
        let c_drive = coord(4);
        let c_ncell = coord(5);
        let c_schest = coord(6);
        let c_out_only = coord(7);
        let c_in_only = coord(8);
        let c_locked = coord(9);

        // 1. Matching Quantum (limit 64, currently 54 -> room 10)
        let mut match_q = QuantumStorageState::for_tier(0);
        match_q.deposit(&diamond(), 54, MatchOption::Exact, true);
        reg.quantum_storages.insert(c_match_q.clone(), match_q);

        // 2. Drawer (Tiny -> 256, currently 246 -> room 10)
        let mut drawer = DrawerState::new(StorageUnitType::Tiny);
        drawer.deposit(&diamond(), 246, MatchOption::Exact);
        reg.drawers.insert(c_drawer.clone(), drawer);

        // 3. CellDrive with 1 cell (T1 -> 64, currently 54 -> room 10)
        let mut cell = CellState::new("c-prio", CellTier::T1);
        cell.deposit(&diamond(), 54, MatchOption::Exact);
        reg.cells.insert("c-prio".into(), cell);
        let mut drive = CellDriveState::new(None);
        drive.insert_cell("c-prio");
        reg.cell_drives.insert(c_drive.clone(), drive);

        // 4. Empty Quantum (limit 64 -> room 64)
        reg.quantum_storages
            .insert(c_empty_q.clone(), QuantumStorageState::for_tier(0));

        // 5. NetworkCell & 6. SimpleStorageChest
        reg.network_cells
            .insert(c_ncell.clone(), NetworkCellState::new());
        reg.simple_chests
            .insert(c_schest.clone(), SimpleStorageChestState::new());

        // AccessMode enforcement storages
        let mut out_only_q = QuantumStorageState::for_tier(0);
        out_only_q.deposit(&emerald(), 20, MatchOption::Exact, true);
        reg.quantum_storages.insert(c_out_only.clone(), out_only_q);

        let mut in_only_q = QuantumStorageState::for_tier(0);
        in_only_q.deposit(&emerald(), 15, MatchOption::Exact, true);
        reg.quantum_storages.insert(c_in_only.clone(), in_only_q);

        let mut locked_q = QuantumStorageState::for_tier(0);
        locked_q.deposit(&emerald(), 10, MatchOption::Exact, true);
        reg.quantum_storages.insert(c_locked.clone(), locked_q);

        // Deliberately list empty quantum BEFORE matching quantum to prove priority order!
        let storages = vec![
            (c_schest.clone(), AccessMode::ReadWrite),
            (c_ncell.clone(), AccessMode::ReadWrite),
            (c_empty_q.clone(), AccessMode::ReadWrite),
            (c_drive.clone(), AccessMode::ReadWrite),
            (c_drawer.clone(), AccessMode::ReadWrite),
            (c_match_q.clone(), AccessMode::ReadWrite),
        ];

        // Deposit 100 diamonds:
        // 10 -> matching quantum (now 64)
        // 10 -> drawer (now 256)
        // 10 -> cell drive (now 64)
        // 64 -> empty quantum (now 64)
        // 6  -> network cell (now 6)
        // 0  -> simple chest (still 0)
        assert_eq!(reg.network_deposit(&storages, &diamond(), 100, true), 100);
        assert_eq!(reg.quantum_storages[&c_match_q].amount, 64);
        assert_eq!(
            reg.drawers[&c_drawer].count_of(&diamond(), MatchOption::Exact),
            256
        );
        assert_eq!(
            reg.cells["c-prio"].count_of(&diamond(), MatchOption::Exact),
            64
        );
        assert_eq!(reg.quantum_storages[&c_empty_q].amount, 64);
        assert_eq!(
            reg.network_cells[&c_ncell].count_of(&diamond(), MatchOption::Exact),
            6
        );
        assert_eq!(
            reg.simple_chests[&c_schest].count_of(&diamond(), MatchOption::Exact),
            0
        );

        // AccessMode checks
        let mode_storages = vec![
            (c_out_only.clone(), AccessMode::OutputOnly),
            (c_in_only.clone(), AccessMode::InputOnly),
            (c_locked.clone(), AccessMode::Locked),
        ];

        // Only OutputOnly (20) is readable; InputOnly (15) and Locked (10) are not
        assert_eq!(
            reg.network_count(&mode_storages, &emerald(), MatchOption::Exact),
            20
        );
        let all = reg.network_all_items(&mode_storages);
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].amount, 20);

        // Depositing 10 emeralds goes ONLY to InputOnly (now 25), skipping OutputOnly & Locked
        assert_eq!(
            reg.network_deposit(&mode_storages, &emerald(), 10, true),
            10
        );
        assert_eq!(reg.quantum_storages[&c_in_only].amount, 25);
        assert_eq!(reg.quantum_storages[&c_out_only].amount, 20);
        assert_eq!(reg.quantum_storages[&c_locked].amount, 10);

        // Withdrawing 50 emeralds takes ONLY the 20 from OutputOnly
        assert_eq!(
            reg.network_withdraw(&mode_storages, &ItemRequest::new(emerald(), 50)),
            20
        );
        assert_eq!(reg.quantum_storages[&c_out_only].amount, 0);
        assert_eq!(reg.quantum_storages[&c_in_only].amount, 25);
        assert_eq!(reg.quantum_storages[&c_locked].amount, 10);
    }
}
