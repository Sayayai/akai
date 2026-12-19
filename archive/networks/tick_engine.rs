//! Live multi-network tick engine and full SQLite hydrate/flush coordinator for NetworksExpansion.
//!
//! Wires together topology discovery (`topology`), storage (`storage`), cargo/line/chain transport
//! (`cargo`), crafting/assembly (`crafting`), and SQLite persistence (`persistence`).

use std::collections::HashMap;

use super::cargo::{
    BidirectionalTickState, CargoTickStats, ChainMachineKind, ChainTransportEngine, DueMachineState,
    NetworkAccess, OffsetterState, WorldContainerAccess, tick_advanced_export,
    tick_advanced_greedy_block, tick_advanced_import, tick_advanced_purger, tick_advanced_vacuum,
    tick_bidirectional_transfer, tick_control_v, tick_control_x, tick_due_machine_with_network,
    tick_export, tick_grabber, tick_greedy_block, tick_import, tick_offsetter, tick_purger,
    tick_pusher, tick_smart_grabber, tick_vacuum,
};
use super::config::NetworksConfig;
use super::crafting::{
    AssemblyDriveState, AssemblyWorkshopState, AutoCraftOutcome, AutoCrafterState,
    CraftingBlueprint, CraftingNetworkAccess, RecipeRegistry, decode_blueprint,
    tick_assembly_drive, tick_auto_crafter,
};
use super::persistence::{NetworksDatabase, now_epoch_secs};
use super::storage::{
    CellDriveState, CellState, CellTier, DrawerState, EnderChannelState, EnderDriveState,
    QuantumStorageState, StorageRegistry, StorageUnitType,
};
use super::topology::{NetworkGraph, NetworkRoot};
use super::types::{
    AccessMode, BlockCoord, ItemKey, ItemRequest, MatchOption, NetworkMachineData, NodeType,
    StoredItemStack,
};

// ============================================================================
// TickReport & HydrateStats
// ============================================================================

/// Summary telemetry produced by a single [`tick_all_networks`] pass.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TickReport {
    pub controllers_ticked: usize,
    pub cargo_moves: usize,
    pub chain_moves: usize,
    pub crafts_completed: usize,
    pub power_transferred: i64,
    pub flow_records_pruned: usize,
}

/// Counts of records hydrated from SQLite into live runtime state by [`hydrate_runtime_from_db`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HydrateStats {
    pub blocks: usize,
    pub quantums: usize,
    pub drawers: usize,
    pub cells: usize,
    pub cell_drives: usize,
    pub ender_drives: usize,
    pub wireless_links: usize,
}

// ============================================================================
// VirtualWorldInventories (WorldContainerAccess + per-machine runtime buffers)
// ============================================================================

/// In-memory world container, dropped-item, block, and machine-state store implementing
/// [`WorldContainerAccess`] for live server ticks and deterministic multi-tick tests.
#[derive(Clone, Debug, Default)]
pub struct VirtualWorldInventories {
    /// Virtual world containers (chests, barrels, hoppers, etc.) keyed by coordinate.
    pub containers: HashMap<BlockCoord, Vec<StoredItemStack>>,
    /// Dropped item entities in the world: `(coord, stack)`.
    pub dropped_items: Vec<(BlockCoord, StoredItemStack)>,
    /// Placed world blocks available to `NetworkControlX` (cut) and `NetworkControlV` (paste).
    pub world_blocks: HashMap<BlockCoord, ItemKey>,
    /// Optional internal slot buffers for `Import` / `AdvancedImport` / `Export` / `AdvancedExport`.
    pub machine_buffers: HashMap<BlockCoord, Vec<Option<StoredItemStack>>>,
    /// Internal single-item buffer for `GreedyBlock` / `AdvancedGreedyBlock`.
    pub greedy_buffers: HashMap<BlockCoord, Option<StoredItemStack>>,
    /// Per-block bidirectional tick counters for `Transfer` / `LineTransfer`.
    pub bidirectional_states: HashMap<BlockCoord, BidirectionalTickState>,
    /// Per-block `ChainTransportEngine` runtime state for chain machines.
    pub chain_engines: HashMap<BlockCoord, ChainTransportEngine>,
    /// Per-block `AutoCrafterState` for `Crafter` machines.
    pub auto_crafters: HashMap<BlockCoord, AutoCrafterState>,
    /// Per-block `AssemblyDriveState` for `AssemblyDrive` machines.
    pub assembly_drives: HashMap<BlockCoord, AssemblyDriveState>,
    /// Per-block `AssemblyWorkshopState` for `AssemblyWorkshop` machines.
    pub assembly_workshops: HashMap<BlockCoord, AssemblyWorkshopState>,
    /// Per-block `DueMachineState` for `DueMachine` machines.
    pub due_machines: HashMap<BlockCoord, DueMachineState>,
    /// Monotonic tick counter advanced on each [`tick_all_networks`] call.
    pub current_tick: u64,
    /// Round-robin controller cursor used by [`tick_all_networks_budgeted`] for time-slicing.
    pub controller_cursor: usize,
    /// Optional adaptive idle backoff (`1 -> 2 -> 4 -> 8 -> 16 -> 32` ticks) for idle cargo machines.
    pub enable_adaptive_backoff: bool,
    /// Per-machine `(next_allowed_tick, current_interval)` backoff schedule.
    pub machine_backoff: super::types::FxHashMap<BlockCoord, (u64, u64)>,
    /// Event-driven sleep/wakeup watchlist for blocked `AutoCrafter` machines.
    pub crafting_watchlist: super::crafting::CraftingWatchlist,
}

impl VirtualWorldInventories {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_adaptive_backoff(mut self, enabled: bool) -> Self {
        self.enable_adaptive_backoff = enabled;
        self
    }

    pub fn reset_all_backoffs(&mut self) {
        self.machine_backoff.clear();
    }

    #[inline]
    pub fn should_poll_machine(&self, coord: &BlockCoord) -> bool {
        if !self.enable_adaptive_backoff {
            return true;
        }
        match self.machine_backoff.get(coord) {
            Some(&(next_tick, _)) => self.current_tick >= next_tick,
            None => true,
        }
    }

    #[inline]
    pub fn record_machine_activity(&mut self, coord: BlockCoord, items_moved: i64) {
        if !self.enable_adaptive_backoff {
            return;
        }
        if items_moved > 0 {
            self.machine_backoff.remove(&coord);
        } else {
            let entry = self.machine_backoff.entry(coord).or_insert((self.current_tick, 1));
            let next_interval = (entry.1.saturating_mul(2)).min(32);
            *entry = (self.current_tick.saturating_add(next_interval), next_interval);
        }
    }

    pub fn insert_container(&mut self, coord: BlockCoord, items: Vec<StoredItemStack>) {
        self.containers.insert(coord, items);
    }

    pub fn add_dropped_item(&mut self, coord: BlockCoord, stack: StoredItemStack) {
        if !stack.is_empty() {
            self.dropped_items.push((coord, stack));
        }
    }

    pub fn set_world_block(&mut self, coord: BlockCoord, key: ItemKey) {
        self.world_blocks.insert(coord, key);
    }

    pub fn container_count(
        &self,
        coord: &BlockCoord,
        key: &ItemKey,
        match_opt: MatchOption,
    ) -> i64 {
        self.containers
            .get(coord)
            .map(|stacks| {
                stacks
                    .iter()
                    .filter(|s| !s.is_empty() && s.key.matches(key, match_opt))
                    .map(|s| s.amount)
                    .sum()
            })
            .unwrap_or(0)
    }
}

impl WorldContainerAccess for VirtualWorldInventories {
    fn has_container(&self, coord: &BlockCoord) -> bool {
        self.containers.contains_key(coord)
    }

    fn list_container_items(&self, coord: &BlockCoord) -> Vec<StoredItemStack> {
        self.containers.get(coord).cloned().unwrap_or_default()
    }

    fn extract_from_container(
        &mut self,
        coord: &BlockCoord,
        filter: Option<&ItemKey>,
        match_opt: MatchOption,
        max_amount: i64,
        blacklist: &[ItemKey],
    ) -> Option<StoredItemStack> {
        if max_amount <= 0 {
            return None;
        }
        let stacks = self.containers.get_mut(coord)?;
        let mut extracted: Option<StoredItemStack> = None;

        for stack in stacks.iter_mut() {
            if stack.is_empty() {
                continue;
            }
            if let Some(f) = filter {
                if !stack.key.matches(f, match_opt) {
                    continue;
                }
            }
            if blacklist.iter().any(|b| stack.key.matches(b, match_opt)) {
                continue;
            }
            let take = max_amount.min(stack.amount);
            stack.amount -= take;
            extracted = Some(StoredItemStack::new(stack.key.clone(), take));
            break;
        }

        stacks.retain(|s| !s.is_empty());
        extracted
    }

    fn insert_into_container(&mut self, coord: &BlockCoord, key: &ItemKey, amount: i64) -> i64 {
        if amount <= 0 {
            return 0;
        }
        let Some(stacks) = self.containers.get_mut(coord) else {
            return 0;
        };
        if let Some(existing) = stacks
            .iter_mut()
            .find(|s| !s.is_empty() && s.key.matches(key, MatchOption::Exact))
        {
            existing.amount = existing.amount.saturating_add(amount);
        } else {
            stacks.push(StoredItemStack::new(key.clone(), amount));
        }
        amount
    }

    fn collect_dropped_items(
        &mut self,
        center: &BlockCoord,
        radius: i32,
        max_stacks: usize,
    ) -> Vec<StoredItemStack> {
        if max_stacks == 0 || radius < 0 {
            return Vec::new();
        }
        let mut collected = Vec::new();
        let mut remaining = Vec::with_capacity(self.dropped_items.len());
        for (coord, stack) in self.dropped_items.drain(..) {
            let in_range = coord.dim == center.dim
                && (coord.x - center.x).abs() <= radius
                && (coord.y - center.y).abs() <= radius
                && (coord.z - center.z).abs() <= radius;
            if in_range && collected.len() < max_stacks && !stack.is_empty() {
                collected.push(stack);
            } else {
                remaining.push((coord, stack));
            }
        }
        self.dropped_items = remaining;
        collected
    }

    fn cut_block(&mut self, coord: &BlockCoord) -> Option<ItemKey> {
        self.world_blocks.remove(coord)
    }

    fn paste_block(&mut self, coord: &BlockCoord, key: &ItemKey) -> bool {
        if self.world_blocks.contains_key(coord) {
            return false;
        }
        self.world_blocks.insert(coord.clone(), key.clone());
        true
    }
}

// ============================================================================
// Storage Access Collection
// ============================================================================

/// Collects every storage coordinate and its effective [`AccessMode`] reachable from `root`:
/// - `storage_monitors` -> target in `facing` (`machine.access_mode`, defaulting to `ReadWrite`)
/// - `input_only_monitors` -> target in `facing` (`AccessMode::InputOnly`)
/// - `output_only_monitors` -> target in `facing` (`AccessMode::OutputOnly`)
/// - `cells`, `cell_drives`, `ender_drives` -> direct (`AccessMode::ReadWrite`)
/// - `QuantumStorage`, `NetworksDrawer`, and `SimpleStorageChest` blocks registered in `root.nodes`
///   or directly 6-way adjacent to any node in `root.nodes` (without overriding monitor modes).
pub fn collect_storage_access(
    graph: &NetworkGraph,
    root: &NetworkRoot,
) -> Vec<(BlockCoord, AccessMode)> {
    let est = root.storage_monitors.len()
        + root.input_only_monitors.len()
        + root.output_only_monitors.len()
        + root.cells.len()
        + root.cell_drives.len()
        + root.ender_drives.len()
        + root.adjacent_storages.len();
    let mut out: Vec<(BlockCoord, AccessMode)> = Vec::with_capacity(est);
    let mut seen: super::types::FxHashSet<BlockCoord> =
        super::types::FxHashSet::with_capacity_and_hasher(est.max(8), Default::default());

    for coord in &root.storage_monitors {
        if let Some(m) = graph.get_machine(coord) {
            let target = coord.offset(m.facing, 1);
            if seen.insert(target) {
                out.push((target, m.access_mode));
            }
        }
    }

    for coord in &root.input_only_monitors {
        if let Some(m) = graph.get_machine(coord) {
            let target = coord.offset(m.facing, 1);
            if seen.insert(target) {
                out.push((target, AccessMode::InputOnly));
            }
        }
    }

    for coord in &root.output_only_monitors {
        if let Some(m) = graph.get_machine(coord) {
            let target = coord.offset(m.facing, 1);
            if seen.insert(target) {
                out.push((target, AccessMode::OutputOnly));
            }
        }
    }

    for &coord in &root.cells {
        if seen.insert(coord) {
            let mode = graph
                .get_machine(&coord)
                .map(|m| m.access_mode)
                .unwrap_or(AccessMode::ReadWrite);
            out.push((coord, mode));
        }
    }

    for &coord in &root.cell_drives {
        if seen.insert(coord) {
            let mode = graph
                .get_machine(&coord)
                .map(|m| m.access_mode)
                .unwrap_or(AccessMode::ReadWrite);
            out.push((coord, mode));
        }
    }

    for &coord in &root.ender_drives {
        if seen.insert(coord) {
            let mode = graph
                .get_machine(&coord)
                .map(|m| m.access_mode)
                .unwrap_or(AccessMode::ReadWrite);
            out.push((coord, mode));
        }
    }

    // Fast path: pre-indexed & deterministically sorted direct storage blocks from BFS discovery.
    for &coord in &root.adjacent_storages {
        if seen.contains(&coord) {
            continue;
        }
        if let Some(m) = graph.get_machine(&coord) {
            if is_direct_storage_block(m.node_type) && seen.insert(coord) {
                out.push((coord, m.access_mode));
            }
        }
    }

    out
}

fn is_direct_storage_block(node_type: NodeType) -> bool {
    matches!(
        node_type,
        NodeType::QuantumStorage | NodeType::NetworksDrawer | NodeType::SimpleStorageChest
    )
}

// ============================================================================
// Live Network Bridge (NetworkAccess + CraftingNetworkAccess)
// ============================================================================

struct LiveNetworkBridge<'a> {
    controller: BlockCoord,
    graph: &'a mut NetworkGraph,
    storage: &'a mut StorageRegistry,
    storage_access: &'a [(BlockCoord, AccessMode)],
    ban_quantum_in_quantum: bool,
    now_ms: i64,
}

impl<'a> LiveNetworkBridge<'a> {
    fn new(
        controller: BlockCoord,
        graph: &'a mut NetworkGraph,
        storage: &'a mut StorageRegistry,
        storage_access: &'a [(BlockCoord, AccessMode)],
        ban_quantum_in_quantum: bool,
        now_ms: i64,
    ) -> Self {
        Self {
            controller,
            graph,
            storage,
            storage_access,
            ban_quantum_in_quantum,
            now_ms,
        }
    }
}

impl NetworkAccess for LiveNetworkBridge<'_> {
    fn deposit_item(&mut self, key: &ItemKey, amount: i64) -> i64 {
        self.storage.network_deposit(
            self.storage_access,
            key,
            amount,
            self.ban_quantum_in_quantum,
        )
    }

    fn withdraw_item(&mut self, req: &ItemRequest) -> i64 {
        self.storage.network_withdraw(self.storage_access, req)
    }

    fn count_item(&self, key: &ItemKey, match_opt: MatchOption) -> i64 {
        self.storage
            .network_count(self.storage_access, key, match_opt)
    }

    fn consume_power(&mut self, amount: i64) -> bool {
        self.graph.consume_network_power(&self.controller, amount)
    }

    fn record_flow(&mut self, key: &ItemKey, delta: i64) {
        if delta > 0 {
            self.graph
                .flow_tracker
                .record_in(&self.controller, key.clone(), delta, self.now_ms);
        } else if delta < 0 {
            self.graph.flow_tracker.record_out(
                &self.controller,
                key.clone(),
                delta.saturating_neg(),
                self.now_ms,
            );
        }
    }
}

impl CraftingNetworkAccess for LiveNetworkBridge<'_> {
    fn count_item(&self, key: &ItemKey) -> i64 {
        self.storage
            .network_count(self.storage_access, key, MatchOption::Exact)
    }

    fn withdraw_item(&mut self, key: &ItemKey, amount: i64) -> i64 {
        let req = ItemRequest::new(key.clone(), amount);
        let taken = self.storage.network_withdraw(self.storage_access, &req);
        if taken > 0 {
            self.graph
                .flow_tracker
                .record_out(&self.controller, key.clone(), taken, self.now_ms);
        }
        taken
    }

    fn deposit_item(&mut self, stack: StoredItemStack) -> i64 {
        let accepted = self.storage.network_deposit(
            self.storage_access,
            &stack.key,
            stack.amount,
            self.ban_quantum_in_quantum,
        );
        if accepted > 0 {
            self.graph
                .flow_tracker
                .record_in(&self.controller, stack.key, accepted, self.now_ms);
        }
        accepted
    }

    fn consume_power(&mut self, amount: i64) -> bool {
        self.graph.consume_network_power(&self.controller, amount)
    }
}

// ============================================================================
// Live Multi-Network Tick Executor
// ============================================================================

/// Executes one complete tick across every non-conflicting controller in `graph`:
/// 1. Discovers/retrieves `NetworkRoot`; skips controllers with `conflicting_controllers`.
/// 2. Aggregates network power and ticks all `PowerOutlet` and `LinePowerOutlet` blocks.
/// 3. Executes all cargo, line-transfer, purger, vacuum, greedy-block, smart-grabber,
///    cutter/paster, offsetter, and due machines via `super::cargo`.
/// 4. Executes all `ChainGrabber`, `ChainPusher`, and `ChainTransceiver` machines via `super::cargo`.
/// 5. Executes all `AutoCrafter`, `Decoder`, `AssemblyDrive`, and `AssemblyWorkshop` machines
///    via `super::crafting`.
/// 6. Records item inflow/outflow into `graph.flow_tracker` and runs GC with `cfg` thresholds.
pub fn tick_all_networks(
    graph: &mut NetworkGraph,
    storage: &mut StorageRegistry,
    world_invs: &mut VirtualWorldInventories,
    recipes: &RecipeRegistry,
    cfg: &NetworksConfig,
    now_ms: i64,
) -> TickReport {
    tick_all_networks_budgeted(graph, storage, world_invs, recipes, cfg, now_ms, None)
}

/// Runs one tick across all active controllers with optional per-tick time-slicing (`budget`).
/// When `budget` is `Some(dur)` and elapsed time exceeds `dur`, remaining controllers are deferred
/// to the next tick via `world_invs.controller_cursor` to prevent MSPT spikes on mega-servers.
pub fn tick_all_networks_budgeted(
    graph: &mut NetworkGraph,
    storage: &mut StorageRegistry,
    world_invs: &mut VirtualWorldInventories,
    recipes: &RecipeRegistry,
    cfg: &NetworksConfig,
    now_ms: i64,
    budget: Option<std::time::Duration>,
) -> TickReport {
    let start_time = budget.map(|_| std::time::Instant::now());
    let mut report = TickReport::default();
    graph.max_nodes = cfg.max_nodes_per_network;
    world_invs.current_tick = world_invs.current_tick.saturating_add(1);
    let current_tick = world_invs.current_tick;

    let mut controllers = graph.controllers();
    controllers.sort();
    let total_ctrls = controllers.len();
    let start_idx = if total_ctrls > 0 && budget.is_some() {
        world_invs.controller_cursor % total_ctrls
    } else {
        0
    };

    for step in 0..total_ctrls {
        if let (Some(max_dur), Some(t0)) = (budget, start_time) {
            if step > 0 && t0.elapsed() >= max_dur {
                world_invs.controller_cursor = (start_idx + step) % total_ctrls;
                return report;
            }
        }
        let ctrl = controllers[(start_idx + step) % total_ctrls];
        let Some(root) = graph.get_or_discover_root(&ctrl).cloned() else {
            continue;
        };
        if root.has_conflict() {
            continue;
        }
        report.controllers_ticked += 1;

        // 1. Aggregate power & distribute through PowerOutlet + LinePowerOutlet.
        let _ = graph.aggregate_network_power(&ctrl);
        for (_, pushed) in graph.tick_power_outlets(&ctrl) {
            report.power_transferred = report.power_transferred.saturating_add(pushed);
        }

        // 2. Collect storage access endpoints for this network.
        let storage_access = collect_storage_access(graph, &root);

        let epoch_before = storage.storage_epoch;

        // 3. Cargo machines: Imports
        for coord in &root.imports {
            if !world_invs.should_poll_machine(coord) {
                continue;
            }
            let Some(mut machine) = graph.get_machine(coord).cloned() else {
                continue;
            };
            let mut internal_slots = world_invs.machine_buffers.remove(coord);
            let stats = {
                let mut bridge = LiveNetworkBridge::new(
                    ctrl.clone(),
                    graph,
                    storage,
                    &storage_access,
                    cfg.ban_quantum_in_quantum,
                    now_ms,
                );
                let slots_slice: &mut [Option<StoredItemStack>] = internal_slots
                    .as_deref_mut()
                    .unwrap_or(&mut []);
                match machine.node_type {
                    NodeType::AdvancedImport => {
                        tick_advanced_import(&mut machine, slots_slice, &mut bridge, world_invs)
                    }
                    _ => tick_import(&mut machine, slots_slice, &mut bridge, world_invs),
                }
            };
            if let Some(slots) = internal_slots {
                world_invs.machine_buffers.insert(coord.clone(), slots);
            }
            write_back_machine(graph, coord, machine);
            record_cargo_stats(&mut report, stats);
        }

        // 4. Cargo machines: Exports
        for coord in &root.exports {
            let Some(mut machine) = graph.get_machine(coord).cloned() else {
                continue;
            };
            let mut output_slots = world_invs.machine_buffers.remove(coord);
            let stats = {
                let mut bridge = LiveNetworkBridge::new(
                    ctrl.clone(),
                    graph,
                    storage,
                    &storage_access,
                    cfg.ban_quantum_in_quantum,
                    now_ms,
                );
                let slots_slice: &mut [Option<StoredItemStack>] = output_slots
                    .as_deref_mut()
                    .unwrap_or(&mut []);
                match machine.node_type {
                    NodeType::AdvancedExport => {
                        tick_advanced_export(&mut machine, slots_slice, &mut bridge, world_invs)
                    }
                    _ => tick_export(&mut machine, slots_slice, &mut bridge, world_invs),
                }
            };
            if let Some(slots) = output_slots {
                world_invs.machine_buffers.insert(coord.clone(), slots);
            }
            write_back_machine(graph, coord, machine);
            record_cargo_stats(&mut report, stats);
        }

        // 5. Cargo machines: Pushers
        for coord in &root.pushers {
            if !world_invs.should_poll_machine(coord) {
                continue;
            }
            let Some(mut machine) = graph.get_machine(coord).cloned() else {
                continue;
            };
            let stats = {
                let mut bridge = LiveNetworkBridge::new(
                    ctrl.clone(),
                    graph,
                    storage,
                    &storage_access,
                    cfg.ban_quantum_in_quantum,
                    now_ms,
                );
                tick_pusher(&mut machine, &mut bridge, world_invs)
            };
            write_back_machine(graph, coord, machine);
            record_cargo_stats(&mut report, stats);
        }

        // 6. Cargo machines: Grabbers & SmartGrabbers
        for coord in &root.grabbers {
            let Some(mut machine) = graph.get_machine(coord).cloned() else {
                continue;
            };
            let stats = {
                let mut bridge = LiveNetworkBridge::new(
                    ctrl.clone(),
                    graph,
                    storage,
                    &storage_access,
                    cfg.ban_quantum_in_quantum,
                    now_ms,
                );
                if machine.node_type == NodeType::SmartGrabber {
                    tick_smart_grabber(&mut machine, &mut bridge, world_invs)
                } else {
                    tick_grabber(&mut machine, &mut bridge, world_invs)
                }
            };
            write_back_machine(graph, coord, machine);
            record_cargo_stats(&mut report, stats);
        }

        // 7. Cargo machines: Point Transfers (Transfer, TransferPusher, TransferGrabber)
        for coord in &root.transfers {
            let Some(mut machine) = graph.get_machine(coord).cloned() else {
                continue;
            };
            let mut bi_state = world_invs
                .bidirectional_states
                .remove(coord)
                .unwrap_or_default();
            let stats = {
                let mut bridge = LiveNetworkBridge::new(
                    ctrl.clone(),
                    graph,
                    storage,
                    &storage_access,
                    cfg.ban_quantum_in_quantum,
                    now_ms,
                );
                match machine.node_type {
                    NodeType::TransferPusher => tick_pusher(&mut machine, &mut bridge, world_invs),
                    NodeType::TransferGrabber => {
                        tick_grabber(&mut machine, &mut bridge, world_invs)
                    }
                    _ => tick_bidirectional_transfer(
                        &mut machine,
                        &mut bi_state,
                        &mut bridge,
                        world_invs,
                    ),
                }
            };
            if machine.node_type == NodeType::Transfer {
                world_invs
                    .bidirectional_states
                    .insert(coord.clone(), bi_state);
            }
            write_back_machine(graph, coord, machine);
            record_cargo_stats(&mut report, stats);
        }

        // 8. Cargo machines: Line Transfers
        for coord in &root.line_transfers {
            let Some(mut machine) = graph.get_machine(coord).cloned() else {
                continue;
            };
            if machine.max_distance <= 0 {
                machine.max_distance = if machine.item_id.to_ascii_uppercase().contains("PLUS") {
                    cfg.line_transfer_plus_distance
                } else {
                    cfg.line_transfer_default_distance
                };
            }
            let mut bi_state = world_invs
                .bidirectional_states
                .remove(coord)
                .unwrap_or_default();
            let stats = {
                let mut bridge = LiveNetworkBridge::new(
                    ctrl.clone(),
                    graph,
                    storage,
                    &storage_access,
                    cfg.ban_quantum_in_quantum,
                    now_ms,
                );
                match machine.node_type {
                    NodeType::LineTransferPusher | NodeType::LineTransferVanillaPusher => {
                        tick_pusher(&mut machine, &mut bridge, world_invs)
                    }
                    NodeType::LineTransferGrabber | NodeType::LineTransferVanillaGrabber => {
                        tick_grabber(&mut machine, &mut bridge, world_invs)
                    }
                    _ => tick_bidirectional_transfer(
                        &mut machine,
                        &mut bi_state,
                        &mut bridge,
                        world_invs,
                    ),
                }
            };
            if machine.node_type == NodeType::LineTransfer {
                world_invs
                    .bidirectional_states
                    .insert(coord.clone(), bi_state);
            }
            write_back_machine(graph, coord, machine);
            record_cargo_stats(&mut report, stats);
        }

        // 9. Cargo machines: Purgers
        for coord in &root.purgers {
            let Some(mut machine) = graph.get_machine(coord).cloned() else {
                continue;
            };
            let stats = {
                let mut bridge = LiveNetworkBridge::new(
                    ctrl.clone(),
                    graph,
                    storage,
                    &storage_access,
                    cfg.ban_quantum_in_quantum,
                    now_ms,
                );
                match machine.node_type {
                    NodeType::AdvancedPurger => tick_advanced_purger(&mut machine, &mut bridge),
                    _ => tick_purger(&mut machine, &mut bridge),
                }
            };
            write_back_machine(graph, coord, machine);
            record_cargo_stats(&mut report, stats);
        }

        // 10. Cargo machines: Vacuums
        for coord in &root.vacuums {
            let Some(mut machine) = graph.get_machine(coord).cloned() else {
                continue;
            };
            let stats = {
                let mut bridge = LiveNetworkBridge::new(
                    ctrl.clone(),
                    graph,
                    storage,
                    &storage_access,
                    cfg.ban_quantum_in_quantum,
                    now_ms,
                );
                match machine.node_type {
                    NodeType::AdvancedVacuum => {
                        tick_advanced_vacuum(&mut machine, &mut bridge, world_invs)
                    }
                    _ => tick_vacuum(&mut machine, &mut bridge, world_invs),
                }
            };
            write_back_machine(graph, coord, machine);
            record_cargo_stats(&mut report, stats);
        }

        // 11. Cargo machines: Greedy Blocks
        for coord in &root.greedy_blocks {
            let Some(mut machine) = graph.get_machine(coord).cloned() else {
                continue;
            };
            let mut buffer = world_invs.greedy_buffers.remove(coord).flatten();
            let stats = {
                let mut bridge = LiveNetworkBridge::new(
                    ctrl.clone(),
                    graph,
                    storage,
                    &storage_access,
                    cfg.ban_quantum_in_quantum,
                    now_ms,
                );
                match machine.node_type {
                    NodeType::AdvancedGreedyBlock => {
                        tick_advanced_greedy_block(&mut machine, &mut buffer, &mut bridge)
                    }
                    _ => tick_greedy_block(&mut machine, &mut buffer, &mut bridge),
                }
            };
            world_invs.greedy_buffers.insert(coord.clone(), buffer);
            write_back_machine(graph, coord, machine);
            record_cargo_stats(&mut report, stats);
        }

        // 12. Auxiliary cargo nodes pre-indexed in `root.aux_machines`: Cutter, Paster, Offsetter, DueMachine
        let mut aux_nodes: Vec<BlockCoord> = root.aux_machines.clone();
        aux_nodes.sort();
        for coord in &aux_nodes {
            let Some(mut machine) = graph.get_machine(coord).cloned() else {
                continue;
            };
            match machine.node_type {
                NodeType::Cutter => {
                    let stats = {
                        let mut bridge = LiveNetworkBridge::new(
                            ctrl.clone(),
                            graph,
                            storage,
                            &storage_access,
                            cfg.ban_quantum_in_quantum,
                            now_ms,
                        );
                        tick_control_x(&mut machine, &mut bridge, world_invs)
                    };
                    write_back_machine(graph, coord, machine);
                    record_cargo_stats(&mut report, stats);
                }
                NodeType::Paster => {
                    let stats = {
                        let mut bridge = LiveNetworkBridge::new(
                            ctrl.clone(),
                            graph,
                            storage,
                            &storage_access,
                            cfg.ban_quantum_in_quantum,
                            now_ms,
                        );
                        tick_control_v(&mut machine, &mut bridge, world_invs)
                    };
                    write_back_machine(graph, coord, machine);
                    record_cargo_stats(&mut report, stats);
                }
                NodeType::Offsetter => {
                    let offset = machine
                        .extra
                        .get("offset")
                        .and_then(|v| v.as_i64())
                        .unwrap_or(0) as i32;
                    let state = OffsetterState::new(machine.coord.clone(), machine.facing, offset);
                    let stats = tick_offsetter(&state, world_invs);
                    record_cargo_stats(&mut report, stats);
                }
                NodeType::DueMachine => {
                    let mut due_state = world_invs
                        .due_machines
                        .remove(coord)
                        .or_else(|| {
                            machine
                                .extra
                                .get("due_machine")
                                .and_then(|v| serde_json::from_value(v.clone()).ok())
                        })
                        .unwrap_or_default();
                    let stats = {
                        let mut bridge = LiveNetworkBridge::new(
                            ctrl.clone(),
                            graph,
                            storage,
                            &storage_access,
                            cfg.ban_quantum_in_quantum,
                            now_ms,
                        );
                        tick_due_machine_with_network(
                            &mut machine,
                            &mut due_state,
                            &mut bridge,
                            world_invs,
                        )
                    };
                    world_invs.due_machines.insert(coord.clone(), due_state);
                    write_back_machine(graph, coord, machine);
                    record_cargo_stats(&mut report, stats);
                }
                NodeType::NetworkCraftingTable => {}
                _ => {}
            }
        }

        // 13. Chain Transport machines (`ChainGrabber`, `ChainPusher`, `ChainTransceiver`)
        for coord in &root.chain_machines {
            let Some(machine) = graph.get_machine(coord).cloned() else {
                continue;
            };
            let Some(kind) = ChainMachineKind::from_node_type(machine.node_type) else {
                continue;
            };
            let mut engine = world_invs
                .chain_engines
                .remove(coord)
                .unwrap_or_else(|| build_chain_engine(&machine, kind, cfg));
            sync_chain_engine_from_machine(&mut engine, &machine, cfg);
            let stats = {
                let mut bridge = LiveNetworkBridge::new(
                    ctrl.clone(),
                    graph,
                    storage,
                    &storage_access,
                    cfg.ban_quantum_in_quantum,
                    now_ms,
                );
                engine.tick(current_tick, &mut bridge, world_invs)
            };
            world_invs.chain_engines.insert(coord.clone(), engine);
            report.chain_moves = report
                .chain_moves
                .saturating_add(stats.total_items_moved().max(0) as usize);
        }

        // Wake sleeping crafters whenever network storage changed this tick
        if storage.storage_epoch != epoch_before {
            world_invs.crafting_watchlist.wake_all();
        }

        // 14. AutoCrafters (`Crafter`)
        for coord in &root.crafters {
            if world_invs.crafting_watchlist.is_sleeping(coord) {
                continue;
            }
            let Some(machine) = graph.get_machine(coord).cloned() else {
                continue;
            };
            let Some(mut crafter) = world_invs
                .auto_crafters
                .remove(coord)
                .or_else(|| build_auto_crafter_from_machine(&machine, recipes))
            else {
                continue;
            };
            let outcome = {
                let mut bridge = LiveNetworkBridge::new(
                    ctrl.clone(),
                    graph,
                    storage,
                    &storage_access,
                    cfg.ban_quantum_in_quantum,
                    now_ms,
                );
                tick_auto_crafter(&mut crafter, &mut bridge)
            };
            if let AutoCraftOutcome::Crafted { batches, .. } = outcome {
                report.crafts_completed = report
                    .crafts_completed
                    .saturating_add(batches.max(0) as usize);
            }
            world_invs.auto_crafters.insert(coord.clone(), crafter);
        }

        // 15. Blueprint Decoders (`Decoder`)
        for coord in &root.decoders {
            let Some(mut machine) = graph.get_machine(coord).cloned() else {
                continue;
            };
            if let Some(bp_val) = machine.extra.get("blueprint") {
                if let Ok(bp) = serde_json::from_value::<CraftingBlueprint>(bp_val.clone()) {
                    let (inputs, output) = decode_blueprint(&bp);
                    if let Some(obj) = machine.extra.as_object_mut() {
                        if let Ok(in_val) = serde_json::to_value(&inputs) {
                            obj.insert("decoded_inputs".to_string(), in_val);
                        }
                        if let Ok(out_val) = serde_json::to_value(&output) {
                            obj.insert("decoded_output".to_string(), out_val);
                        }
                    }
                    write_back_machine(graph, coord, machine);
                }
            }
        }

        // 16. Assembly Drives (`AssemblyDrive`)
        for coord in &root.assembly_drives {
            let Some(machine) = graph.get_machine(coord).cloned() else {
                continue;
            };
            let Some(mut drive) = world_invs.assembly_drives.remove(coord).or_else(|| {
                machine
                    .extra
                    .get("assembly_drive")
                    .and_then(|v| serde_json::from_value::<AssemblyDriveState>(v.clone()).ok())
            }) else {
                continue;
            };
            drive.batch_fetch = cfg.cellnet.assembly_batch_fetch;
            let round = {
                let mut bridge = LiveNetworkBridge::new(
                    ctrl.clone(),
                    graph,
                    storage,
                    &storage_access,
                    cfg.ban_quantum_in_quantum,
                    now_ms,
                );
                tick_assembly_drive(&mut drive, &mut bridge)
            };
            report.crafts_completed = report
                .crafts_completed
                .saturating_add(round.total_batches_crafted.max(0) as usize);
            world_invs.assembly_drives.insert(coord.clone(), drive);
        }

        // 17. Assembly Workshops (`AssemblyWorkshop`)
        for coord in &root.assembly_workshops {
            let Some(machine) = graph.get_machine(coord).cloned() else {
                continue;
            };
            let Some(mut workshop) = world_invs.assembly_workshops.remove(coord).or_else(|| {
                machine
                    .extra
                    .get("assembly_workshop")
                    .and_then(|v| serde_json::from_value::<AssemblyWorkshopState>(v.clone()).ok())
            }) else {
                continue;
            };
            for d in &mut workshop.drives {
                d.batch_fetch = cfg.cellnet.assembly_batch_fetch;
            }
            let rounds = {
                let mut bridge = LiveNetworkBridge::new(
                    ctrl.clone(),
                    graph,
                    storage,
                    &storage_access,
                    cfg.ban_quantum_in_quantum,
                    now_ms,
                );
                workshop.tick_all_drives(&mut bridge)
            };
            for r in rounds {
                report.crafts_completed = report
                    .crafts_completed
                    .saturating_add(r.total_batches_crafted.max(0) as usize);
            }
            world_invs
                .assembly_workshops
                .insert(coord.clone(), workshop);
        }
    }

    // 18. Garbage-collect expired or over-threshold item flow records.
    report.flow_records_pruned = graph.flow_tracker.gc(
        cfg.record_gc_threshold,
        cfg.record_gc_deadline_ms as i64,
        now_ms,
    );

    report
}

fn write_back_machine(graph: &mut NetworkGraph, coord: &BlockCoord, machine: NetworkMachineData) {
    if let Some(slot) = graph.get_machine_mut(coord) {
        *slot = machine;
    }
}

fn record_cargo_stats(report: &mut TickReport, stats: CargoTickStats) {
    report.cargo_moves = report
        .cargo_moves
        .saturating_add(stats.total_items_moved().max(0) as usize);
}

fn build_chain_engine(
    machine: &NetworkMachineData,
    kind: ChainMachineKind,
    cfg: &NetworksConfig,
) -> ChainTransportEngine {
    let mut engine = ChainTransportEngine::new(machine.coord.clone(), kind, machine.facing);
    engine.base_distance = cfg.chain.base_distance;
    engine.distance_per_module = cfg.chain.distance_per_module;
    engine.max_distance = if machine.max_distance > 0 {
        machine.max_distance.min(cfg.chain.max_distance)
    } else {
        cfg.chain.max_distance
    };
    engine.work_cache_ttl_ticks = cfg.chain.cache_ttl_ticks;
    engine.idle_sleep_ttl_ticks = cfg.chain.idle_ttl_ticks;
    engine.work_mode = machine.work_mode;
    engine.filter_mode = machine.filter_mode;
    engine.match_option = machine.match_option;
    engine.templates = machine.template_items.clone();
    if machine.custom_amount > 0 {
        engine.per_target_limit = i64::from(machine.custom_amount);
    }
    engine.power_cost = machine.power_rate.max(0);

    if let Some(targets) = machine
        .extra
        .get("bound_targets")
        .and_then(|v| serde_json::from_value::<Vec<BlockCoord>>(v.clone()).ok())
    {
        engine.bound_targets = targets;
    }
    if let Some(dm) = machine
        .extra
        .get("distance_modules")
        .and_then(|v| v.as_u64())
    {
        engine.distance_modules = dm as u32;
    }
    if let Some(em) = machine
        .extra
        .get("expansion_modules")
        .and_then(|v| v.as_u64())
    {
        engine.expansion_modules = em as u32;
    }

    engine
}

fn sync_chain_engine_from_machine(
    engine: &mut ChainTransportEngine,
    machine: &NetworkMachineData,
    cfg: &NetworksConfig,
) {
    let mut needs_invalidate = false;
    if engine.facing != machine.facing {
        engine.facing = machine.facing;
        needs_invalidate = true;
    }
    let next_max_distance = if machine.max_distance > 0 {
        machine.max_distance.min(cfg.chain.max_distance)
    } else {
        cfg.chain.max_distance
    };
    if engine.max_distance != next_max_distance {
        engine.max_distance = next_max_distance;
        needs_invalidate = true;
    }
    engine.work_mode = machine.work_mode;
    engine.filter_mode = machine.filter_mode;
    engine.match_option = machine.match_option;
    engine.templates = machine.template_items.clone();
    if machine.custom_amount > 0 {
        engine.per_target_limit = i64::from(machine.custom_amount);
    }
    engine.power_cost = machine.power_rate.max(0);

    let targets = machine
        .extra
        .get("bound_targets")
        .and_then(|v| serde_json::from_value::<Vec<BlockCoord>>(v.clone()).ok())
        .unwrap_or_default();
    if engine.bound_targets != targets {
        engine.bound_targets = targets;
        needs_invalidate = true;
    }

    if let Some(dm) = machine
        .extra
        .get("distance_modules")
        .and_then(|v| v.as_u64())
    {
        if engine.distance_modules != dm as u32 {
            engine.distance_modules = dm as u32;
            needs_invalidate = true;
        }
    }
    if let Some(em) = machine
        .extra
        .get("expansion_modules")
        .and_then(|v| v.as_u64())
    {
        if engine.expansion_modules != em as u32 {
            engine.expansion_modules = em as u32;
            needs_invalidate = true;
        }
    }

    if needs_invalidate {
        engine.invalidate_cache();
    }
}

fn build_auto_crafter_from_machine(
    machine: &NetworkMachineData,
    recipes: &RecipeRegistry,
) -> Option<AutoCrafterState> {
    if let Some(val) = machine.extra.get("auto_crafter") {
        if let Ok(state) = serde_json::from_value::<AutoCrafterState>(val.clone()) {
            return Some(state);
        }
    }

    let bp = if let Some(bp_val) = machine.extra.get("blueprint") {
        serde_json::from_value::<CraftingBlueprint>(bp_val.clone()).ok()
    } else if let Some(recipe_id) = machine.extra.get("recipe_id").and_then(|v| v.as_str()) {
        recipes.get_recipe(recipe_id).map(|r| CraftingBlueprint {
            blueprint_id: format!("bp:{}", r.id),
            craft_type: r.craft_type,
            inputs: r.inputs.clone(),
            output: r.output.clone(),
        })
    } else {
        None
    }?;

    let is_advanced = machine.item_id.to_ascii_uppercase().contains("ADVANCED");
    let withhold = machine
        .extra
        .get("withhold_mode")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let charge = machine.power_rate.max(0);
    let mut state = if is_advanced {
        let stack_count = machine
            .extra
            .get("blueprint_stack_count")
            .and_then(|v| v.as_i64())
            .unwrap_or(1);
        let limit = i64::from(machine.custom_amount).max(1);
        AutoCrafterState::advanced(charge, withhold, stack_count, limit)
    } else {
        AutoCrafterState::basic(charge, withhold)
    };
    state.blueprint = Some(bp);
    Some(state)
}

// ============================================================================
// Complete SQLite Hydrate & Flush (All 7 Runtime Tables + Ender Channels)
// ============================================================================

#[allow(dead_code)]
fn cell_tier_to_i32(tier: CellTier) -> i32 {
    CellTier::ALL
        .iter()
        .position(|&t| t == tier)
        .map(|i| (i + 1) as i32)
        .unwrap_or(1)
}

fn cell_tier_from_i32(raw: i32) -> CellTier {
    let idx = (raw.clamp(1, CellTier::ALL.len() as i32) - 1) as usize;
    CellTier::ALL[idx]
}

#[allow(dead_code)]
fn encode_whitelist_uuids(uuids: &[String]) -> Vec<ItemKey> {
    uuids
        .iter()
        .map(|u| ItemKey::custom("minecraft:player_head", u.clone(), None))
        .collect()
}

fn decode_whitelist_uuids(keys: Vec<ItemKey>) -> Vec<String> {
    keys.into_iter()
        .map(|k| k.custom_item_id.unwrap_or(k.item_id).to_string())
        .collect()
}

/// Loads ALL persisted runtime tables (`blocks`, `wireless_links`, `quantum`, `drawers`, `cells`,
/// `cell_drives`, `ender_drives`, plus `ender_channels`) from SQLite into `graph` and `storage`.
pub fn hydrate_runtime_from_db(
    db: &NetworksDatabase,
    graph: &mut NetworkGraph,
    storage: &mut StorageRegistry,
) -> Result<HydrateStats, String> {
    let mut stats = HydrateStats::default();

    // 1. Blocks (`ne_blocks`)
    let blocks = db.load_all_blocks()?;
    for machine in blocks {
        graph.place_machine(machine);
        stats.blocks += 1;
    }

    // 2. Wireless links (`ne_wireless_links`)
    let links = db.load_all_wireless_links()?;
    for (tx, rx) in links {
        graph.set_wireless_link(tx, rx);
        stats.wireless_links += 1;
    }

    // 3. Quantum storages (`ne_quantum_storage`)
    let quantums = db.load_all_quantum()?;
    for rec in quantums {
        let mut qs = QuantumStorageState::new(rec.limit_amount, rec.supports_custom_max);
        qs.item = rec.item_key;
        qs.amount = rec.amount;
        qs.void_excess = rec.void_excess;
        qs.locked = rec.locked;
        storage.quantum_storages.insert(rec.coord, qs);
        stats.quantums += 1;
    }

    // 4. Drawers (`ne_drawers`)
    let drawers = db.load_all_drawers()?;
    for rec in drawers {
        let unit_type = StorageUnitType::from_tier(rec.tier.clamp(1, 13) as u8)
            .unwrap_or(StorageUnitType::Tiny);
        let slots: Vec<StoredItemStack> = rec.slots.into_iter().flatten().collect();
        storage.drawers.insert(
            rec.coord,
            DrawerState {
                unit_type,
                slots,
                void_excess: rec.void_excess,
                locked: rec.locked,
            },
        );
        stats.drawers += 1;
    }

    // 5. Storage cells (`ne_cells`)
    let cells = db.load_all_cells()?;
    for rec in cells {
        let tier = cell_tier_from_i32(rec.tier);
        let state = CellState {
            cell_uuid: rec.cell_uuid.clone(),
            tier,
            max_types: usize::try_from(rec.max_types.max(1)).unwrap_or(1),
            max_total_amount: rec.max_total_amount,
            void_excess: rec.void_excess,
            items: rec.items,
        };
        storage.cells.insert(rec.cell_uuid, state);
        stats.cells += 1;
    }

    // 6. Drives (`ne_drives`) -> `cell_drives` & `ender_drives`
    let drives = db.load_all_drives()?;
    for rec in drives {
        let whitelist = decode_whitelist_uuids(rec.whitelist);
        if rec.drive_type.eq_ignore_ascii_case("ender_drive") || rec.channel_id.is_some() {
            storage.ender_drives.insert(
                rec.coord,
                EnderDriveState {
                    channel_id: rec.channel_id,
                    owner_uuid: rec.owner_uuid,
                    whitelist,
                },
            );
            stats.ender_drives += 1;
        } else {
            let cell_uuids: Vec<String> = rec.cell_uuids.into_iter().flatten().collect();
            storage.cell_drives.insert(
                rec.coord,
                CellDriveState {
                    cell_uuids,
                    owner_uuid: rec.owner_uuid,
                    whitelist,
                },
            );
            stats.cell_drives += 1;
        }
    }

    // 7. Shared EnderDrive channels (`ne_ender_channels`)
    let channels = db.load_all_ender_channels()?;
    for rec in channels {
        let cell_uuids: Vec<String> = rec.cell_uuids.into_iter().flatten().collect();
        storage.ender_channels.insert(
            rec.channel_id.clone(),
            EnderChannelState {
                channel_id: rec.channel_id,
                cell_uuids,
            },
        );
    }

    Ok(stats)
}

/// Persists all live machines, wireless links, quantum storages, drawers, cells, cell drives,
/// ender drives, and ender channels to SQLite. Returns the total number of rows upserted.
pub fn flush_runtime_to_db(
    db: &NetworksDatabase,
    graph: &NetworkGraph,
    storage: &StorageRegistry,
) -> Result<usize, String> {
    db.flush_runtime_batch(graph, storage, now_epoch_secs())
}

/// Incrementally flushes only dirty/deleted runtime rows to SQLite and clears the dirty sets.
pub fn flush_dirty_runtime_to_db(
    db: &NetworksDatabase,
    graph: &mut NetworkGraph,
    storage: &mut StorageRegistry,
) -> Result<usize, String> {
    let written = db.flush_dirty_batch(graph, storage, now_epoch_secs())?;
    graph.clear_dirty();
    storage.clear_dirty();
    Ok(written)
}

// ============================================================================
// Unit Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::crafting::{AssemblyCardData, CraftLimit, encode_blueprint};
    use super::super::types::{CraftType, Facing, WorkMode};

    fn pos(x: i32, y: i32, z: i32) -> BlockCoord {
        BlockCoord::new("minecraft:overworld", x, y, z)
    }

    fn item(id: &str) -> ItemKey {
        ItemKey::vanilla(id)
    }

    #[test]
    fn collect_storage_access_covers_monitors_drives_and_adjacent_storage() {
        let mut graph = NetworkGraph::new();

        // Layout:
        // Controller (0,64,0)
        // - StorageMonitor (1,64,0) facing East -> (2,64,0) [ReadWrite]
        // - InputOnlyMonitor (-1,64,0) facing West -> (-2,64,0) [InputOnly]
        // - OutputOnlyMonitor (0,64,1) facing South -> (0,64,2) [OutputOnly]
        // - Cell (0,65,0)
        // - CellDrive (0,66,0)
        // - EnderDrive (0,67,0)
        // - Adjacent QuantumStorage (0,64,-1) directly next to Controller
        // - Adjacent Drawer (1,65,0) directly next to Cell
        graph.place_machine(NetworkMachineData::new(
            pos(0, 64, 0),
            "NTW_CONTROLLER",
            NodeType::Controller,
        ));

        let mut sm = NetworkMachineData::new(
            pos(1, 64, 0),
            "NTW_STORAGE_MONITOR",
            NodeType::StorageMonitor,
        );
        sm.facing = Facing::East;
        graph.place_machine(sm);

        let mut im = NetworkMachineData::new(
            pos(-1, 64, 0),
            "NTW_INPUT_ONLY_MONITOR",
            NodeType::InputOnlyMonitor,
        );
        im.facing = Facing::West;
        graph.place_machine(im);

        let mut om = NetworkMachineData::new(
            pos(0, 64, 1),
            "NTW_OUTPUT_ONLY_MONITOR",
            NodeType::OutputOnlyMonitor,
        );
        om.facing = Facing::South;
        graph.place_machine(om);

        graph.place_machine(NetworkMachineData::new(
            pos(0, 65, 0),
            "NTW_CELL",
            NodeType::Cell,
        ));
        graph.place_machine(NetworkMachineData::new(
            pos(0, 66, 0),
            "NTW_CELL_DRIVE",
            NodeType::CellDrive,
        ));
        graph.place_machine(NetworkMachineData::new(
            pos(0, 67, 0),
            "NTW_ENDER_DRIVE",
            NodeType::EnderDrive,
        ));
        graph.place_machine(NetworkMachineData::new(
            pos(0, 64, -1),
            "NTW_QUANTUM_STORAGE_1",
            NodeType::QuantumStorage,
        ));
        graph.place_machine(NetworkMachineData::new(
            pos(1, 65, 0),
            "NTW_DRAWER_1",
            NodeType::NetworksDrawer,
        ));

        let root = graph.get_or_discover_root(&pos(0, 64, 0)).unwrap().clone();
        let access = collect_storage_access(&graph, &root);

        assert!(access.contains(&(pos(2, 64, 0), AccessMode::ReadWrite)));
        assert!(access.contains(&(pos(-2, 64, 0), AccessMode::InputOnly)));
        assert!(access.contains(&(pos(0, 64, 2), AccessMode::OutputOnly)));
        assert!(access.contains(&(pos(0, 65, 0), AccessMode::ReadWrite)));
        assert!(access.contains(&(pos(0, 66, 0), AccessMode::ReadWrite)));
        assert!(access.contains(&(pos(0, 67, 0), AccessMode::ReadWrite)));
        assert!(access.contains(&(pos(0, 64, -1), AccessMode::ReadWrite)));
        assert!(access.contains(&(pos(1, 65, 0), AccessMode::ReadWrite)));
    }

    #[test]
    fn multi_tick_cargo_chain_autocrafter_power_and_flow() {
        let mut graph = NetworkGraph::new();
        let mut storage = StorageRegistry::new();
        let mut world = VirtualWorldInventories::new();
        let recipes = RecipeRegistry::with_vanilla_defaults();
        let mut cfg = NetworksConfig::default();
        cfg.record_gc_deadline_ms = 5_000;

        let ctrl = pos(0, 64, 0);
        graph.place_machine(NetworkMachineData::new(
            ctrl.clone(),
            "NTW_CONTROLLER",
            NodeType::Controller,
        ));

        // PowerNode + LinePowerOutlet
        let mut pn = NetworkMachineData::new(pos(1, 64, 0), "NTW_POWER_NODE_1", NodeType::PowerNode);
        pn.power_capacity = 50_000;
        pn.power_stored = 20_000;
        graph.place_machine(pn);

        let mut lpo = NetworkMachineData::new(
            pos(2, 64, 0),
            "NTW_LINE_POWER_OUTLET",
            NodeType::LinePowerOutlet,
        );
        lpo.facing = Facing::South;
        lpo.power_rate = 100;
        lpo.max_distance = 2;
        graph.place_machine(lpo);

        // Adjacent QuantumStorage for oak_log (input) and oak_planks (crafted output)
        let q_log_pos = pos(0, 64, -1);
        graph.place_machine(NetworkMachineData::new(
            q_log_pos.clone(),
            "NTW_QUANTUM_STORAGE_1",
            NodeType::QuantumStorage,
        ));
        let mut q_log = QuantumStorageState::for_tier(1);
        q_log.deposit(&item("oak_log"), 10, MatchOption::Exact, false);
        storage.quantum_storages.insert(q_log_pos.clone(), q_log);

        let q_planks_pos = pos(1, 64, -1);
        graph.place_machine(NetworkMachineData::new(
            q_planks_pos.clone(),
            "NTW_QUANTUM_STORAGE_1",
            NodeType::QuantumStorage,
        ));
        storage
            .quantum_storages
            .insert(q_planks_pos.clone(), QuantumStorageState::for_tier(1));

        // Grabber at (-1,64,0) facing West -> pulls oak_log from chest at (-2,64,0)
        let mut grabber =
            NetworkMachineData::new(pos(-1, 64, 0), "NTW_GRABBER", NodeType::Grabber);
        grabber.facing = Facing::West;
        graph.place_machine(grabber);
        world.insert_container(
            pos(-2, 64, 0),
            vec![StoredItemStack::new(item("oak_log"), 6)],
        );

        // Vacuum at (0,65,0) picks up dropped oak_log
        graph.place_machine(NetworkMachineData::new(
            pos(0, 65, 0),
            "NTW_VACUUM",
            NodeType::Vacuum,
        ));
        world.add_dropped_item(pos(0, 66, 0), StoredItemStack::new(item("oak_log"), 2));

        // AutoCrafter at (0,64,1): oak_log -> 4 oak_planks
        let crafter_pos = pos(0, 64, 1);
        graph.place_machine(NetworkMachineData::new(
            crafter_pos.clone(),
            "NTW_AUTO_CRAFTER",
            NodeType::Crafter,
        ));
        let mut grid: [Option<ItemKey>; 9] = Default::default();
        grid[0] = Some(item("oak_log"));
        let bp = encode_blueprint(CraftType::CraftingTable, &grid, &recipes).unwrap();
        world.auto_crafters.insert(
            crafter_pos.clone(),
            AutoCrafterState::basic(50, false).with_blueprint(bp.clone()),
        );

        // ChainPusher at (1,64,1) facing East -> pushes oak_planks round-robin to (2,64,1) & (3,64,1)
        let chain_pos = pos(1, 64, 1);
        let mut cp =
            NetworkMachineData::new(chain_pos.clone(), "NTW_CHAIN_PUSHER", NodeType::ChainPusher);
        cp.facing = Facing::East;
        cp.work_mode = WorkMode::RoundRobin;
        cp.template_items = vec![Some(item("oak_planks"))];
        cp.custom_amount = 4;
        graph.place_machine(cp);
        world.insert_container(pos(2, 64, 1), Vec::new());
        world.insert_container(pos(3, 64, 1), Vec::new());

        // Conflicting controller network far away — must be skipped!
        graph.place_machine(NetworkMachineData::new(
            pos(100, 64, 0),
            "NTW_CONTROLLER",
            NodeType::Controller,
        ));
        graph.place_machine(NetworkMachineData::new(
            pos(101, 64, 0),
            "NTW_CONTROLLER",
            NodeType::Controller,
        ));

        // Tick 1 at t = 1_000 ms
        let r1 = tick_all_networks(&mut graph, &mut storage, &mut world, &recipes, &cfg, 1_000);
        assert_eq!(r1.controllers_ticked, 1, "conflicting controllers skipped");
        assert!(r1.cargo_moves >= 8, "grabber (6) + vacuum (2) should move items");
        assert_eq!(r1.crafts_completed, 1, "autocrafter crafts 1 batch");
        assert_eq!(r1.power_transferred, 200, "line power outlet pushes 2x100");
        assert!(
            graph.flow_tracker.get_flow(&ctrl, &item("oak_log")).is_some(),
            "oak_log flow recorded"
        );
        assert!(
            graph
                .flow_tracker
                .get_flow(&ctrl, &item("oak_planks"))
                .is_some(),
            "oak_planks flow recorded"
        );

        // Tick 2 at t = 2_000 ms -> chain pusher pushes crafted planks to target 1
        let r2 = tick_all_networks(&mut graph, &mut storage, &mut world, &recipes, &cfg, 2_000);
        assert_eq!(r2.controllers_ticked, 1);
        assert_eq!(r2.crafts_completed, 1);
        assert!(r2.chain_moves >= 4, "chain pusher moved planks");
        assert!(
            world.container_count(&pos(2, 64, 1), &item("oak_planks"), MatchOption::Exact) > 0
                || world.container_count(&pos(3, 64, 1), &item("oak_planks"), MatchOption::Exact)
                    > 0
        );

        // Tick 3 far in the future with no activity on an isolated controller to verify flow GC.
        let mut idle_graph = NetworkGraph::new();
        idle_graph.flow_tracker.record_in(&ctrl, item("diamond"), 10, 1_000);
        let r_gc = tick_all_networks(
            &mut idle_graph,
            &mut storage,
            &mut world,
            &recipes,
            &cfg,
            20_000,
        );
        assert_eq!(r_gc.flow_records_pruned, 1);
    }

    #[test]
    fn assembly_drive_and_decoder_tick_execution() {
        let mut graph = NetworkGraph::new();
        let mut storage = StorageRegistry::new();
        let mut world = VirtualWorldInventories::new();
        let recipes = RecipeRegistry::with_vanilla_defaults();
        let cfg = NetworksConfig::default();

        let ctrl = pos(0, 64, 0);
        graph.place_machine(NetworkMachineData::new(
            ctrl.clone(),
            "NTW_CONTROLLER",
            NodeType::Controller,
        ));

        // Storage drawer holding oak_log
        let drawer_pos = pos(0, 64, -1);
        graph.place_machine(NetworkMachineData::new(
            drawer_pos.clone(),
            "NTW_DRAWER_1",
            NodeType::NetworksDrawer,
        ));
        let mut drawer = DrawerState::new(StorageUnitType::Medium);
        drawer.deposit(&item("oak_log"), 16, MatchOption::Exact);
        storage.drawers.insert(drawer_pos, drawer);

        // Blueprint for oak_log -> 4 oak_planks
        let mut grid: [Option<ItemKey>; 9] = Default::default();
        grid[0] = Some(item("oak_log"));
        let bp = encode_blueprint(CraftType::CraftingTable, &grid, &recipes).unwrap();

        // AssemblyDrive at (1,64,0)
        let drive_pos = pos(1, 64, 0);
        graph.place_machine(NetworkMachineData::new(
            drive_pos.clone(),
            "NTW_ASSEMBLY_DRIVE",
            NodeType::AssemblyDrive,
        ));
        let mut drive = AssemblyDriveState::new("drive-1");
        drive.install_card(
            AssemblyCardData::new("card-1", CraftLimit::ExactBatch(8))
                .with_blueprint(bp.clone())
                .unwrap(),
        );
        world.assembly_drives.insert(drive_pos, drive);

        // Decoder at (-1,64,0) with blueprint in `extra`
        let dec_pos = pos(-1, 64, 0);
        let mut dec = NetworkMachineData::new(dec_pos.clone(), "NTW_DECODER", NodeType::Decoder);
        dec.extra = serde_json::json!({ "blueprint": bp });
        graph.place_machine(dec);

        let r = tick_all_networks(&mut graph, &mut storage, &mut world, &recipes, &cfg, 1_000);
        assert_eq!(r.crafts_completed, 1);

        let dec_after = graph.get_machine(&dec_pos).unwrap();
        assert!(dec_after.extra.get("decoded_inputs").is_some());
        assert!(dec_after.extra.get("decoded_output").is_some());
    }

    #[test]
    fn sqlite_hydrate_flush_round_trip_all_seven_tables() {
        let db = NetworksDatabase::open_in_memory().expect("open in-memory db");
        let mut graph = NetworkGraph::new();
        let mut storage = StorageRegistry::new();

        // 1. Blocks
        let ctrl = pos(0, 64, 0);
        let tx = pos(1, 64, 0);
        let rx = BlockCoord::new("minecraft:the_nether", 10, 64, 10);
        graph.place_machine(NetworkMachineData::new(
            ctrl.clone(),
            "NTW_CONTROLLER",
            NodeType::Controller,
        ));
        graph.place_machine(NetworkMachineData::new(
            tx.clone(),
            "NTW_ADVANCED_WIRELESS_TRANSMITTER",
            NodeType::AdvancedWirelessTransmitter,
        ));
        graph.place_machine(NetworkMachineData::new(
            rx.clone(),
            "NTW_WIRELESS_RECEIVER",
            NodeType::WirelessReceiver,
        ));

        // 2. Wireless link
        graph.set_wireless_link(tx.clone(), rx.clone());

        // 3. Quantum storage
        let q_pos = pos(0, 64, 1);
        let mut qs = QuantumStorageState::advanced(100_000);
        qs.deposit(&item("diamond"), 512, MatchOption::Exact, false);
        qs.void_excess = true;
        qs.locked = true;
        storage.quantum_storages.insert(q_pos.clone(), qs.clone());

        // 4. Drawer
        let d_pos = pos(0, 64, 2);
        let mut drawer = DrawerState::new(StorageUnitType::Large);
        drawer.deposit(&item("iron_ingot"), 1024, MatchOption::Exact);
        drawer.locked = true;
        storage.drawers.insert(d_pos.clone(), drawer.clone());

        // 5. Storage cell
        let mut cell = CellState::new("cell-uuid-001", CellTier::T5);
        cell.upgrade_max_types(3, 64);
        cell.deposit(&item("emerald"), 250, MatchOption::Exact);
        storage.cells.insert(cell.cell_uuid.clone(), cell.clone());

        // 6. CellDrive
        let cd_pos = pos(0, 64, 3);
        let mut cd = CellDriveState::new(Some("owner-1".to_string()));
        cd.insert_cell("cell-uuid-001");
        cd.add_whitelist("friend-1");
        storage.cell_drives.insert(cd_pos.clone(), cd.clone());

        // 7. EnderDrive + EnderChannel
        let ed_pos = pos(0, 64, 4);
        let mut ed = EnderDriveState::new(Some("chan-alpha".to_string()), Some("owner-1".to_string()));
        ed.add_whitelist("friend-2");
        storage.ender_drives.insert(ed_pos.clone(), ed.clone());

        let mut ch = EnderChannelState::new("chan-alpha");
        ch.insert_cell("cell-uuid-001");
        storage.ender_channels.insert("chan-alpha".to_string(), ch.clone());

        // Flush to SQLite
        let flushed = flush_runtime_to_db(&db, &graph, &storage).expect("flush");
        assert_eq!(flushed, 10); // 3 blocks + 1 link + 1 quantum + 1 drawer + 1 cell + 1 cell_drive + 1 ender_drive + 1 channel

        // Hydrate into brand-new runtime structures
        let mut graph2 = NetworkGraph::new();
        let mut storage2 = StorageRegistry::new();
        let stats = hydrate_runtime_from_db(&db, &mut graph2, &mut storage2).expect("hydrate");

        assert_eq!(
            stats,
            HydrateStats {
                blocks: 3,
                quantums: 1,
                drawers: 1,
                cells: 1,
                cell_drives: 1,
                ender_drives: 1,
                wireless_links: 1,
            }
        );

        assert_eq!(graph2.machines.len(), 3);
        assert_eq!(graph2.wireless_links.get(&tx), Some(&rx));
        assert_eq!(storage2.quantum_storages.get(&q_pos), Some(&qs));
        assert_eq!(storage2.drawers.get(&d_pos), Some(&drawer));
        assert_eq!(storage2.cells.get("cell-uuid-001"), Some(&cell));
        assert_eq!(storage2.cell_drives.get(&cd_pos), Some(&cd));
        assert_eq!(storage2.ender_drives.get(&ed_pos), Some(&ed));
        assert_eq!(storage2.ender_channels.get("chan-alpha"), Some(&ch));
    }
}
