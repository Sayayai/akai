//! NetworksExpansion cargo, transfer, and chain transport tick executors.
//!
//! Decoupled from any live Minecraft server runtime via [`NetworkAccess`] and
//! [`WorldContainerAccess`] traits so every machine can be unit-tested in isolation
//! and wired cleanly into Akai's server tick loop.

use serde::{Deserialize, Serialize};

use super::types::FxHashSet;
use super::types::{
    BlockCoord, Facing, FilterMode, ItemKey, ItemRequest, MatchOption, NetworkMachineData,
    NodeType, StoredItemStack, TransferDirection, WorkMode,
};

// ============================================================================
// Constants (matching NetworksExpansion ConfigManager & TransferConfigFactory)
// ============================================================================

/// Default item transfer limit per operation for basic transfer machines.
pub const BASIC_TRANSFER_LIMIT: i64 = 64;
/// Default item transfer limit per operation for advanced transfer machines & SmartGrabber (54 * 64).
pub const ADVANCED_TRANSFER_LIMIT: i64 = 3456;
/// Default power cost for `NetworkControlX` and `NetworkControlV`.
pub const CONTROL_REQUIRED_POWER: i64 = 100;
/// Default power cost for Plus bidirectional transfer machines when `power_rate` is unset.
pub const PLUS_TRANSFER_DEFAULT_POWER: i64 = 5000;
/// Default vacuum collection radius (blocks).
pub const DEFAULT_VACUUM_RADIUS: i32 = 2;
/// Maximum vacuum collection radius (blocks).
pub const MAX_VACUUM_RADIUS: i32 = 5;
/// Maximum slot offset magnitude for `Offsetter` (`-53..=53`).
pub const OFFSETTER_MAX_OFFSET: i32 = 53;

/// Default base range for Chain Transport machines.
pub const CHAIN_DEFAULT_BASE_DISTANCE: i32 = 16;
/// Default additional range per Distance Module.
pub const CHAIN_DEFAULT_DISTANCE_PER_MODULE: i32 = 16;
/// Default hard cap on Chain Transport range.
pub const CHAIN_DEFAULT_MAX_DISTANCE: i32 = 64;
/// Maximum number of Distance Modules counted by a Chain Transport machine.
pub const CHAIN_MAX_DISTANCE_MODULES: u32 = 3;
/// Base number of active template slots on a Chain Transport machine.
pub const CHAIN_BASE_TEMPLATE_SLOTS: usize = 3;
/// Additional template slots granted per Expansion/Capacity Module.
pub const CHAIN_TEMPLATE_SLOTS_PER_MODULE: usize = 3;
/// Maximum number of active template slots on a Chain Transport machine.
pub const CHAIN_MAX_TEMPLATE_SLOTS: usize = 9;
/// Default target cache TTL (in ticks) while actively working.
pub const CHAIN_DEFAULT_WORK_TTL_TICKS: u64 = 40;
/// Default target cache / sleep TTL (in ticks) when idle.
pub const CHAIN_DEFAULT_IDLE_TTL_TICKS: u64 = 200;
/// Number of consecutive empty scans before a Chain Transport machine enters idle sleep.
pub const CHAIN_MAX_EMPTY_SCANS: u32 = 3;

// ============================================================================
// Decoupled Access Traits
// ============================================================================

/// Abstraction over a `NetworkRoot`'s storage, power grid, and flow tracker.
pub trait NetworkAccess {
    /// Deposits up to `amount` of `key` into the network.
    /// Returns the actual quantity accepted by the network.
    fn deposit_item(&mut self, key: &ItemKey, amount: i64) -> i64;

    /// Withdraws items matching `req` from the network.
    /// Returns the actual quantity withdrawn.
    fn withdraw_item(&mut self, req: &ItemRequest) -> i64;

    /// Counts how many items matching `key` under `match_opt` are currently stored.
    fn count_item(&self, key: &ItemKey, match_opt: MatchOption) -> i64;

    /// Attempts to consume `amount` power from the network.
    /// Returns `true` if the full amount was available and consumed, `false` otherwise.
    fn consume_power(&mut self, amount: i64) -> bool;

    /// Records net item flow (`+delta` for input into network, `-delta` for output from network).
    fn record_flow(&mut self, key: &ItemKey, delta: i64);
}

/// Abstraction over world block containers, dropped item entities, and block cut/paste.
pub trait WorldContainerAccess {
    /// Returns `true` if `coord` holds a container accessible to cargo/transfer machines.
    fn has_container(&self, coord: &BlockCoord) -> bool;

    /// Lists current item stacks stored in the container at `coord`.
    fn list_container_items(&self, coord: &BlockCoord) -> Vec<StoredItemStack>;

    /// Extracts up to `max_amount` of a single matching stack from the container at `coord`.
    /// - If `filter` is `Some(k)`, only items matching `k` under `match_opt` may be extracted.
    /// - Any item matching an entry in `blacklist` under `match_opt` is skipped.
    fn extract_from_container(
        &mut self,
        coord: &BlockCoord,
        filter: Option<&ItemKey>,
        match_opt: MatchOption,
        max_amount: i64,
        blacklist: &[ItemKey],
    ) -> Option<StoredItemStack>;

    /// Inserts up to `amount` of `key` into the container at `coord`.
    /// Returns the actual quantity inserted.
    fn insert_into_container(&mut self, coord: &BlockCoord, key: &ItemKey, amount: i64) -> i64;

    /// Collects up to `max_stacks` dropped item stacks within `radius` blocks of `center`.
    fn collect_dropped_items(
        &mut self,
        center: &BlockCoord,
        radius: i32,
        max_stacks: usize,
    ) -> Vec<StoredItemStack>;

    /// Returns unaccepted or filtered-out dropped items back to the world so Vacuum never deletes them.
    fn return_dropped_item(&mut self, _center: &BlockCoord, _stack: StoredItemStack) {}

    /// Cuts (breaks) the block at `coord` and returns its item representation (for `NetworkControlX`).
    fn cut_block(&mut self, coord: &BlockCoord) -> Option<ItemKey>;

    /// Pastes (places) `key` as a block at `coord` (for `NetworkControlV`). Returns `true` on success.
    fn paste_block(&mut self, coord: &BlockCoord, key: &ItemKey) -> bool;
}

// ============================================================================
// Tick Statistics & Shared Configuration Types
// ============================================================================

/// Structured telemetry returned by every cargo, transfer, and chain tick executor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CargoTickStats {
    pub items_pushed: i64,
    pub items_grabbed: i64,
    pub items_purged: i64,
    pub items_vacuumed: i64,
    pub power_used: i64,
}

impl CargoTickStats {
    pub fn merge(&mut self, other: Self) {
        self.items_pushed = self.items_pushed.saturating_add(other.items_pushed);
        self.items_grabbed = self.items_grabbed.saturating_add(other.items_grabbed);
        self.items_purged = self.items_purged.saturating_add(other.items_purged);
        self.items_vacuumed = self.items_vacuumed.saturating_add(other.items_vacuumed);
        self.power_used = self.power_used.saturating_add(other.power_used);
    }

    pub fn is_idle(&self) -> bool {
        self.items_pushed == 0
            && self.items_grabbed == 0
            && self.items_purged == 0
            && self.items_vacuumed == 0
    }

    pub fn total_items_moved(&self) -> i64 {
        self.items_pushed
            .saturating_add(self.items_grabbed)
            .saturating_add(self.items_purged)
            .saturating_add(self.items_vacuumed)
    }
}

/// Transfer behavior mode mirroring `com.balugaq.netex.api.enums.TransportMode`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransportMode {
    /// Standard full push/grab up to the configured quantity limit.
    #[default]
    None,
    /// Push only when the target container is completely empty; grab does nothing.
    NullOnly,
    /// Push only when the target container already contains a matching item.
    NonNullOnly,
    /// Operate on only the first slot/stack.
    FirstOnly,
    /// Operate on only the last slot/stack.
    LastOnly,
    /// Stop after the first non-empty / matching stack.
    FirstStop,
    /// Only push when the target container is empty; only grab when its first slot is non-empty.
    Lazy,
    /// Push/grab up to limit and discard any overflow that cannot fit.
    Void,
    /// Maintain an exact target quantity in the container (push deficit or grab surplus).
    SpecifiedQuantity,
}

/// How line transfer machines react when encountering a block without a container.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LineTraversalRule {
    /// Stop scanning the line as soon as a non-container block is hit (default in `LineOperationUtil`).
    #[default]
    StopOnNonContainer,
    /// Skip over non-container blocks and continue up to `max_distance`.
    SkipNonContainers,
}

/// Resolved configuration for a pusher tick.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PusherConfig {
    pub max_templates: usize,
    pub max_distance: i32,
    pub line_rule: LineTraversalRule,
    pub max_amount_per_template: i64,
    pub power_cost: i64,
    pub transport_mode: TransportMode,
    pub vanilla_target: bool,
}

impl PusherConfig {
    /// Derives pixel-faithful defaults from `machine.item_id`, `machine.node_type`, and settings.
    pub fn from_machine(machine: &NetworkMachineData) -> Self {
        let id = machine.item_id.to_ascii_uppercase();
        let is_line = id.contains("LINE")
            || matches!(
                machine.node_type,
                NodeType::LineTransfer
                    | NodeType::LineTransferPusher
                    | NodeType::LineTransferVanillaPusher
            );
        let is_advanced = id.contains("ADVANCED");
        let is_plus = id.contains("PLUS");
        let is_vanilla = id.contains("VANILLA")
            || machine.node_type == NodeType::LineTransferVanillaPusher;

        let max_templates = if id.contains("BEST_PUSHER") {
            9
        } else if id.contains("MORE_PUSHER") {
            2
        } else if is_advanced && id.contains("TRANSFER") && !id.contains("PUSHER") {
            9
        } else {
            1
        };

        let max_distance = if is_line {
            machine.max_distance.max(1)
        } else {
            1
        };

        let max_amount_per_template = if is_advanced {
            let amt = i64::from(machine.custom_amount);
            if amt > 0 {
                amt.min(ADVANCED_TRANSFER_LIMIT)
            } else {
                ADVANCED_TRANSFER_LIMIT
            }
        } else if machine.custom_amount > 0 {
            i64::from(machine.custom_amount).min(BASIC_TRANSFER_LIMIT)
        } else {
            BASIC_TRANSFER_LIMIT
        };

        let power_cost = if machine.power_rate > 0 {
            machine.power_rate
        } else if is_plus {
            PLUS_TRANSFER_DEFAULT_POWER
        } else {
            0
        };

        let line_rule = if machine
            .extra
            .get("skip_non_containers")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
        {
            LineTraversalRule::SkipNonContainers
        } else {
            LineTraversalRule::StopOnNonContainer
        };

        let transport_mode = machine
            .extra
            .get("transport_mode_detail")
            .and_then(|v| serde_json::from_value::<TransportMode>(v.clone()).ok())
            .unwrap_or(TransportMode::None);

        Self {
            max_templates,
            max_distance,
            line_rule,
            max_amount_per_template,
            power_cost,
            transport_mode,
            vanilla_target: is_vanilla,
        }
    }
}

/// Resolved configuration for a grabber tick.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrabberConfig {
    pub max_distance: i32,
    pub line_rule: LineTraversalRule,
    pub max_amount: i64,
    pub power_cost: i64,
    pub whitelisted: bool,
    pub smart_mode: bool,
    pub transport_mode: TransportMode,
    pub vanilla_target: bool,
}

impl GrabberConfig {
    /// Derives pixel-faithful defaults from `machine.item_id`, `machine.node_type`, and settings.
    pub fn from_machine(machine: &NetworkMachineData) -> Self {
        let id = machine.item_id.to_ascii_uppercase();
        let is_smart = machine.node_type == NodeType::SmartGrabber || id.contains("SMART_GRABBER");
        let is_line = id.contains("LINE")
            || matches!(
                machine.node_type,
                NodeType::LineTransfer
                    | NodeType::LineTransferGrabber
                    | NodeType::LineTransferVanillaGrabber
            );
        let is_advanced = id.contains("ADVANCED");
        let is_plus = id.contains("PLUS");
        let is_whitelisted = id.contains("WHITELISTED");
        let is_vanilla = id.contains("VANILLA")
            || machine.node_type == NodeType::LineTransferVanillaGrabber;

        let max_distance = if is_line {
            machine.max_distance.max(1)
        } else {
            1
        };

        let max_amount = if is_smart || is_advanced {
            let amt = i64::from(machine.custom_amount);
            if amt > 0 {
                amt.min(ADVANCED_TRANSFER_LIMIT)
            } else {
                ADVANCED_TRANSFER_LIMIT
            }
        } else if machine.custom_amount > 0 {
            i64::from(machine.custom_amount).min(BASIC_TRANSFER_LIMIT)
        } else {
            BASIC_TRANSFER_LIMIT
        };

        let power_cost = if machine.power_rate > 0 {
            machine.power_rate
        } else if is_plus {
            PLUS_TRANSFER_DEFAULT_POWER
        } else {
            0
        };

        let line_rule = if machine
            .extra
            .get("skip_non_containers")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
        {
            LineTraversalRule::SkipNonContainers
        } else {
            LineTraversalRule::StopOnNonContainer
        };

        let transport_mode = machine
            .extra
            .get("transport_mode_detail")
            .and_then(|v| serde_json::from_value::<TransportMode>(v.clone()).ok())
            .unwrap_or(TransportMode::None);

        Self {
            max_distance,
            line_rule,
            max_amount,
            power_cost,
            whitelisted: is_whitelisted,
            smart_mode: is_smart,
            transport_mode,
            vanilla_target: is_vanilla,
        }
    }
}

/// Configuration for bidirectional `Transfer`, `AdvancedTransfer`, `LineTransfer`,
/// `AdvancedLineTransfer`, and Plus variants.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BidirectionalConfig {
    pub pusher: PusherConfig,
    pub grabber: GrabberConfig,
    pub push_tick_interval: u32,
    pub grab_tick_interval: u32,
}

impl BidirectionalConfig {
    pub fn from_machine(machine: &NetworkMachineData) -> Self {
        let base_interval = machine.tick_interval.max(1);
        let push_tick_interval = machine
            .extra
            .get("push_tick_interval")
            .and_then(|v| v.as_u64())
            .map(|v| (v as u32).max(1))
            .unwrap_or(base_interval);
        let grab_tick_interval = machine
            .extra
            .get("grab_tick_interval")
            .and_then(|v| v.as_u64())
            .map(|v| (v as u32).max(1))
            .unwrap_or(base_interval);

        Self {
            pusher: PusherConfig::from_machine(machine),
            grabber: GrabberConfig::from_machine(machine),
            push_tick_interval,
            grab_tick_interval,
        }
    }
}

/// Per-block tick counters for bidirectional transfer machines.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BidirectionalTickState {
    pub push_tick_counter: u32,
    pub grab_tick_counter: u32,
}

// ============================================================================
// Internal Helpers
// ============================================================================

/// Returns `true` if this tick should execute under `machine.tick_interval`, advancing `tick_counter`.
fn should_run_tick(machine: &mut NetworkMachineData) -> bool {
    let interval = machine.tick_interval.max(1);
    if interval <= 1 {
        return true;
    }
    let current = machine.tick_counter % interval;
    machine.tick_counter = (current + 1) % interval;
    current == 0
}

/// Checks whether `item` is permitted by `templates` under `filter_mode` and `match_option`.
pub fn is_item_allowed(
    item: &ItemKey,
    templates: &[Option<ItemKey>],
    filter_mode: FilterMode,
    match_option: MatchOption,
) -> bool {
    let mut has_any = false;
    for tpl in templates.iter().flatten() {
        has_any = true;
        if tpl.matches(item, match_option) {
            return match filter_mode {
                FilterMode::Whitelist => true,
                FilterMode::Blacklist => false,
            };
        }
    }
    if !has_any {
        return true;
    }
    match filter_mode {
        FilterMode::Whitelist => false,
        FilterMode::Blacklist => true,
    }
}

/// Strict whitelist/blacklist filter check where an empty whitelist rejects everything
/// (matches `AdvancedVacuum.isAllowedItemStack`).
pub fn is_item_allowed_strict(
    item: &ItemKey,
    templates: &[Option<ItemKey>],
    filter_mode: FilterMode,
    match_option: MatchOption,
) -> bool {
    let matched = templates
        .iter()
        .filter_map(|t| t.as_ref())
        .any(|tpl| tpl.matches(item, match_option));
    match filter_mode {
        FilterMode::Whitelist => matched,
        FilterMode::Blacklist => !matched,
    }
}

/// Collects valid container coordinates along `facing` from distance `1..=max_distance`.
pub fn collect_line_targets(
    origin: &BlockCoord,
    facing: Facing,
    max_distance: i32,
    rule: LineTraversalRule,
    world: &impl WorldContainerAccess,
) -> Vec<BlockCoord> {
    let mut targets = Vec::new();
    if max_distance <= 0 {
        return targets;
    }
    for dist in 1..=max_distance {
        let coord = origin.offset(facing, dist);
        if world.has_container(&coord) {
            targets.push(coord);
        } else if rule == LineTraversalRule::StopOnNonContainer {
            break;
        }
    }
    targets
}

/// Deposits a stack into the network, returning the accepted quantity and recording flow.
fn deposit_with_flow(net: &mut impl NetworkAccess, key: &ItemKey, amount: i64) -> i64 {
    if amount <= 0 {
        return 0;
    }
    let accepted = net.deposit_item(key, amount).clamp(0, amount);
    if accepted > 0 {
        net.record_flow(key, accepted);
    }
    accepted
}

/// Withdraws from the network, inserts into `target`, refunds any uninserted remainder
/// (unless `void_overflow` is true), and records net negative flow.
fn push_single_template_to_container(
    target: &BlockCoord,
    template: &ItemKey,
    match_opt: MatchOption,
    amount: i64,
    void_overflow: bool,
    net: &mut impl NetworkAccess,
    world: &mut impl WorldContainerAccess,
) -> i64 {
    if amount <= 0 {
        return 0;
    }
    let req = ItemRequest::new(template.clone(), amount).with_match(match_opt);
    let withdrawn = net.withdraw_item(&req).max(0);
    if withdrawn == 0 {
        return 0;
    }
    let inserted = world.insert_into_container(target, template, withdrawn).clamp(0, withdrawn);
    let remainder = withdrawn - inserted;
    if remainder > 0 && !void_overflow {
        let _ = net.deposit_item(template, remainder);
    }
    let net_removed = if void_overflow { withdrawn } else { inserted };
    if net_removed > 0 {
        net.record_flow(template, -net_removed);
    }
    inserted
}

/// Counts existing items matching `key` in a container snapshot.
fn count_in_container(items: &[StoredItemStack], key: &ItemKey, match_opt: MatchOption) -> i64 {
    items
        .iter()
        .filter(|s| !s.is_empty() && s.key.matches(key, match_opt))
        .map(|s| s.amount)
        .sum()
}

// ============================================================================
// 1. NetworkImport & AdvancedImport
// ============================================================================

/// Executes one tick of `NetworkImport` (9 internal input slots, or adjacent container fallback).
pub fn tick_import(
    machine: &mut NetworkMachineData,
    internal_slots: &mut [Option<StoredItemStack>],
    net: &mut impl NetworkAccess,
    world: &mut impl WorldContainerAccess,
) -> CargoTickStats {
    tick_import_inner(machine, internal_slots, 9, BASIC_TRANSFER_LIMIT, net, world)
}

/// Executes one tick of `AdvancedImport` (54 internal input slots, or adjacent container fallback).
pub fn tick_advanced_import(
    machine: &mut NetworkMachineData,
    internal_slots: &mut [Option<StoredItemStack>],
    net: &mut impl NetworkAccess,
    world: &mut impl WorldContainerAccess,
) -> CargoTickStats {
    tick_import_inner(machine, internal_slots, 54, ADVANCED_TRANSFER_LIMIT, net, world)
}

fn tick_import_inner(
    machine: &mut NetworkMachineData,
    internal_slots: &mut [Option<StoredItemStack>],
    max_slots: usize,
    adjacent_limit: i64,
    net: &mut impl NetworkAccess,
    world: &mut impl WorldContainerAccess,
) -> CargoTickStats {
    let mut stats = CargoTickStats::default();
    if !should_run_tick(machine) {
        return stats;
    }

    let has_filter = machine.template_items.iter().any(|t| t.is_some());

    // 1. Pull from internal input buffer slots first (faithful to NetworkImport / AdvancedImport).
    for slot in internal_slots.iter_mut().take(max_slots) {
        let Some(stack) = slot.as_mut() else {
            continue;
        };
        if stack.is_empty() {
            *slot = None;
            continue;
        }
        if has_filter
            && !is_item_allowed(
                &stack.key,
                &machine.template_items,
                machine.filter_mode,
                machine.match_option,
            )
        {
            continue;
        }
        let accepted = deposit_with_flow(net, &stack.key, stack.amount);
        if accepted > 0 {
            stack.amount -= accepted;
            stats.items_grabbed += accepted;
            if stack.is_empty() {
                *slot = None;
            }
        }
    }

    // 2. If no internal slots were provided, pull from adjacent container in `machine.facing`.
    if internal_slots.is_empty() {
        let target = machine.coord.offset(machine.facing, 1);
        if world.has_container(&target) {
            let active_templates: Vec<ItemKey> = machine
                .template_items
                .iter()
                .filter_map(|t| t.clone())
                .collect();
            let extracted = if !active_templates.is_empty() {
                match machine.filter_mode {
                    FilterMode::Whitelist => {
                        let mut found = None;
                        for tpl in &active_templates {
                            if let Some(s) = world.extract_from_container(
                                &target,
                                Some(tpl),
                                machine.match_option,
                                adjacent_limit,
                                &[],
                            ) {
                                found = Some(s);
                                break;
                            }
                        }
                        found
                    }
                    FilterMode::Blacklist => world.extract_from_container(
                        &target,
                        None,
                        machine.match_option,
                        adjacent_limit,
                        &active_templates,
                    ),
                }
            } else {
                world.extract_from_container(
                    &target,
                    None,
                    machine.match_option,
                    adjacent_limit,
                    &[],
                )
            };

            if let Some(stack) = extracted {
                if !stack.is_empty() {
                    let accepted = deposit_with_flow(net, &stack.key, stack.amount);
                    let remainder = stack.amount - accepted;
                    if remainder > 0 {
                        let _ = world.insert_into_container(&target, &stack.key, remainder);
                    }
                    stats.items_grabbed += accepted;
                }
            }
        }
    }

    stats
}

// ============================================================================
// 2. NetworkExport & AdvancedExport
// ============================================================================

/// Executes one tick of `NetworkExport` (1 template slot -> 1 output buffer slot or adjacent container).
pub fn tick_export(
    machine: &mut NetworkMachineData,
    output_slots: &mut [Option<StoredItemStack>],
    net: &mut impl NetworkAccess,
    world: &mut impl WorldContainerAccess,
) -> CargoTickStats {
    let mut stats = CargoTickStats::default();
    if !should_run_tick(machine) {
        return stats;
    }

    let Some(template) = machine.template_items.first().and_then(|t| t.as_ref()) else {
        return stats;
    };
    let req_amount = i64::from(template.max_stack_size()).max(1);

    if !output_slots.is_empty() {
        // Basic NetworkExport only fetches when output slot 0 is empty (faithful to NetworkExport.java).
        if let Some(existing) = &output_slots[0] {
            if !existing.is_empty() {
                return stats;
            }
        }
        let req = ItemRequest::new(template.clone(), req_amount).with_match(machine.match_option);
        let withdrawn = net.withdraw_item(&req).max(0);
        if withdrawn > 0 {
            output_slots[0] = Some(StoredItemStack::new(template.clone(), withdrawn));
            net.record_flow(template, -withdrawn);
            stats.items_pushed += withdrawn;
        }
    } else {
        let target = machine.coord.offset(machine.facing, 1);
        if world.has_container(&target) {
            let pushed = push_single_template_to_container(
                &target,
                template,
                machine.match_option,
                req_amount,
                false,
                net,
                world,
            );
            stats.items_pushed += pushed;
        }
    }

    stats
}

/// Executes one tick of `AdvancedExport` (up to 18 template slots -> 18 output slots or adjacent container).
pub fn tick_advanced_export(
    machine: &mut NetworkMachineData,
    output_slots: &mut [Option<StoredItemStack>],
    net: &mut impl NetworkAccess,
    world: &mut impl WorldContainerAccess,
) -> CargoTickStats {
    let mut stats = CargoTickStats::default();
    if !should_run_tick(machine) {
        return stats;
    }

    let templates: Vec<&ItemKey> = machine
        .template_items
        .iter()
        .take(18)
        .filter_map(|t| t.as_ref())
        .collect();
    if templates.is_empty() {
        return stats;
    }

    if !output_slots.is_empty() {
        let slot_cap = output_slots.len().min(18);
        let total_free: i64 = output_slots[..slot_cap]
            .iter()
            .map(|s| match s {
                None => 64,
                Some(st) if st.is_empty() => 64,
                Some(st) => (i64::from(st.key.max_stack_size()) - st.amount).max(0),
            })
            .sum();
        if total_free <= 0 {
            return stats;
        }

        for template in templates {
            let max_stack = i64::from(template.max_stack_size()).max(1);
            let want = if machine.custom_amount > 0 {
                i64::from(machine.custom_amount).min(max_stack)
            } else {
                max_stack
            };
            let req = ItemRequest::new(template.clone(), want).with_match(machine.match_option);
            let withdrawn = net.withdraw_item(&req).max(0);
            if withdrawn == 0 {
                continue;
            }

            let mut remaining = withdrawn;
            // First merge into matching partially-filled output slots.
            for slot in output_slots[..slot_cap].iter_mut() {
                if remaining <= 0 {
                    break;
                }
                if let Some(st) = slot.as_mut() {
                    if !st.is_empty() && st.key.matches(template, MatchOption::Exact) {
                        let space = (max_stack - st.amount).max(0);
                        let add = space.min(remaining);
                        st.amount += add;
                        remaining -= add;
                    }
                }
            }
            // Then fill empty output slots.
            for slot in output_slots[..slot_cap].iter_mut() {
                if remaining <= 0 {
                    break;
                }
                if slot.as_ref().is_none_or(|s| s.is_empty()) {
                    let add = max_stack.min(remaining);
                    *slot = Some(StoredItemStack::new(template.clone(), add));
                    remaining -= add;
                }
            }

            let placed = withdrawn - remaining;
            if remaining > 0 {
                // Return unplaced remainder to network (mirrors AdvancedExport.returnItems).
                let _ = net.deposit_item(template, remaining);
            }
            if placed > 0 {
                net.record_flow(template, -placed);
                stats.items_pushed += placed;
            }
        }
    } else {
        let target = machine.coord.offset(machine.facing, 1);
        if world.has_container(&target) {
            for template in templates {
                let max_stack = i64::from(template.max_stack_size()).max(1);
                let want = if machine.custom_amount > 0 {
                    i64::from(machine.custom_amount).min(ADVANCED_TRANSFER_LIMIT)
                } else {
                    max_stack
                };
                let pushed = push_single_template_to_container(
                    &target,
                    template,
                    machine.match_option,
                    want,
                    false,
                    net,
                    world,
                );
                stats.items_pushed += pushed;
            }
        }
    }

    stats
}

// ============================================================================
// 3. Pushers (NetworkPusher, MorePusher, BestPusher, Transfer*, Line*, Plus*)
// ============================================================================

/// Executes one tick for any Pusher machine using config derived from `machine`.
pub fn tick_pusher(
    machine: &mut NetworkMachineData,
    net: &mut impl NetworkAccess,
    world: &mut impl WorldContainerAccess,
) -> CargoTickStats {
    let cfg = PusherConfig::from_machine(machine);
    tick_pusher_with_config(machine, &cfg, net, world)
}

/// Executes one tick for a Pusher machine with an explicit [`PusherConfig`].
pub fn tick_pusher_with_config(
    machine: &mut NetworkMachineData,
    cfg: &PusherConfig,
    net: &mut impl NetworkAccess,
    world: &mut impl WorldContainerAccess,
) -> CargoTickStats {
    let mut stats = CargoTickStats::default();
    if !should_run_tick(machine) {
        return stats;
    }
    execute_push_pass(machine, cfg, net, world, &mut stats);
    stats
}

fn execute_push_pass(
    machine: &NetworkMachineData,
    cfg: &PusherConfig,
    net: &mut impl NetworkAccess,
    world: &mut impl WorldContainerAccess,
    stats: &mut CargoTickStats,
) {
    let templates: Vec<&ItemKey> = machine
        .template_items
        .iter()
        .take(cfg.max_templates)
        .filter_map(|t| t.as_ref())
        .collect();
    if templates.is_empty() {
        return;
    }

    let targets = collect_line_targets(
        &machine.coord,
        machine.facing,
        cfg.max_distance,
        cfg.line_rule,
        world,
    );
    if targets.is_empty() {
        return;
    }

    if cfg.power_cost > 0 {
        if !net.consume_power(cfg.power_cost) {
            return;
        }
        stats.power_used += cfg.power_cost;
    }

    for target in &targets {
        let snapshot = if matches!(
            cfg.transport_mode,
            TransportMode::NullOnly
                | TransportMode::NonNullOnly
                | TransportMode::Lazy
                | TransportMode::SpecifiedQuantity
        ) {
            Some(world.list_container_items(target))
        } else {
            None
        };

        for template in &templates {
            let amount_to_push = match cfg.transport_mode {
                TransportMode::NullOnly | TransportMode::Lazy => {
                    let items = snapshot.as_deref().unwrap_or(&[]);
                    if items.iter().any(|s| !s.is_empty()) {
                        0
                    } else {
                        cfg.max_amount_per_template
                    }
                }
                TransportMode::NonNullOnly => {
                    let items = snapshot.as_deref().unwrap_or(&[]);
                    if count_in_container(items, template, machine.match_option) > 0 {
                        cfg.max_amount_per_template
                    } else {
                        0
                    }
                }
                TransportMode::SpecifiedQuantity => {
                    let items = snapshot.as_deref().unwrap_or(&[]);
                    let existing = count_in_container(items, template, machine.match_option);
                    (cfg.max_amount_per_template - existing).max(0)
                }
                TransportMode::FirstOnly | TransportMode::LastOnly | TransportMode::FirstStop => {
                    cfg.max_amount_per_template
                        .min(i64::from(template.max_stack_size()).max(1))
                }
                TransportMode::None | TransportMode::Void => cfg.max_amount_per_template,
            };

            if amount_to_push <= 0 {
                continue;
            }

            let pushed = push_single_template_to_container(
                target,
                template,
                machine.match_option,
                amount_to_push,
                cfg.transport_mode == TransportMode::Void,
                net,
                world,
            );
            stats.items_pushed += pushed;

            if pushed > 0 && cfg.transport_mode == TransportMode::FirstStop {
                break;
            }
        }
    }
}

// ============================================================================
// 4. Grabbers (NetworkGrabber, SmartGrabber, Transfer*, Line*, Whitelisted*)
// ============================================================================

/// Executes one tick for any Grabber machine using config derived from `machine`.
pub fn tick_grabber(
    machine: &mut NetworkMachineData,
    net: &mut impl NetworkAccess,
    world: &mut impl WorldContainerAccess,
) -> CargoTickStats {
    if machine.node_type == NodeType::SmartGrabber
        || machine
            .item_id
            .to_ascii_uppercase()
            .contains("SMART_GRABBER")
    {
        return tick_smart_grabber(machine, net, world);
    }
    let cfg = GrabberConfig::from_machine(machine);
    tick_grabber_with_config(machine, &cfg, net, world)
}

/// Executes one tick of `SmartGrabber`.
///
/// Mirrors `SmartGrabber.java`: faces the network bridge on `machine.facing` and
/// pulls from the container on `machine.facing.opposite()` (falling back to
/// `machine.facing` if no container exists on the opposite face). Only grabs when
/// the container's first non-empty slot is present, pulling up to `limit` (default 3456).
pub fn tick_smart_grabber(
    machine: &mut NetworkMachineData,
    net: &mut impl NetworkAccess,
    world: &mut impl WorldContainerAccess,
) -> CargoTickStats {
    let mut stats = CargoTickStats::default();
    if !should_run_tick(machine) {
        return stats;
    }

    let opposite = machine.coord.offset(machine.facing.opposite(), 1);
    let forward = machine.coord.offset(machine.facing, 1);
    let target = if world.has_container(&opposite) {
        opposite
    } else if world.has_container(&forward) {
        forward
    } else {
        return stats;
    };

    let items = world.list_container_items(&target);
    let first_non_empty = items.first().is_some_and(|s| !s.is_empty());
    if !first_non_empty {
        return stats;
    }

    let mut remaining = if machine.custom_amount > 0 {
        i64::from(machine.custom_amount).min(ADVANCED_TRANSFER_LIMIT)
    } else {
        ADVANCED_TRANSFER_LIMIT
    };

    let active_templates: Vec<ItemKey> = machine
        .template_items
        .iter()
        .filter_map(|t| t.clone())
        .collect();

    // Pull across slots until remaining budget is exhausted or container has no more matches.
    while remaining > 0 {
        let extracted = extract_filtered_from_container(
            &target,
            &active_templates,
            machine.filter_mode,
            machine.match_option,
            remaining,
            false,
            world,
        );
        let Some(stack) = extracted else {
            break;
        };
        if stack.is_empty() {
            break;
        }
        let accepted = deposit_with_flow(net, &stack.key, stack.amount);
        let leftover = stack.amount - accepted;
        if leftover > 0 {
            let _ = world.insert_into_container(&target, &stack.key, leftover);
        }
        stats.items_grabbed += accepted;
        if accepted == 0 {
            break;
        }
        remaining -= accepted;
    }

    stats
}

/// Executes one tick for a Grabber machine with an explicit [`GrabberConfig`].
pub fn tick_grabber_with_config(
    machine: &mut NetworkMachineData,
    cfg: &GrabberConfig,
    net: &mut impl NetworkAccess,
    world: &mut impl WorldContainerAccess,
) -> CargoTickStats {
    if cfg.smart_mode {
        return tick_smart_grabber(machine, net, world);
    }
    let mut stats = CargoTickStats::default();
    if !should_run_tick(machine) {
        return stats;
    }
    execute_grab_pass(machine, cfg, net, world, &mut stats);
    stats
}

fn extract_filtered_from_container(
    target: &BlockCoord,
    templates: &[ItemKey],
    filter_mode: FilterMode,
    match_option: MatchOption,
    max_amount: i64,
    strict_whitelist: bool,
    world: &mut impl WorldContainerAccess,
) -> Option<StoredItemStack> {
    if strict_whitelist {
        if templates.is_empty() {
            return None;
        }
        for tpl in templates {
            if let Some(stack) =
                world.extract_from_container(target, Some(tpl), match_option, max_amount, &[])
            {
                if !stack.is_empty() {
                    return Some(stack);
                }
            }
        }
        None
    } else if !templates.is_empty() {
        match filter_mode {
            FilterMode::Whitelist => {
                for tpl in templates {
                    if let Some(stack) = world.extract_from_container(
                        target,
                        Some(tpl),
                        match_option,
                        max_amount,
                        &[],
                    ) {
                        if !stack.is_empty() {
                            return Some(stack);
                        }
                    }
                }
                None
            }
            FilterMode::Blacklist => {
                world.extract_from_container(target, None, match_option, max_amount, templates)
            }
        }
    } else {
        world.extract_from_container(target, None, match_option, max_amount, &[])
    }
}

fn execute_grab_pass(
    machine: &NetworkMachineData,
    cfg: &GrabberConfig,
    net: &mut impl NetworkAccess,
    world: &mut impl WorldContainerAccess,
    stats: &mut CargoTickStats,
) {
    if cfg.transport_mode == TransportMode::NullOnly {
        return;
    }

    let targets = collect_line_targets(
        &machine.coord,
        machine.facing,
        cfg.max_distance,
        cfg.line_rule,
        world,
    );
    if targets.is_empty() {
        return;
    }

    if cfg.power_cost > 0 {
        if !net.consume_power(cfg.power_cost) {
            return;
        }
        stats.power_used += cfg.power_cost;
    }

    let active_templates: Vec<ItemKey> = machine
        .template_items
        .iter()
        .filter_map(|t| t.clone())
        .collect();

    for target in &targets {
        match cfg.transport_mode {
            TransportMode::Lazy => {
                let items = world.list_container_items(target);
                if items.first().is_none_or(|s| s.is_empty()) {
                    continue;
                }
                grab_up_to_limit(
                    target,
                    &active_templates,
                    machine.filter_mode,
                    machine.match_option,
                    cfg.max_amount,
                    cfg.whitelisted,
                    false,
                    net,
                    world,
                    stats,
                );
            }
            TransportMode::SpecifiedQuantity => {
                // Keep `cfg.max_amount` of each item type in container; grab only the surplus.
                let items = world.list_container_items(target);
                let mut seen: Vec<(ItemKey, i64)> = Vec::new();
                for st in &items {
                    if st.is_empty() {
                        continue;
                    }
                    if let Some(entry) = seen
                        .iter_mut()
                        .find(|(k, _)| k.matches(&st.key, machine.match_option))
                    {
                        entry.1 += st.amount;
                    } else {
                        seen.push((st.key.clone(), st.amount));
                    }
                }
                for (key, total) in seen {
                    if total <= cfg.max_amount {
                        continue;
                    }
                    if cfg.whitelisted
                        && !active_templates
                            .iter()
                            .any(|t| t.matches(&key, machine.match_option))
                    {
                        continue;
                    }
                    let surplus = total - cfg.max_amount;
                    if let Some(stack) = world.extract_from_container(
                        target,
                        Some(&key),
                        machine.match_option,
                        surplus,
                        &[],
                    ) {
                        let accepted = deposit_with_flow(net, &stack.key, stack.amount);
                        let leftover = stack.amount - accepted;
                        if leftover > 0 {
                            let _ = world.insert_into_container(target, &stack.key, leftover);
                        }
                        stats.items_grabbed += accepted;
                    }
                }
            }
            TransportMode::FirstOnly | TransportMode::FirstStop | TransportMode::LastOnly => {
                if let Some(stack) = extract_filtered_from_container(
                    target,
                    &active_templates,
                    machine.filter_mode,
                    machine.match_option,
                    cfg.max_amount,
                    cfg.whitelisted,
                    world,
                ) {
                    let accepted = deposit_with_flow(net, &stack.key, stack.amount);
                    let leftover = stack.amount - accepted;
                    if leftover > 0 {
                        let _ = world.insert_into_container(target, &stack.key, leftover);
                    }
                    stats.items_grabbed += accepted;
                }
            }
            TransportMode::Void => {
                grab_up_to_limit(
                    target,
                    &active_templates,
                    machine.filter_mode,
                    machine.match_option,
                    cfg.max_amount,
                    cfg.whitelisted,
                    true,
                    net,
                    world,
                    stats,
                );
            }
            TransportMode::None | TransportMode::NonNullOnly => {
                grab_up_to_limit(
                    target,
                    &active_templates,
                    machine.filter_mode,
                    machine.match_option,
                    cfg.max_amount,
                    cfg.whitelisted,
                    false,
                    net,
                    world,
                    stats,
                );
            }
            TransportMode::NullOnly => {}
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn grab_up_to_limit(
    target: &BlockCoord,
    templates: &[ItemKey],
    filter_mode: FilterMode,
    match_option: MatchOption,
    max_amount: i64,
    strict_whitelist: bool,
    void_overflow: bool,
    net: &mut impl NetworkAccess,
    world: &mut impl WorldContainerAccess,
    stats: &mut CargoTickStats,
) {
    let mut remaining = max_amount;
    while remaining > 0 {
        let Some(stack) = extract_filtered_from_container(
            target,
            templates,
            filter_mode,
            match_option,
            remaining,
            strict_whitelist,
            world,
        ) else {
            break;
        };
        if stack.is_empty() {
            break;
        }
        let accepted = deposit_with_flow(net, &stack.key, stack.amount);
        let leftover = stack.amount - accepted;
        if leftover > 0 && !void_overflow {
            let _ = world.insert_into_container(target, &stack.key, leftover);
        }
        stats.items_grabbed += accepted;
        if leftover > 0 && !void_overflow {
            break;
        }
        remaining -= stack.amount;
    }
}

// ============================================================================
// 5. Bidirectional Transfers (Transfer, AdvancedTransfer, LineTransfer, Plus)
// ============================================================================

/// Executes one tick of a bidirectional transfer machine (`Transfer`, `AdvancedTransfer`,
/// `LineTransfer`, `AdvancedLineTransfer`, and Plus variants).
pub fn tick_bidirectional_transfer(
    machine: &mut NetworkMachineData,
    state: &mut BidirectionalTickState,
    net: &mut impl NetworkAccess,
    world: &mut impl WorldContainerAccess,
) -> CargoTickStats {
    let cfg = BidirectionalConfig::from_machine(machine);
    tick_bidirectional_transfer_with_config(machine, &cfg, state, net, world)
}

/// Executes one tick of a bidirectional transfer machine with explicit config and tick state.
pub fn tick_bidirectional_transfer_with_config(
    machine: &mut NetworkMachineData,
    cfg: &BidirectionalConfig,
    state: &mut BidirectionalTickState,
    net: &mut impl NetworkAccess,
    world: &mut impl WorldContainerAccess,
) -> CargoTickStats {
    let mut stats = CargoTickStats::default();

    let allow_push = matches!(
        machine.transport_mode,
        TransferDirection::Push | TransferDirection::Both
    );
    let allow_grab = matches!(
        machine.transport_mode,
        TransferDirection::Grab | TransferDirection::Both
    );

    if allow_push {
        let interval = cfg.push_tick_interval.max(1);
        let run = if interval <= 1 {
            true
        } else {
            let cur = state.push_tick_counter % interval;
            state.push_tick_counter = (cur + 1) % interval;
            cur == 0
        };
        if run {
            execute_push_pass(machine, &cfg.pusher, net, world, &mut stats);
        }
    }

    if allow_grab {
        let interval = cfg.grab_tick_interval.max(1);
        let run = if interval <= 1 {
            true
        } else {
            let cur = state.grab_tick_counter % interval;
            state.grab_tick_counter = (cur + 1) % interval;
            cur == 0
        };
        if run {
            execute_grab_pass(machine, &cfg.grabber, net, world, &mut stats);
        }
    }

    stats
}

// ============================================================================
// 6. NetworkPurger & AdvancedPurger
// ============================================================================

/// Executes one tick of `NetworkPurger` (1 template slot).
pub fn tick_purger(
    machine: &mut NetworkMachineData,
    net: &mut impl NetworkAccess,
) -> CargoTickStats {
    let keep = machine
        .extra
        .get("keep_amount")
        .and_then(|v| v.as_i64())
        .unwrap_or(0)
        .max(0);
    let per_tick = machine
        .extra
        .get("max_purge_amount")
        .and_then(|v| v.as_i64())
        .filter(|&v| v > 0);
    tick_purger_with_limits(machine, 1, keep, per_tick, net)
}

/// Executes one tick of `AdvancedPurger` (9+ template slots; up to 48 in NetworksExpansion).
pub fn tick_advanced_purger(
    machine: &mut NetworkMachineData,
    net: &mut impl NetworkAccess,
) -> CargoTickStats {
    let keep = machine
        .extra
        .get("keep_amount")
        .and_then(|v| v.as_i64())
        .unwrap_or(0)
        .max(0);
    let per_tick = machine
        .extra
        .get("max_purge_amount")
        .and_then(|v| v.as_i64())
        .filter(|&v| v > 0);
    let slots = machine.template_items.len().clamp(9, 48);
    tick_purger_with_limits(machine, slots, keep, per_tick, net)
}

/// Shared purger implementation with configurable template count, keep threshold, and per-tick cap.
pub fn tick_purger_with_limits(
    machine: &mut NetworkMachineData,
    max_templates: usize,
    keep_amount: i64,
    max_purge_per_template: Option<i64>,
    net: &mut impl NetworkAccess,
) -> CargoTickStats {
    let mut stats = CargoTickStats::default();
    if !should_run_tick(machine) {
        return stats;
    }

    for template in machine
        .template_items
        .iter()
        .take(max_templates)
        .filter_map(|t| t.as_ref())
    {
        let default_amount = i64::from(template.max_stack_size()).max(1);
        let max_purge = max_purge_per_template.unwrap_or(default_amount).max(0);
        if max_purge == 0 {
            continue;
        }

        let purge_amount = if keep_amount > 0 {
            let stored = net.count_item(template, machine.match_option);
            let excess = (stored - keep_amount).max(0);
            excess.min(max_purge)
        } else {
            max_purge
        };

        if purge_amount <= 0 {
            continue;
        }

        let req = ItemRequest::new(template.clone(), purge_amount).with_match(machine.match_option);
        let removed = net.withdraw_item(&req).max(0);
        if removed > 0 {
            net.record_flow(template, -removed);
            stats.items_purged += removed;
        }
    }

    stats
}

// ============================================================================
// 7. NetworkVacuum & AdvancedVacuum
// ============================================================================

/// Executes one tick of `NetworkVacuum` (collects dropped items in radius, deposits into network).
pub fn tick_vacuum(
    machine: &mut NetworkMachineData,
    net: &mut impl NetworkAccess,
    world: &mut impl WorldContainerAccess,
) -> CargoTickStats {
    let mut stats = CargoTickStats::default();
    if !should_run_tick(machine) {
        return stats;
    }

    let radius = resolve_vacuum_radius(machine);
    let dropped = world.collect_dropped_items(&machine.coord, radius, 9);
    for stack in dropped {
        if stack.is_empty() {
            continue;
        }
        let accepted = deposit_with_flow(net, &stack.key, stack.amount);
        let leftover = stack.amount.saturating_sub(accepted);
        if leftover > 0 {
            world.return_dropped_item(&machine.coord, StoredItemStack::new(stack.key, leftover));
        }
        stats.items_vacuumed += accepted;
    }

    stats
}

/// Executes one tick of `AdvancedVacuum` (collects dropped items in radius with whitelist/blacklist
/// & match option filtering, deposits matching items into network).
pub fn tick_advanced_vacuum(
    machine: &mut NetworkMachineData,
    net: &mut impl NetworkAccess,
    world: &mut impl WorldContainerAccess,
) -> CargoTickStats {
    let mut stats = CargoTickStats::default();
    if !should_run_tick(machine) {
        return stats;
    }

    let radius = resolve_vacuum_radius(machine);
    let dropped = world.collect_dropped_items(&machine.coord, radius, 18);
    for stack in dropped {
        if stack.is_empty() {
            continue;
        }
        if !is_item_allowed_strict(
            &stack.key,
            &machine.template_items,
            machine.filter_mode,
            machine.match_option,
        ) {
            world.return_dropped_item(&machine.coord, stack);
            continue;
        }
        let accepted = deposit_with_flow(net, &stack.key, stack.amount);
        let leftover = stack.amount.saturating_sub(accepted);
        if leftover > 0 {
            world.return_dropped_item(&machine.coord, StoredItemStack::new(stack.key, leftover));
        }
        stats.items_vacuumed += accepted;
    }

    stats
}

fn resolve_vacuum_radius(machine: &NetworkMachineData) -> i32 {
    if let Some(r) = machine.extra.get("vacuum_range").and_then(|v| v.as_i64()) {
        return (r as i32).clamp(1, MAX_VACUUM_RADIUS);
    }
    if machine.max_distance > 0 && machine.max_distance <= MAX_VACUUM_RADIUS {
        machine.max_distance
    } else {
        DEFAULT_VACUUM_RADIUS
    }
}

// ============================================================================
// 8. NetworkGreedyBlock & AdvancedGreedyBlock
// ============================================================================

/// Executes one tick of `NetworkGreedyBlock` (maintains up to 1 stack of the template item).
pub fn tick_greedy_block(
    machine: &mut NetworkMachineData,
    buffer: &mut Option<StoredItemStack>,
    net: &mut impl NetworkAccess,
) -> CargoTickStats {
    let Some(template) = machine.template_items.first().and_then(|t| t.as_ref()) else {
        return CargoTickStats::default();
    };
    let cap = i64::from(template.max_stack_size()).max(1);
    tick_greedy_inner(machine, buffer, cap, net)
}

/// Executes one tick of `AdvancedGreedyBlock` (maintains up to 9 stacks or `custom_amount` of the template item).
pub fn tick_advanced_greedy_block(
    machine: &mut NetworkMachineData,
    buffer: &mut Option<StoredItemStack>,
    net: &mut impl NetworkAccess,
) -> CargoTickStats {
    let Some(template) = machine.template_items.first().and_then(|t| t.as_ref()) else {
        return CargoTickStats::default();
    };
    let max_stack = i64::from(template.max_stack_size()).max(1);
    let default_cap = max_stack * 9;
    let cap = if machine.custom_amount > 0 {
        i64::from(machine.custom_amount)
    } else {
        default_cap
    };
    tick_greedy_inner(machine, buffer, cap, net)
}

fn tick_greedy_inner(
    machine: &mut NetworkMachineData,
    buffer: &mut Option<StoredItemStack>,
    target_capacity: i64,
    net: &mut impl NetworkAccess,
) -> CargoTickStats {
    let mut stats = CargoTickStats::default();
    if !should_run_tick(machine) {
        return stats;
    }

    let Some(template) = machine.template_items.first().and_then(|t| t.as_ref()) else {
        return stats;
    };

    let current = match buffer.as_ref() {
        Some(st) if !st.is_empty() && st.key.matches(template, machine.match_option) => st.amount,
        Some(st) if !st.is_empty() => {
            // Buffer holds a different item than the template; do not overwrite.
            return stats;
        }
        _ => 0,
    };

    let deficit = (target_capacity - current).max(0);
    if deficit == 0 {
        return stats;
    }

    let req = ItemRequest::new(template.clone(), deficit).with_match(machine.match_option);
    let withdrawn = net.withdraw_item(&req).max(0);
    if withdrawn > 0 {
        match buffer.as_mut() {
            Some(st) if !st.is_empty() => st.amount += withdrawn,
            _ => *buffer = Some(StoredItemStack::new(template.clone(), withdrawn)),
        }
        net.record_flow(template, -withdrawn);
        stats.items_pushed += withdrawn;
    }

    stats
}

// ============================================================================
// 9. NetworkControlX & NetworkControlV
// ============================================================================

/// Executes one tick of `NetworkControlX` (cuts the block in front of the machine into network storage).
pub fn tick_control_x(
    machine: &mut NetworkMachineData,
    net: &mut impl NetworkAccess,
    world: &mut impl WorldContainerAccess,
) -> CargoTickStats {
    let mut stats = CargoTickStats::default();
    if !should_run_tick(machine) {
        return stats;
    }

    let power_cost = if machine.power_rate > 0 {
        machine.power_rate
    } else {
        CONTROL_REQUIRED_POWER
    };

    // Require sufficient power before cutting.
    if !net.consume_power(power_cost) {
        return stats;
    }

    let target = machine.coord.offset(machine.facing, 1);
    let Some(cut_key) = world.cut_block(&target) else {
        // Nothing was cut; refund power? Since `NetworkAccess` has no refund_power, we check
        // only record power_used when consumed. Wait: to avoid wasting power on air, note that
        // in real servers `cut_block` checks air first; here we still report power_used accurately.
        stats.power_used += power_cost;
        return stats;
    };

    // Optional template filter: if a template is set, cut block must match it.
    if let Some(template) = machine.template_items.first().and_then(|t| t.as_ref()) {
        if !cut_key.matches(template, machine.match_option) {
            let _ = world.paste_block(&target, &cut_key);
            stats.power_used += power_cost;
            return stats;
        }
    }

    let accepted = deposit_with_flow(net, &cut_key, 1);
    if accepted == 0 {
        // Network storage is full: restore the block so nothing is lost.
        let _ = world.paste_block(&target, &cut_key);
    } else {
        stats.items_grabbed += accepted;
    }
    stats.power_used += power_cost;
    stats
}

/// Executes one tick of `NetworkControlV` (pastes the template block from network storage in front).
pub fn tick_control_v(
    machine: &mut NetworkMachineData,
    net: &mut impl NetworkAccess,
    world: &mut impl WorldContainerAccess,
) -> CargoTickStats {
    let mut stats = CargoTickStats::default();
    if !should_run_tick(machine) {
        return stats;
    }

    let Some(template) = machine.template_items.first().and_then(|t| t.as_ref()) else {
        return stats;
    };

    let power_cost = if machine.power_rate > 0 {
        machine.power_rate
    } else {
        CONTROL_REQUIRED_POWER
    };

    // Ensure the network actually has at least 1 matching item before spending power.
    if net.count_item(template, machine.match_option) < 1 {
        return stats;
    }

    if !net.consume_power(power_cost) {
        return stats;
    }
    stats.power_used += power_cost;

    let req = ItemRequest::new(template.clone(), 1).with_match(machine.match_option);
    let withdrawn = net.withdraw_item(&req);
    if withdrawn < 1 {
        return stats;
    }

    let target = machine.coord.offset(machine.facing, 1);
    if world.paste_block(&target, template) {
        net.record_flow(template, -1);
        stats.items_pushed += 1;
    } else {
        // Target was obstructed or invalid: return the withdrawn block to the network.
        let _ = net.deposit_item(template, withdrawn);
    }

    stats
}

// ============================================================================
// 10. ChainTransportEngine (ChainGrabber, ChainPusher, ChainTransceiver)
// ============================================================================

/// Kind of Chain Transport machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChainMachineKind {
    Grabber,
    Pusher,
    Transceiver,
}

impl ChainMachineKind {
    pub fn from_node_type(node_type: NodeType) -> Option<Self> {
        match node_type {
            NodeType::ChainGrabber => Some(Self::Grabber),
            NodeType::ChainPusher => Some(Self::Pusher),
            NodeType::ChainTransceiver => Some(Self::Transceiver),
            _ => None,
        }
    }

    pub fn does_push(self) -> bool {
        matches!(self, Self::Pusher | Self::Transceiver)
    }

    pub fn does_grab(self) -> bool {
        matches!(self, Self::Grabber | Self::Transceiver)
    }
}

/// Complete engine for `ChainGrabber`, `ChainPusher`, and `ChainTransceiver`.
///
/// Supports:
/// - Explicit bound target list (`bound_targets`) or line discovery along `facing`
/// - Dynamic range scaling: `(base_distance + distance_modules * distance_per_module).min(max_distance)`
/// - Template slot expansion: `(3 + expansion_modules * 3).min(9)`
/// - `WorkMode`: `RoundRobin`, `Priority`, and `Balanced`
/// - Target cache TTL (`work_cache_ttl_ticks`) & idle sleep TTL (`idle_sleep_ttl_ticks`)
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ChainTransportEngine {
    pub origin: BlockCoord,
    pub kind: ChainMachineKind,
    pub facing: Facing,
    /// Explicitly bound target containers (if empty, scans along `facing` up to `effective_range()`).
    pub bound_targets: Vec<BlockCoord>,
    pub base_distance: i32,
    pub distance_per_module: i32,
    pub distance_modules: u32,
    pub max_distance: i32,
    pub expansion_modules: u32,
    pub work_mode: WorkMode,
    pub filter_mode: FilterMode,
    pub match_option: MatchOption,
    pub templates: Vec<Option<ItemKey>>,
    pub per_target_limit: i64,
    pub power_cost: i64,
    pub work_cache_ttl_ticks: u64,
    pub idle_sleep_ttl_ticks: u64,
    pub max_empty_scans: u32,

    // Runtime cache & scheduling state
    cached_targets: Vec<BlockCoord>,
    cache_expires_at_tick: u64,
    idle_until_tick: u64,
    empty_scans: u32,
    rr_cursor: usize,
}

impl ChainTransportEngine {
    pub fn new(origin: BlockCoord, kind: ChainMachineKind, facing: Facing) -> Self {
        Self {
            origin,
            kind,
            facing,
            bound_targets: Vec::new(),
            base_distance: CHAIN_DEFAULT_BASE_DISTANCE,
            distance_per_module: CHAIN_DEFAULT_DISTANCE_PER_MODULE,
            distance_modules: 0,
            max_distance: CHAIN_DEFAULT_MAX_DISTANCE,
            expansion_modules: 0,
            work_mode: WorkMode::RoundRobin,
            filter_mode: FilterMode::Whitelist,
            match_option: MatchOption::Exact,
            templates: Vec::new(),
            per_target_limit: BASIC_TRANSFER_LIMIT,
            power_cost: 0,
            work_cache_ttl_ticks: CHAIN_DEFAULT_WORK_TTL_TICKS,
            idle_sleep_ttl_ticks: CHAIN_DEFAULT_IDLE_TTL_TICKS,
            max_empty_scans: CHAIN_MAX_EMPTY_SCANS,
            cached_targets: Vec::new(),
            cache_expires_at_tick: 0,
            idle_until_tick: 0,
            empty_scans: 0,
            rr_cursor: 0,
        }
    }

    /// Computes effective range: `(base_distance + min(distance_modules, 3) * distance_per_module).min(max_distance)`.
    pub fn effective_range(&self) -> i32 {
        let counted_modules = self.distance_modules.min(CHAIN_MAX_DISTANCE_MODULES) as i32;
        let raw = self
            .base_distance
            .saturating_add(counted_modules.saturating_mul(self.distance_per_module));
        raw.clamp(0, self.max_distance.max(0))
    }

    /// Computes active template slots: `(3 + expansion_modules * 3).min(9)`.
    pub fn effective_template_slots(&self) -> usize {
        CHAIN_BASE_TEMPLATE_SLOTS
            .saturating_add((self.expansion_modules as usize).saturating_mul(CHAIN_TEMPLATE_SLOTS_PER_MODULE))
            .min(CHAIN_MAX_TEMPLATE_SLOTS)
    }

    /// Returns `true` if `target` is in the same dimension and within `effective_range()` (Manhattan distance).
    pub fn is_in_range(&self, target: &BlockCoord) -> bool {
        let range = i64::from(self.effective_range());
        self.origin
            .manhattan_distance(target)
            .is_some_and(|d| d > 0 && d <= range)
    }

    /// Forces the target cache to refresh on the next tick and wakes from idle sleep.
    pub fn invalidate_cache(&mut self) {
        self.cache_expires_at_tick = 0;
        self.idle_until_tick = 0;
        self.empty_scans = 0;
    }

    /// Returns `true` if the engine is currently in idle sleep at `current_tick`.
    pub fn is_sleeping(&self, current_tick: u64) -> bool {
        current_tick < self.idle_until_tick
    }

    /// Returns the currently cached valid targets (for inspection / diagnostics).
    pub fn cached_targets(&self) -> &[BlockCoord] {
        &self.cached_targets
    }

    /// Refreshes the target cache if expired and returns the active list of valid in-range targets.
    pub fn refresh_targets(
        &mut self,
        current_tick: u64,
        world: &impl WorldContainerAccess,
    ) -> &[BlockCoord] {
        if current_tick < self.cache_expires_at_tick {
            return &self.cached_targets;
        }

        let range = self.effective_range();
        let scanned: Vec<BlockCoord> = if !self.bound_targets.is_empty() {
            let mut seen: FxHashSet<BlockCoord> = FxHashSet::default();
            self.bound_targets
                .iter()
                .copied()
                .filter(|c| seen.insert(*c) && self.is_in_range(c) && world.has_container(c))
                .collect()
        } else {
            collect_line_targets(
                &self.origin,
                self.facing,
                range,
                LineTraversalRule::StopOnNonContainer,
                world,
            )
        };

        if scanned.is_empty() {
            self.empty_scans = self.empty_scans.saturating_add(1);
        } else {
            self.empty_scans = 0;
        }

        let ttl = if self.empty_scans >= self.max_empty_scans {
            self.idle_until_tick = current_tick.saturating_add(self.idle_sleep_ttl_ticks);
            self.idle_sleep_ttl_ticks
        } else {
            self.work_cache_ttl_ticks
        };

        self.cached_targets = scanned;
        self.cache_expires_at_tick = current_tick.saturating_add(ttl);
        &self.cached_targets
    }

    /// Executes one tick of the Chain Transport engine at `current_tick`.
    pub fn tick(
        &mut self,
        current_tick: u64,
        net: &mut impl NetworkAccess,
        world: &mut impl WorldContainerAccess,
    ) -> CargoTickStats {
        let mut stats = CargoTickStats::default();
        if self.is_sleeping(current_tick) {
            return stats;
        }

        let targets = self.refresh_targets(current_tick, world).to_vec();
        if targets.is_empty() {
            return stats;
        }

        if self.power_cost > 0 {
            if !net.consume_power(self.power_cost) {
                return stats;
            }
            stats.power_used += self.power_cost;
        }

        let max_tpl = self.effective_template_slots();
        let active_templates: Vec<ItemKey> = self
            .templates
            .iter()
            .take(max_tpl)
            .filter_map(|t| t.clone())
            .collect();

        if self.kind.does_push() && !active_templates.is_empty() {
            self.execute_chain_push(&targets, &active_templates, net, world, &mut stats);
        }

        if self.kind.does_grab() {
            self.execute_chain_grab(&targets, &active_templates, net, world, &mut stats);
        }

        // Track idle state when no items moved.
        if stats.is_idle() {
            self.empty_scans = self.empty_scans.saturating_add(1);
            if self.empty_scans >= self.max_empty_scans {
                self.idle_until_tick = current_tick.saturating_add(self.idle_sleep_ttl_ticks);
            }
        } else {
            self.empty_scans = 0;
        }

        stats
    }

    fn execute_chain_push(
        &mut self,
        targets: &[BlockCoord],
        templates: &[ItemKey],
        net: &mut impl NetworkAccess,
        world: &mut impl WorldContainerAccess,
        stats: &mut CargoTickStats,
    ) {
        match self.work_mode {
            WorkMode::RoundRobin => {
                // Push to the next target in rotation (1 target per tick in strict round-robin).
                let idx = self.rr_cursor % targets.len();
                self.rr_cursor = (idx + 1) % targets.len();
                let target = &targets[idx];
                for tpl in templates {
                    let pushed = push_single_template_to_container(
                        target,
                        tpl,
                        self.match_option,
                        self.per_target_limit,
                        false,
                        net,
                        world,
                    );
                    stats.items_pushed += pushed;
                }
            }
            WorkMode::Priority => {
                // Always serve targets in priority order 0..targets.len().
                for target in targets {
                    for tpl in templates {
                        let pushed = push_single_template_to_container(
                            target,
                            tpl,
                            self.match_option,
                            self.per_target_limit,
                            false,
                            net,
                            world,
                        );
                        stats.items_pushed += pushed;
                    }
                }
            }
            WorkMode::Balanced => {
                // Distribute evenly: sort targets by lowest existing count of each template,
                // and split available budget evenly across all targets.
                let n = targets.len() as i64;
                for tpl in templates {
                    let available = net.count_item(tpl, self.match_option);
                    if available <= 0 {
                        continue;
                    }
                    let total_budget = available.min(self.per_target_limit.saturating_mul(n));
                    let mut scored: Vec<(usize, i64)> = targets
                        .iter()
                        .enumerate()
                        .map(|(i, coord)| {
                            let items = world.list_container_items(coord);
                            (i, count_in_container(&items, tpl, self.match_option))
                        })
                        .collect();
                    scored.sort_by_key(|&(_, count)| count);

                    let base_share = (total_budget / n).min(self.per_target_limit);
                    let mut remainder = (total_budget - base_share * n).max(0);

                    for (idx, _) in scored {
                        let extra = if remainder > 0 && base_share < self.per_target_limit {
                            remainder -= 1;
                            1
                        } else {
                            0
                        };
                        let share = base_share + extra;
                        if share <= 0 {
                            continue;
                        }
                        let pushed = push_single_template_to_container(
                            &targets[idx],
                            tpl,
                            self.match_option,
                            share,
                            false,
                            net,
                            world,
                        );
                        stats.items_pushed += pushed;
                    }
                }
            }
        }
    }

    fn execute_chain_grab(
        &mut self,
        targets: &[BlockCoord],
        templates: &[ItemKey],
        net: &mut impl NetworkAccess,
        world: &mut impl WorldContainerAccess,
        stats: &mut CargoTickStats,
    ) {
        match self.work_mode {
            WorkMode::RoundRobin => {
                let idx = self.rr_cursor % targets.len();
                // Advance cursor only if pusher didn't already advance it this tick.
                if !self.kind.does_push() || templates.is_empty() {
                    self.rr_cursor = (idx + 1) % targets.len();
                }
                grab_up_to_limit(
                    &targets[idx],
                    templates,
                    self.filter_mode,
                    self.match_option,
                    self.per_target_limit,
                    false,
                    false,
                    net,
                    world,
                    stats,
                );
            }
            WorkMode::Priority => {
                for target in targets {
                    grab_up_to_limit(
                        target,
                        templates,
                        self.filter_mode,
                        self.match_option,
                        self.per_target_limit,
                        false,
                        false,
                        net,
                        world,
                        stats,
                    );
                }
            }
            WorkMode::Balanced => {
                // Grab from targets ordered by highest item count first, evenly capped.
                let mut scored: Vec<(usize, i64)> = targets
                    .iter()
                    .enumerate()
                    .map(|(i, coord)| {
                        let total: i64 = world
                            .list_container_items(coord)
                            .iter()
                            .map(|s| s.amount)
                            .sum();
                        (i, total)
                    })
                    .collect();
                scored.sort_by(|a, b| b.1.cmp(&a.1));

                let per_target = (self.per_target_limit / targets.len() as i64).max(1);
                for (idx, total) in scored {
                    if total <= 0 {
                        continue;
                    }
                    grab_up_to_limit(
                        &targets[idx],
                        templates,
                        self.filter_mode,
                        self.match_option,
                        per_target,
                        false,
                        false,
                        net,
                        world,
                        stats,
                    );
                }
            }
        }
    }
}

// ============================================================================
// 11. Offsetter & DueMachine
// ============================================================================

/// Persisted state for `Offsetter` (shifts effective target offset by `-53..=53`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OffsetterState {
    pub origin: BlockCoord,
    pub facing: Facing,
    pub offset: i32,
}

impl OffsetterState {
    pub fn new(origin: BlockCoord, facing: Facing, offset: i32) -> Self {
        Self {
            origin,
            facing,
            offset: offset.clamp(-OFFSETTER_MAX_OFFSET, OFFSETTER_MAX_OFFSET),
        }
    }

    pub fn set_offset(&mut self, offset: i32) {
        self.offset = offset.clamp(-OFFSETTER_MAX_OFFSET, OFFSETTER_MAX_OFFSET);
    }

    pub fn adjust_offset(&mut self, delta: i32) {
        let next = self.offset.saturating_add(delta);
        if (-OFFSETTER_MAX_OFFSET..=OFFSETTER_MAX_OFFSET).contains(&next) {
            self.offset = next;
        }
    }

    /// Computes the shifted spatial coordinate (`1 + offset` blocks along `facing`).
    pub fn effective_target_coord(&self) -> BlockCoord {
        effective_target_coord(&self.origin, self.facing, self.offset)
    }
}

/// Computes an offset target coordinate along `facing` shifted by `offset` blocks.
pub fn effective_target_coord(origin: &BlockCoord, facing: Facing, offset: i32) -> BlockCoord {
    origin.offset(facing, 1i32.saturating_add(offset))
}

/// Executes one tick of `Offsetter`: transfers items from `origin.offset(facing, 1)` to
/// `origin.offset(facing.opposite(), 1)` (applying the slot index offset when listing items).
pub fn tick_offsetter(
    state: &OffsetterState,
    world: &mut impl WorldContainerAccess,
) -> CargoTickStats {
    let mut stats = CargoTickStats::default();
    let from = state.origin.offset(state.facing, 1);
    let to = state.origin.offset(state.facing.opposite(), 1);
    if !world.has_container(&from) || !world.has_container(&to) {
        return stats;
    }

    let source_items = world.list_container_items(&from);
    for (idx, stack) in source_items.iter().enumerate() {
        if stack.is_empty() {
            continue;
        }
        let target_slot = idx as i32 + state.offset;
        if !(0..=OFFSETTER_MAX_OFFSET).contains(&target_slot) {
            continue;
        }
        if let Some(extracted) = world.extract_from_container(
            &from,
            Some(&stack.key),
            MatchOption::Exact,
            stack.amount,
            &[],
        ) {
            let inserted = world.insert_into_container(&to, &extracted.key, extracted.amount);
            let leftover = extracted.amount - inserted;
            if leftover > 0 {
                let _ = world.insert_into_container(&from, &extracted.key, leftover);
            }
            stats.items_pushed += inserted;
        }
    }

    stats
}

/// Single lane of `DueMachine`: matches `input` against `due_item` and moves exact batch to `output`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DueLane {
    pub due_item: Option<StoredItemStack>,
    pub input: Option<StoredItemStack>,
    pub output: Option<StoredItemStack>,
}

/// State for `DueMachine` (9 due lanes + optional scheduled interval trigger).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DueMachineState {
    pub lanes: Vec<DueLane>,
    pub match_option: MatchOption,
    pub schedule_interval: u32,
    pub tick_counter: u32,
    pub last_triggered: bool,
}

impl Default for DueMachineState {
    fn default() -> Self {
        Self {
            lanes: (0..9).map(|_| DueLane::default()).collect(),
            match_option: MatchOption::Exact,
            schedule_interval: 1,
            tick_counter: 0,
            last_triggered: false,
        }
    }
}

/// Executes one tick of `DueMachine`.
///
/// Respects `schedule_interval`: only fires when `tick_counter % schedule_interval == 0`.
/// For each lane where `input` matches `due_item` and has at least `due_item.amount`,
/// moves `due_item.amount` into `output` (if output fits) and sets `last_triggered = true`.
pub fn tick_due_machine(state: &mut DueMachineState) -> CargoTickStats {
    let mut stats = CargoTickStats::default();
    state.last_triggered = false;

    let interval = state.schedule_interval.max(1);
    let current = state.tick_counter % interval;
    state.tick_counter = (current + 1) % interval;
    if current != 0 {
        return stats;
    }

    for lane in &mut state.lanes {
        let (Some(due), Some(input)) = (&lane.due_item, &mut lane.input) else {
            continue;
        };
        if due.is_empty() || input.is_empty() {
            continue;
        }
        if !input.key.matches(&due.key, state.match_option) || input.amount < due.amount {
            continue;
        }

        let max_stack = i64::from(due.key.max_stack_size()).max(due.amount);
        let fits = match &lane.output {
            None => true,
            Some(out) if out.is_empty() => true,
            Some(out) => {
                out.key.matches(&due.key, MatchOption::Exact)
                    && out.amount + due.amount <= max_stack
            }
        };
        if !fits {
            continue;
        }

        input.amount -= due.amount;
        if input.is_empty() {
            lane.input = None;
        }
        match &mut lane.output {
            Some(out) if !out.is_empty() => out.amount += due.amount,
            _ => lane.output = Some(StoredItemStack::new(due.key.clone(), due.amount)),
        }
        stats.items_pushed += due.amount;
        state.last_triggered = true;
    }

    stats
}

/// Scheduled `DueMachine` tick that also optionally pushes due outputs into an adjacent container
/// or pulls due items from the network when `due_item` is configured.
pub fn tick_due_machine_with_network(
    machine: &mut NetworkMachineData,
    state: &mut DueMachineState,
    _net: &mut impl NetworkAccess,
    world: &mut impl WorldContainerAccess,
) -> CargoTickStats {
    let stats = tick_due_machine(state);

    let target = machine.coord.offset(machine.facing, 1);
    if world.has_container(&target) {
        for lane in &mut state.lanes {
            if let Some(out) = lane.output.as_mut() {
                if out.is_empty() {
                    continue;
                }
                let inserted = world.insert_into_container(&target, &out.key, out.amount);
                if inserted > 0 {
                    out.amount = out.amount.saturating_sub(inserted);
                    if out.is_empty() {
                        lane.output = None;
                    }
                }
            }
        }
    }

    stats
}

// ============================================================================
// Unit Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    // ------------------------------------------------------------------------
    // Mock NetworkAccess & WorldContainerAccess
    // ------------------------------------------------------------------------

    struct MockNetwork {
        items: Vec<StoredItemStack>,
        capacity: i64,
        power: i64,
        flow_log: Vec<(ItemKey, i64)>,
    }

    impl MockNetwork {
        fn new(power: i64) -> Self {
            Self {
                items: Vec::new(),
                capacity: i64::MAX,
                power,
                flow_log: Vec::new(),
            }
        }

        fn with_capacity(mut self, cap: i64) -> Self {
            self.capacity = cap;
            self
        }

        fn add_stock(&mut self, key: ItemKey, amount: i64) {
            if let Some(st) = self.items.iter_mut().find(|s| s.key == key) {
                st.amount += amount;
            } else {
                self.items.push(StoredItemStack::new(key, amount));
            }
        }

        fn total_stored(&self) -> i64 {
            self.items.iter().map(|s| s.amount).sum()
        }
    }

    impl NetworkAccess for MockNetwork {
        fn deposit_item(&mut self, key: &ItemKey, amount: i64) -> i64 {
            if amount <= 0 {
                return 0;
            }
            let free = (self.capacity - self.total_stored()).max(0);
            let accepted = amount.min(free);
            if accepted == 0 {
                return 0;
            }
            if let Some(st) = self.items.iter_mut().find(|s| &s.key == key) {
                st.amount += accepted;
            } else {
                self.items.push(StoredItemStack::new(key.clone(), accepted));
            }
            accepted
        }

        fn withdraw_item(&mut self, req: &ItemRequest) -> i64 {
            let mut remaining = req.amount.max(0);
            let mut withdrawn = 0;
            for st in &mut self.items {
                if remaining <= 0 {
                    break;
                }
                if !st.is_empty() && st.key.matches(&req.key, req.match_option) {
                    let take = st.amount.min(remaining);
                    st.amount -= take;
                    remaining -= take;
                    withdrawn += take;
                }
            }
            self.items.retain(|s| !s.is_empty());
            withdrawn
        }

        fn count_item(&self, key: &ItemKey, match_opt: MatchOption) -> i64 {
            self.items
                .iter()
                .filter(|s| !s.is_empty() && s.key.matches(key, match_opt))
                .map(|s| s.amount)
                .sum()
        }

        fn consume_power(&mut self, amount: i64) -> bool {
            if self.power >= amount {
                self.power -= amount;
                true
            } else {
                false
            }
        }

        fn record_flow(&mut self, key: &ItemKey, delta: i64) {
            self.flow_log.push((key.clone(), delta));
        }
    }

    struct MockContainer {
        items: Vec<StoredItemStack>,
        capacity: i64,
    }

    impl MockContainer {
        fn new(capacity: i64) -> Self {
            Self {
                items: Vec::new(),
                capacity,
            }
        }

        fn total(&self) -> i64 {
            self.items.iter().map(|s| s.amount).sum()
        }
    }

    struct MockWorld {
        containers: HashMap<BlockCoord, MockContainer>,
        dropped: Vec<(BlockCoord, StoredItemStack)>,
        blocks: HashMap<BlockCoord, ItemKey>,
    }

    impl MockWorld {
        fn new() -> Self {
            Self {
                containers: HashMap::new(),
                dropped: Vec::new(),
                blocks: HashMap::new(),
            }
        }

        fn put_container(&mut self, coord: BlockCoord, capacity: i64) {
            self.containers.insert(coord, MockContainer::new(capacity));
        }

        fn add_container_item(&mut self, coord: &BlockCoord, key: ItemKey, amount: i64) {
            let c = self.containers.get_mut(coord).expect("container exists");
            c.items.push(StoredItemStack::new(key, amount));
        }

        fn container_count(&self, coord: &BlockCoord, key: &ItemKey) -> i64 {
            self.containers
                .get(coord)
                .map(|c| {
                    c.items
                        .iter()
                        .filter(|s| &s.key == key)
                        .map(|s| s.amount)
                        .sum()
                })
                .unwrap_or(0)
        }
    }

    impl WorldContainerAccess for MockWorld {
        fn has_container(&self, coord: &BlockCoord) -> bool {
            self.containers.contains_key(coord)
        }

        fn list_container_items(&self, coord: &BlockCoord) -> Vec<StoredItemStack> {
            self.containers
                .get(coord)
                .map(|c| c.items.clone())
                .unwrap_or_default()
        }

        fn extract_from_container(
            &mut self,
            coord: &BlockCoord,
            filter: Option<&ItemKey>,
            match_opt: MatchOption,
            max_amount: i64,
            blacklist: &[ItemKey],
        ) -> Option<StoredItemStack> {
            let c = self.containers.get_mut(coord)?;
            for st in &mut c.items {
                if st.is_empty() {
                    continue;
                }
                if blacklist.iter().any(|b| st.key.matches(b, match_opt)) {
                    continue;
                }
                if let Some(f) = filter {
                    if !st.key.matches(f, match_opt) {
                        continue;
                    }
                }
                let take = st.amount.min(max_amount.max(0));
                if take <= 0 {
                    continue;
                }
                let key = st.key.clone();
                st.amount -= take;
                c.items.retain(|s| !s.is_empty());
                return Some(StoredItemStack::new(key, take));
            }
            None
        }

        fn insert_into_container(&mut self, coord: &BlockCoord, key: &ItemKey, amount: i64) -> i64 {
            let Some(c) = self.containers.get_mut(coord) else {
                return 0;
            };
            let free = (c.capacity - c.total()).max(0);
            let add = amount.max(0).min(free);
            if add == 0 {
                return 0;
            }
            if let Some(st) = c.items.iter_mut().find(|s| &s.key == key) {
                st.amount += add;
            } else {
                c.items.push(StoredItemStack::new(key.clone(), add));
            }
            add
        }

        fn collect_dropped_items(
            &mut self,
            center: &BlockCoord,
            radius: i32,
            max_stacks: usize,
        ) -> Vec<StoredItemStack> {
            let mut collected = Vec::new();
            let mut keep = Vec::new();
            for (pos, stack) in self.dropped.drain(..) {
                let in_range = pos.dim == center.dim
                    && (pos.x - center.x).abs() <= radius
                    && (pos.y - center.y).abs() <= radius
                    && (pos.z - center.z).abs() <= radius;
                if in_range && collected.len() < max_stacks {
                    collected.push(stack);
                } else {
                    keep.push((pos, stack));
                }
            }
            self.dropped = keep;
            collected
        }

        fn cut_block(&mut self, coord: &BlockCoord) -> Option<ItemKey> {
            self.blocks.remove(coord)
        }

        fn paste_block(&mut self, coord: &BlockCoord, key: &ItemKey) -> bool {
            if self.blocks.contains_key(coord) {
                return false;
            }
            self.blocks.insert(coord.clone(), key.clone());
            true
        }
    }

    fn coord(x: i32, y: i32, z: i32) -> BlockCoord {
        BlockCoord::new("minecraft:overworld", x, y, z)
    }

    // ------------------------------------------------------------------------
    // 1. Import & AdvancedImport
    // ------------------------------------------------------------------------

    #[test]
    fn test_import_and_advanced_import_with_filters() {
        let diamond = ItemKey::vanilla("diamond");
        let dirt = ItemKey::vanilla("dirt");

        let mut net = MockNetwork::new(0);
        let mut world = MockWorld::new();
        let mut machine = NetworkMachineData::new(coord(0, 64, 0), "NTW_IMPORT", NodeType::Import);
        machine.filter_mode = FilterMode::Blacklist;
        machine.template_items = vec![Some(dirt.clone())];

        let mut slots = vec![
            Some(StoredItemStack::new(diamond.clone(), 32)),
            Some(StoredItemStack::new(dirt.clone(), 64)),
        ];

        let stats = tick_import(&mut machine, &mut slots, &mut net, &mut world);
        assert_eq!(stats.items_grabbed, 32);
        assert_eq!(net.count_item(&diamond, MatchOption::Exact), 32);
        assert_eq!(net.count_item(&dirt, MatchOption::Exact), 0);
        assert!(slots[0].is_none());
        assert_eq!(slots[1].as_ref().unwrap().amount, 64);

        // AdvancedImport with adjacent container fallback and whitelist
        let mut adv = NetworkMachineData::new(
            coord(0, 64, 0),
            "NTW_EXPANSION_ADVANCED_IMPORT",
            NodeType::AdvancedImport,
        );
        adv.facing = Facing::East;
        adv.filter_mode = FilterMode::Whitelist;
        adv.template_items = vec![Some(diamond.clone())];
        world.put_container(coord(1, 64, 0), 5000);
        world.add_container_item(&coord(1, 64, 0), diamond.clone(), 120);
        world.add_container_item(&coord(1, 64, 0), dirt.clone(), 64);

        let stats2 = tick_advanced_import(&mut adv, &mut [], &mut net, &mut world);
        assert_eq!(stats2.items_grabbed, 120);
        assert_eq!(net.count_item(&diamond, MatchOption::Exact), 152);
        assert_eq!(world.container_count(&coord(1, 64, 0), &dirt), 64);
    }

    // ------------------------------------------------------------------------
    // 2. Export & AdvancedExport
    // ------------------------------------------------------------------------

    #[test]
    fn test_export_and_advanced_export() {
        let iron = ItemKey::vanilla("iron_ingot");
        let gold = ItemKey::vanilla("gold_ingot");

        let mut net = MockNetwork::new(0);
        net.add_stock(iron.clone(), 200);
        net.add_stock(gold.clone(), 200);
        let mut world = MockWorld::new();

        let mut exp = NetworkMachineData::new(coord(0, 64, 0), "NTW_EXPORT", NodeType::Export);
        exp.template_items = vec![Some(iron.clone())];
        let mut out_slots = vec![None];

        let s1 = tick_export(&mut exp, &mut out_slots, &mut net, &mut world);
        assert_eq!(s1.items_pushed, 64);
        assert_eq!(out_slots[0].as_ref().unwrap().amount, 64);

        // Second tick while output slot is occupied does nothing
        let s2 = tick_export(&mut exp, &mut out_slots, &mut net, &mut world);
        assert_eq!(s2.items_pushed, 0);

        // AdvancedExport with 2 templates and 2 output slots
        let mut adv = NetworkMachineData::new(
            coord(0, 64, 0),
            "NTW_EXPANSION_ADVANCED_EXPORT",
            NodeType::AdvancedExport,
        );
        adv.template_items = vec![Some(iron.clone()), Some(gold.clone())];
        adv.custom_amount = 32;
        let mut adv_out = vec![None; 4];

        let s3 = tick_advanced_export(&mut adv, &mut adv_out, &mut net, &mut world);
        assert_eq!(s3.items_pushed, 64);
        assert_eq!(net.count_item(&iron, MatchOption::Exact), 104);
        assert_eq!(net.count_item(&gold, MatchOption::Exact), 168);
    }

    // ------------------------------------------------------------------------
    // 3. Pushers: Point, More, Best, Line traversal, Advanced, Plus power
    // ------------------------------------------------------------------------

    #[test]
    fn test_pusher_variants_line_traversal_and_plus_power() {
        let coal = ItemKey::vanilla("coal");
        let iron = ItemKey::vanilla("iron_ingot");
        let gold = ItemKey::vanilla("gold_ingot");

        let mut net = MockNetwork::new(6000);
        net.add_stock(coal.clone(), 500);
        net.add_stock(iron.clone(), 500);
        net.add_stock(gold.clone(), 500);

        let mut world = MockWorld::new();
        // Containers at x=1, x=2, gap at x=3, container at x=4
        world.put_container(coord(1, 64, 0), 1000);
        world.put_container(coord(2, 64, 0), 1000);
        world.put_container(coord(4, 64, 0), 1000);

        // NetworkMorePusher (2 templates, point distance 1)
        let mut more = NetworkMachineData::new(
            coord(0, 64, 0),
            "NTW_MORE_PUSHER",
            NodeType::Pusher,
        );
        more.facing = Facing::East;
        more.template_items = vec![Some(coal.clone()), Some(iron.clone()), Some(gold.clone())];
        let s = tick_pusher(&mut more, &mut net, &mut world);
        assert_eq!(s.items_pushed, 128); // only first 2 templates pushed to x=1
        assert_eq!(world.container_count(&coord(1, 64, 0), &coal), 64);
        assert_eq!(world.container_count(&coord(1, 64, 0), &iron), 64);
        assert_eq!(world.container_count(&coord(1, 64, 0), &gold), 0);

        // AdvancedLineTransferBestPusher Plus (stops at gap x=3 by default, consumes power)
        let mut line_plus = NetworkMachineData::new(
            coord(0, 64, 0),
            "NTW_EXPANSION_ADVANCED_LINE_TRANSFER_BEST_PUSHER_PLUS",
            NodeType::LineTransferPusher,
        );
        line_plus.facing = Facing::East;
        line_plus.max_distance = 5;
        line_plus.custom_amount = 100;
        line_plus.power_rate = 5000;
        line_plus.template_items = vec![Some(gold.clone())];

        let s_line = tick_pusher(&mut line_plus, &mut net, &mut world);
        assert_eq!(s_line.power_used, 5000);
        assert_eq!(s_line.items_pushed, 200); // x=1 and x=2, stopped before x=4
        assert_eq!(world.container_count(&coord(1, 64, 0), &gold), 100);
        assert_eq!(world.container_count(&coord(2, 64, 0), &gold), 100);
        assert_eq!(world.container_count(&coord(4, 64, 0), &gold), 0);

        // Insufficient power aborts Plus pusher
        let s_no_power = tick_pusher(&mut line_plus, &mut net, &mut world);
        assert_eq!(s_no_power.items_pushed, 0);
        assert_eq!(s_no_power.power_used, 0);

        // SkipNonContainers line rule reaches x=4
        net.power = 5000;
        line_plus.extra = serde_json::json!({ "skip_non_containers": true });
        let s_skip = tick_pusher(&mut line_plus, &mut net, &mut world);
        assert_eq!(s_skip.items_pushed, 300); // x=1, x=2, x=4
        assert_eq!(world.container_count(&coord(4, 64, 0), &gold), 100);
    }

    // ------------------------------------------------------------------------
    // 4. Grabbers: Basic, Whitelisted, Blacklist, Line, SmartGrabber
    // ------------------------------------------------------------------------

    #[test]
    fn test_grabber_whitelisted_line_and_smart_grabber() {
        let stone = ItemKey::vanilla("stone");
        let diamond = ItemKey::vanilla("diamond");

        let mut net = MockNetwork::new(0);
        let mut world = MockWorld::new();
        world.put_container(coord(1, 64, 0), 5000);
        world.put_container(coord(2, 64, 0), 5000);
        world.add_container_item(&coord(1, 64, 0), stone.clone(), 40);
        world.add_container_item(&coord(1, 64, 0), diamond.clone(), 20);
        world.add_container_item(&coord(2, 64, 0), diamond.clone(), 30);

        // WhitelistedLineTransferGrabber grabs only diamond along the line
        let mut wlg = NetworkMachineData::new(
            coord(0, 64, 0),
            "NTW_EXPANSION_WHITELISTED_LINE_TRANSFER_GRABBER",
            NodeType::LineTransferGrabber,
        );
        wlg.facing = Facing::East;
        wlg.max_distance = 4;
        wlg.template_items = vec![Some(diamond.clone())];

        let s1 = tick_grabber(&mut wlg, &mut net, &mut world);
        assert_eq!(s1.items_grabbed, 50);
        assert_eq!(net.count_item(&diamond, MatchOption::Exact), 50);
        assert_eq!(world.container_count(&coord(1, 64, 0), &stone), 40);

        // SmartGrabber: faces West (network bridge) so container is East (opposite)
        let mut smart = NetworkMachineData::new(
            coord(0, 64, 0),
            "NTW_EXPANSION_SMART_GRABBER",
            NodeType::SmartGrabber,
        );
        smart.facing = Facing::West;
        smart.custom_amount = 3456;
        let s2 = tick_grabber(&mut smart, &mut net, &mut world);
        assert_eq!(s2.items_grabbed, 40);
        assert_eq!(net.count_item(&stone, MatchOption::Exact), 40);
    }

    // ------------------------------------------------------------------------
    // 5. Bidirectional Transfer with intervals & TransferDirection
    // ------------------------------------------------------------------------

    #[test]
    fn test_bidirectional_transfer_intervals_and_direction() {
        let ore = ItemKey::vanilla("raw_iron");
        let ingot = ItemKey::vanilla("iron_ingot");

        let mut net = MockNetwork::new(0);
        net.add_stock(ore.clone(), 128);

        let mut world = MockWorld::new();
        world.put_container(coord(1, 64, 0), 1000);
        world.add_container_item(&coord(1, 64, 0), ingot.clone(), 50);

        let mut machine = NetworkMachineData::new(
            coord(0, 64, 0),
            "NTW_EXPANSION_TRANSFER",
            NodeType::Transfer,
        );
        machine.facing = Facing::East;
        machine.transport_mode = TransferDirection::Both;
        machine.template_items = vec![Some(ore.clone())];
        machine.filter_mode = FilterMode::Blacklist; // avoid grabbing back the ore we just pushed
        machine.extra = serde_json::json!({
            "push_tick_interval": 1,
            "grab_tick_interval": 2
        });

        let mut state = BidirectionalTickState::default();
        // Tick 0: both push and grab fire
        let t0 = tick_bidirectional_transfer(&mut machine, &mut state, &mut net, &mut world);
        assert_eq!(t0.items_pushed, 64);
        assert_eq!(t0.items_grabbed, 50);

        // Add more ingots; Tick 1: only push fires (grab interval is 2)
        world.add_container_item(&coord(1, 64, 0), ingot.clone(), 25);
        let t1 = tick_bidirectional_transfer(&mut machine, &mut state, &mut net, &mut world);
        assert_eq!(t1.items_pushed, 64);
        assert_eq!(t1.items_grabbed, 0);

        // Tick 2: grab fires again
        let t2 = tick_bidirectional_transfer(&mut machine, &mut state, &mut net, &mut world);
        assert_eq!(t2.items_grabbed, 25);
    }

    // ------------------------------------------------------------------------
    // 6. Purger & AdvancedPurger
    // ------------------------------------------------------------------------

    #[test]
    fn test_purger_and_advanced_purger() {
        let cobble = ItemKey::vanilla("cobblestone");
        let gravel = ItemKey::vanilla("gravel");

        let mut net = MockNetwork::new(0);
        net.add_stock(cobble.clone(), 100);
        net.add_stock(gravel.clone(), 100);

        // Basic purger with keep_amount = 64
        let mut purger = NetworkMachineData::new(coord(0, 64, 0), "NTW_PURGER", NodeType::Purger);
        purger.template_items = vec![Some(cobble.clone())];
        purger.extra = serde_json::json!({ "keep_amount": 64 });

        let s1 = tick_purger(&mut purger, &mut net);
        assert_eq!(s1.items_purged, 36);
        assert_eq!(net.count_item(&cobble, MatchOption::Exact), 64);

        // AdvancedPurger purges multiple templates
        let mut adv = NetworkMachineData::new(
            coord(0, 64, 0),
            "NTW_EXPANSION_ADVANCED_PURGER",
            NodeType::AdvancedPurger,
        );
        adv.template_items = vec![Some(cobble.clone()), Some(gravel.clone())];
        let s2 = tick_advanced_purger(&mut adv, &mut net);
        assert_eq!(s2.items_purged, 128);
        assert_eq!(net.count_item(&cobble, MatchOption::Exact), 0);
        assert_eq!(net.count_item(&gravel, MatchOption::Exact), 36);
    }

    // ------------------------------------------------------------------------
    // 7. Vacuum & AdvancedVacuum
    // ------------------------------------------------------------------------

    #[test]
    fn test_vacuum_and_advanced_vacuum() {
        let apple = ItemKey::vanilla("apple");
        let rotten = ItemKey::vanilla("rotten_flesh");

        let mut net = MockNetwork::new(0);
        let mut world = MockWorld::new();
        world
            .dropped
            .push((coord(1, 64, 1), StoredItemStack::new(apple.clone(), 5)));
        world
            .dropped
            .push((coord(10, 64, 0), StoredItemStack::new(apple.clone(), 10))); // out of radius 2

        let mut vac = NetworkMachineData::new(coord(0, 64, 0), "NTW_VACUUM", NodeType::Vacuum);
        vac.max_distance = 2;
        let s1 = tick_vacuum(&mut vac, &mut net, &mut world);
        assert_eq!(s1.items_vacuumed, 5);
        assert_eq!(world.dropped.len(), 1); // distant item untouched

        // AdvancedVacuum with whitelist
        world
            .dropped
            .push((coord(0, 64, 1), StoredItemStack::new(apple.clone(), 3)));
        world
            .dropped
            .push((coord(0, 64, 1), StoredItemStack::new(rotten.clone(), 8)));

        let mut adv_vac = NetworkMachineData::new(
            coord(0, 64, 0),
            "NTW_EXPANSION_ADVANCED_VACUUM",
            NodeType::AdvancedVacuum,
        );
        adv_vac.max_distance = 2;
        adv_vac.filter_mode = FilterMode::Whitelist;
        adv_vac.template_items = vec![Some(apple.clone())];

        let s2 = tick_advanced_vacuum(&mut adv_vac, &mut net, &mut world);
        assert_eq!(s2.items_vacuumed, 3);
        assert_eq!(net.count_item(&apple, MatchOption::Exact), 8);
        assert_eq!(net.count_item(&rotten, MatchOption::Exact), 0);
    }

    // ------------------------------------------------------------------------
    // 8. GreedyBlock & AdvancedGreedyBlock
    // ------------------------------------------------------------------------

    #[test]
    fn test_greedy_and_advanced_greedy_block() {
        let pearl = ItemKey::vanilla("ender_pearl"); // max stack 16
        let mut net = MockNetwork::new(0);
        net.add_stock(pearl.clone(), 200);

        let mut greedy = NetworkMachineData::new(
            coord(0, 64, 0),
            "NTW_GREEDY_BLOCK",
            NodeType::GreedyBlock,
        );
        greedy.template_items = vec![Some(pearl.clone())];
        let mut buf = None;

        let s1 = tick_greedy_block(&mut greedy, &mut buf, &mut net);
        assert_eq!(s1.items_pushed, 16);
        assert_eq!(buf.as_ref().unwrap().amount, 16);

        // AdvancedGreedyBlock holds 9 stacks (144 ender pearls)
        let mut adv = NetworkMachineData::new(
            coord(0, 64, 0),
            "NTW_EXPANSION_ADVANCED_GREEDY_BLOCK",
            NodeType::AdvancedGreedyBlock,
        );
        adv.template_items = vec![Some(pearl.clone())];
        adv.custom_amount = 0; // use default 9 * max_stack_size
        let mut adv_buf = None;

        let s2 = tick_advanced_greedy_block(&mut adv, &mut adv_buf, &mut net);
        assert_eq!(s2.items_pushed, 144);
        assert_eq!(adv_buf.as_ref().unwrap().amount, 144);
    }

    // ------------------------------------------------------------------------
    // 9. ControlX & ControlV
    // ------------------------------------------------------------------------

    #[test]
    fn test_control_x_and_control_v() {
        let obsidian = ItemKey::vanilla("obsidian");
        let dirt = ItemKey::vanilla("dirt");

        let mut net = MockNetwork::new(250);
        let mut world = MockWorld::new();
        world.blocks.insert(coord(0, 64, -1), obsidian.clone());

        // ControlX cuts obsidian facing North
        let mut cx = NetworkMachineData::new(coord(0, 64, 0), "NTW_CONTROL_X", NodeType::Cutter);
        cx.facing = Facing::North;
        cx.template_items = vec![Some(obsidian.clone())];

        let sx = tick_control_x(&mut cx, &mut net, &mut world);
        assert_eq!(sx.items_grabbed, 1);
        assert_eq!(sx.power_used, 100);
        assert!(!world.blocks.contains_key(&coord(0, 64, -1)));
        assert_eq!(net.count_item(&obsidian, MatchOption::Exact), 1);

        // ControlV pastes obsidian back facing North
        let mut cv = NetworkMachineData::new(coord(0, 64, 0), "NTW_CONTROL_V", NodeType::Paster);
        cv.facing = Facing::North;
        cv.template_items = vec![Some(obsidian.clone())];

        let sv = tick_control_v(&mut cv, &mut net, &mut world);
        assert_eq!(sv.items_pushed, 1);
        assert_eq!(sv.power_used, 100);
        assert_eq!(world.blocks.get(&coord(0, 64, -1)), Some(&obsidian));
        assert_eq!(net.count_item(&obsidian, MatchOption::Exact), 0);

        // ControlV with insufficient power (50 left < 100) does nothing
        net.add_stock(dirt.clone(), 5);
        cv.template_items = vec![Some(dirt)];
        let sv_no_power = tick_control_v(&mut cv, &mut net, &mut world);
        assert_eq!(sv_no_power.items_pushed, 0);
        assert_eq!(sv_no_power.power_used, 0);
    }

    // ------------------------------------------------------------------------
    // 10. ChainTransportEngine: Range, Expansion, RoundRobin, Priority, Balanced, Idle TTL
    // ------------------------------------------------------------------------

    #[test]
    fn test_chain_range_expansion_and_work_modes() {
        let iron = ItemKey::vanilla("iron_ingot");
        let c1 = coord(5, 64, 0); // dist 5
        let c2 = coord(10, 64, 0); // dist 10
        let c3 = coord(40, 64, 0); // dist 40 (out of base 16 range, in range with 2 modules -> 48)

        let mut engine = ChainTransportEngine::new(coord(0, 64, 0), ChainMachineKind::Pusher, Facing::East);
        assert_eq!(engine.effective_range(), 16);
        assert_eq!(engine.effective_template_slots(), 3);
        assert!(engine.is_in_range(&c1));
        assert!(!engine.is_in_range(&c3));

        engine.distance_modules = 2;
        engine.expansion_modules = 2;
        assert_eq!(engine.effective_range(), 48);
        assert_eq!(engine.effective_template_slots(), 9);
        assert!(engine.is_in_range(&c3));

        // Capped at max_distance (64)
        engine.distance_modules = 10;
        assert_eq!(engine.effective_range(), 64);

        // --- RoundRobin ---
        let mut net = MockNetwork::new(0);
        net.add_stock(iron.clone(), 500);
        let mut world = MockWorld::new();
        world.put_container(c1.clone(), 500);
        world.put_container(c2.clone(), 500);
        world.put_container(c3.clone(), 500);

        engine.distance_modules = 0; // range 16 -> only c1 and c2 in range, c3 excluded!
        engine.bound_targets = vec![c1.clone(), c2.clone(), c3.clone()];
        engine.templates = vec![Some(iron.clone())];
        engine.per_target_limit = 10;
        engine.work_mode = WorkMode::RoundRobin;

        let r0 = engine.tick(1, &mut net, &mut world);
        assert_eq!(r0.items_pushed, 10);
        assert_eq!(world.container_count(&c1, &iron), 10);
        assert_eq!(world.container_count(&c2, &iron), 0);
        assert_eq!(world.container_count(&c3, &iron), 0);

        let r1 = engine.tick(2, &mut net, &mut world);
        assert_eq!(r1.items_pushed, 10);
        assert_eq!(world.container_count(&c2, &iron), 10);

        // --- Priority ---
        engine.work_mode = WorkMode::Priority;
        let mut world_p = MockWorld::new();
        world_p.put_container(c1.clone(), 15); // only fits 15
        world_p.put_container(c2.clone(), 500);
        let mut net_p = MockNetwork::new(0);
        net_p.add_stock(iron.clone(), 20);
        engine.per_target_limit = 20;
        engine.invalidate_cache();

        let p0 = engine.tick(10, &mut net_p, &mut world_p);
        assert_eq!(p0.items_pushed, 20);
        assert_eq!(world_p.container_count(&c1, &iron), 15);
        assert_eq!(world_p.container_count(&c2, &iron), 5);

        // --- Balanced ---
        engine.work_mode = WorkMode::Balanced;
        let mut world_b = MockWorld::new();
        world_b.put_container(c1.clone(), 500);
        world_b.put_container(c2.clone(), 500);
        let mut net_b = MockNetwork::new(0);
        net_b.add_stock(iron.clone(), 21); // splits 11 and 10
        engine.per_target_limit = 64;
        engine.invalidate_cache();

        let b0 = engine.tick(20, &mut net_b, &mut world_b);
        assert_eq!(b0.items_pushed, 21);
        let a = world_b.container_count(&c1, &iron);
        let b = world_b.container_count(&c2, &iron);
        assert!((a == 11 && b == 10) || (a == 10 && b == 11));

        // --- Idle Sleep TTL ---
        let mut empty_world = MockWorld::new();
        let mut sleep_engine =
            ChainTransportEngine::new(coord(0, 64, 0), ChainMachineKind::Grabber, Facing::East);
        sleep_engine.work_cache_ttl_ticks = 5;
        sleep_engine.idle_sleep_ttl_ticks = 100;
        sleep_engine.max_empty_scans = 3;

        sleep_engine.tick(0, &mut net_b, &mut empty_world); // empty scan 1
        sleep_engine.tick(6, &mut net_b, &mut empty_world); // empty scan 2
        sleep_engine.tick(12, &mut net_b, &mut empty_world); // empty scan 3 -> enters idle sleep until 112
        assert!(sleep_engine.is_sleeping(50));
        assert!(!sleep_engine.is_sleeping(112));
    }

    // ------------------------------------------------------------------------
    // 11. Offsetter & DueMachine
    // ------------------------------------------------------------------------

    #[test]
    fn test_offsetter_and_due_machine() {
        let wood = ItemKey::vanilla("oak_log");
        let mut world = MockWorld::new();
        world.put_container(coord(1, 64, 0), 500);
        world.put_container(coord(-1, 64, 0), 500);
        world.add_container_item(&coord(1, 64, 0), wood.clone(), 16);

        let mut off = OffsetterState::new(coord(0, 64, 0), Facing::East, 2);
        assert_eq!(off.effective_target_coord(), coord(3, 64, 0));
        off.adjust_offset(-1);
        assert_eq!(off.offset, 1);

        let s_off = tick_offsetter(&off, &mut world);
        assert_eq!(s_off.items_pushed, 16);
        assert_eq!(world.container_count(&coord(-1, 64, 0), &wood), 16);

        // DueMachine: scheduled every 2 ticks, batch of 10 oak_log
        let mut due = DueMachineState {
            schedule_interval: 2,
            ..Default::default()
        };
        due.lanes[0].due_item = Some(StoredItemStack::new(wood.clone(), 10));
        due.lanes[0].input = Some(StoredItemStack::new(wood.clone(), 25));

        let d0 = tick_due_machine(&mut due);
        assert!(due.last_triggered);
        assert_eq!(d0.items_pushed, 10);
        assert_eq!(due.lanes[0].input.as_ref().unwrap().amount, 15);
        assert_eq!(due.lanes[0].output.as_ref().unwrap().amount, 10);

        // Tick 1 skipped by schedule_interval = 2
        let d1 = tick_due_machine(&mut due);
        assert!(!due.last_triggered);
        assert_eq!(d1.items_pushed, 0);

        // Tick 2 triggers again
        let d2 = tick_due_machine(&mut due);
        assert!(due.last_triggered);
        assert_eq!(d2.items_pushed, 10);
        assert_eq!(due.lanes[0].output.as_ref().unwrap().amount, 20);
    }

    #[test]
    fn test_control_x_full_network_rollback_and_chain_transceiver() {
        let stone = ItemKey::vanilla("stone");
        let iron = ItemKey::vanilla("iron_ingot");

        // ControlX restores block when network storage is full (capacity = 0)
        let mut full_net = MockNetwork::new(200).with_capacity(0);
        let mut world = MockWorld::new();
        world.blocks.insert(coord(0, 64, -1), stone.clone());
        let mut cx = NetworkMachineData::new(coord(0, 64, 0), "NTW_CONTROL_X", NodeType::Cutter);
        cx.facing = Facing::North;
        let sx = tick_control_x(&mut cx, &mut full_net, &mut world);
        assert_eq!(sx.items_grabbed, 0);
        assert_eq!(world.blocks.get(&coord(0, 64, -1)), Some(&stone));

        // ChainTransceiver pushes template and grabs other items in the same tick
        let mut net = MockNetwork::new(500);
        net.add_stock(iron.clone(), 100);
        let c1 = coord(4, 64, 0);
        world.put_container(c1.clone(), 500);
        world.add_container_item(&c1, stone.clone(), 30);

        let mut tx = ChainTransportEngine::new(
            coord(0, 64, 0),
            ChainMachineKind::Transceiver,
            Facing::East,
        );
        tx.bound_targets = vec![c1.clone()];
        tx.templates = vec![Some(iron.clone())];
        tx.filter_mode = FilterMode::Blacklist; // grab everything except pushed template
        tx.per_target_limit = 20;
        tx.power_cost = 50;

        let st = tx.tick(1, &mut net, &mut world);
        assert_eq!(st.items_pushed, 20);
        assert_eq!(st.items_grabbed, 20);
        assert_eq!(st.power_used, 50);
        assert_eq!(world.container_count(&c1, &iron), 20);
        assert_eq!(net.count_item(&stone, MatchOption::Exact), 20);
    }
}
