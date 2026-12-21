use std::collections::{HashSet, VecDeque};

use super::types::{BlockCoord, FxHashMap, FxHashSet, ItemFlowRecord, ItemKey, NetworkMachineData, NodeType};

pub const DEFAULT_MAX_NODES: usize = 8000;

#[derive(Clone, Debug, Default)]
struct ControllerFlowBucket {
    records: FxHashMap<ItemKey, ItemFlowRecord>,
    event_count: usize,
    last_updated_ms: i64,
}

#[derive(Clone, Debug, Default)]
pub struct ItemFlowTracker {
    buckets: FxHashMap<BlockCoord, ControllerFlowBucket>,
}

impl ItemFlowTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn record_in(
        &mut self,
        controller: &BlockCoord,
        key: ItemKey,
        amount: i64,
        now_ms: i64,
    ) {
        if amount <= 0 {
            return;
        }
        let bucket = self.buckets.entry(*controller).or_default();
        bucket.event_count = bucket.event_count.saturating_add(1);
        bucket.last_updated_ms = bucket.last_updated_ms.max(now_ms);

        if let Some(entry) = bucket.records.get_mut(&key) {
            entry.total_in = entry.total_in.saturating_add(amount);
            entry.last_updated_ms = entry.last_updated_ms.max(now_ms);
        } else {
            let rec = ItemFlowRecord {
                key: key.clone(),
                total_in: amount,
                total_out: 0,
                last_updated_ms: now_ms,
            };
            bucket.records.insert(key, rec);
        }
    }

    pub fn record_out(
        &mut self,
        controller: &BlockCoord,
        key: ItemKey,
        amount: i64,
        now_ms: i64,
    ) {
        if amount <= 0 {
            return;
        }
        let bucket = self.buckets.entry(*controller).or_default();
        bucket.event_count = bucket.event_count.saturating_add(1);
        bucket.last_updated_ms = bucket.last_updated_ms.max(now_ms);

        if let Some(entry) = bucket.records.get_mut(&key) {
            entry.total_out = entry.total_out.saturating_add(amount);
            entry.last_updated_ms = entry.last_updated_ms.max(now_ms);
        } else {
            let rec = ItemFlowRecord {
                key: key.clone(),
                total_in: 0,
                total_out: amount,
                last_updated_ms: now_ms,
            };
            bucket.records.insert(key, rec);
        }
    }

    pub fn get_flows(&self, controller: &BlockCoord) -> Vec<ItemFlowRecord> {
        self.buckets
            .get(controller)
            .map(|b| b.records.values().cloned().collect())
            .unwrap_or_default()
    }

    pub fn get_flow(&self, controller: &BlockCoord, key: &ItemKey) -> Option<&ItemFlowRecord> {
        self.buckets.get(controller)?.records.get(key)
    }

    pub fn event_count(&self, controller: &BlockCoord) -> usize {
        self.buckets
            .get(controller)
            .map(|b| b.event_count)
            .unwrap_or(0)
    }

    pub fn clear_controller(&mut self, controller: &BlockCoord) {
        self.buckets.remove(controller);
    }

    pub fn gc(&mut self, threshold: usize, deadline_ms: i64, now_ms: i64) -> usize {
        let mut removed_records = 0usize;
        let deadline = deadline_ms.max(0);

        self.buckets.retain(|_, bucket| {
            let over_threshold = bucket.event_count > threshold;
            let expired_bucket = now_ms.saturating_sub(bucket.last_updated_ms) > deadline;

            if over_threshold || expired_bucket {
                removed_records = removed_records.saturating_add(bucket.records.len());
                return false;
            }

            let before = bucket.records.len();
            bucket
                .records
                .retain(|_, rec| now_ms.saturating_sub(rec.last_updated_ms) <= deadline);
            removed_records = removed_records.saturating_add(before - bucket.records.len());
            if bucket.records.len() < before {
                bucket.event_count = bucket.records.len();
            }

            !bucket.records.is_empty()
        });

        removed_records
    }
}

#[derive(Clone, Debug)]
pub struct NetworkRoot {
    pub controller: BlockCoord,
    pub nodes: HashSet<BlockCoord>,
    pub counted_nodes: usize,
    pub truncated: bool,
    pub conflicting_controllers: Vec<BlockCoord>,

    pub bridges: Vec<BlockCoord>,
    pub storage_monitors: Vec<BlockCoord>,
    pub input_only_monitors: Vec<BlockCoord>,
    pub output_only_monitors: Vec<BlockCoord>,
    pub grids: Vec<BlockCoord>,
    pub cells: Vec<BlockCoord>,
    pub cell_drives: Vec<BlockCoord>,
    pub ender_drives: Vec<BlockCoord>,
    pub imports: Vec<BlockCoord>,
    pub exports: Vec<BlockCoord>,
    pub pushers: Vec<BlockCoord>,
    pub grabbers: Vec<BlockCoord>,
    pub purgers: Vec<BlockCoord>,
    pub vacuums: Vec<BlockCoord>,
    pub greedy_blocks: Vec<BlockCoord>,
    pub crafters: Vec<BlockCoord>,
    pub encoders: Vec<BlockCoord>,
    pub decoders: Vec<BlockCoord>,
    pub power_nodes: Vec<BlockCoord>,
    pub power_outlets: Vec<BlockCoord>,
    pub line_power_outlets: Vec<BlockCoord>,
    pub power_displays: Vec<BlockCoord>,
    pub wireless_transmitters: Vec<BlockCoord>,
    pub wireless_receivers: Vec<BlockCoord>,
    pub transfers: Vec<BlockCoord>,
    pub line_transfers: Vec<BlockCoord>,
    pub chain_machines: Vec<BlockCoord>,
    pub assembly_drives: Vec<BlockCoord>,
    pub assembly_workshops: Vec<BlockCoord>,
    pub flow_viewers: Vec<BlockCoord>,
    pub managers: Vec<BlockCoord>,

    pub root_power: i64,
    pub root_power_capacity: i64,
    pub discovered_max_nodes: usize,
    pub aux_machines: Vec<BlockCoord>,
    pub adjacent_storages: Vec<BlockCoord>,
}

impl NetworkRoot {
    pub fn new(controller: BlockCoord) -> Self {
        Self {
            controller,
            nodes: HashSet::new(),
            counted_nodes: 0,
            truncated: false,
            conflicting_controllers: Vec::new(),
            bridges: Vec::new(),
            storage_monitors: Vec::new(),
            input_only_monitors: Vec::new(),
            output_only_monitors: Vec::new(),
            grids: Vec::new(),
            cells: Vec::new(),
            cell_drives: Vec::new(),
            ender_drives: Vec::new(),
            imports: Vec::new(),
            exports: Vec::new(),
            pushers: Vec::new(),
            grabbers: Vec::new(),
            purgers: Vec::new(),
            vacuums: Vec::new(),
            greedy_blocks: Vec::new(),
            crafters: Vec::new(),
            encoders: Vec::new(),
            decoders: Vec::new(),
            power_nodes: Vec::new(),
            power_outlets: Vec::new(),
            line_power_outlets: Vec::new(),
            power_displays: Vec::new(),
            wireless_transmitters: Vec::new(),
            wireless_receivers: Vec::new(),
            transfers: Vec::new(),
            line_transfers: Vec::new(),
            chain_machines: Vec::new(),
            assembly_drives: Vec::new(),
            assembly_workshops: Vec::new(),
            flow_viewers: Vec::new(),
            managers: Vec::new(),
            root_power: 0,
            root_power_capacity: 0,
            discovered_max_nodes: DEFAULT_MAX_NODES,
            aux_machines: Vec::new(),
            adjacent_storages: Vec::new(),
        }
    }

    pub fn has_conflict(&self) -> bool {
        !self.conflicting_controllers.is_empty()
    }

    pub fn contains(&self, coord: &BlockCoord) -> bool {
        self.nodes.contains(coord)
    }

    #[inline]
    fn register_node_by_type(
        &mut self,
        coord: BlockCoord,
        node_type: NodeType,
        graph: &NetworkGraph,
    ) {
        self.nodes.insert(coord);
        if node_type.counts_as_network_node() {
            self.counted_nodes += 1;
        }
        match node_type {
            NodeType::Controller => {}
            NodeType::Bridge => self.bridges.push(coord),
            NodeType::StorageMonitor => self.storage_monitors.push(coord),
            NodeType::InputOnlyMonitor => self.input_only_monitors.push(coord),
            NodeType::OutputOnlyMonitor => self.output_only_monitors.push(coord),
            NodeType::Grid | NodeType::VisualGrid | NodeType::HangingGrid => self.grids.push(coord),
            NodeType::Cell => self.cells.push(coord),
            NodeType::CellDrive => self.cell_drives.push(coord),
            NodeType::EnderDrive => self.ender_drives.push(coord),
            NodeType::Import | NodeType::AdvancedImport => self.imports.push(coord),
            NodeType::Export | NodeType::AdvancedExport => self.exports.push(coord),
            NodeType::Pusher => self.pushers.push(coord),
            NodeType::Grabber | NodeType::SmartGrabber => self.grabbers.push(coord),
            NodeType::Purger | NodeType::AdvancedPurger => self.purgers.push(coord),
            NodeType::Vacuum | NodeType::AdvancedVacuum => self.vacuums.push(coord),
            NodeType::GreedyBlock | NodeType::AdvancedGreedyBlock => self.greedy_blocks.push(coord),
            NodeType::Crafter => self.crafters.push(coord),
            NodeType::Encoder => self.encoders.push(coord),
            NodeType::Decoder => self.decoders.push(coord),
            NodeType::PowerNode => {
                if let Some(machine) = graph.machines.get(&coord) {
                    self.root_power = self
                        .root_power
                        .saturating_add(machine.power_stored.max(0));
                    self.root_power_capacity = self
                        .root_power_capacity
                        .saturating_add(machine.power_capacity.max(0));
                }
                self.power_nodes.push(coord);
            }
            NodeType::PowerOutlet => self.power_outlets.push(coord),
            NodeType::LinePowerOutlet => self.line_power_outlets.push(coord),
            NodeType::Cutter
            | NodeType::Paster
            | NodeType::Offsetter
            | NodeType::DueMachine => self.aux_machines.push(coord),
            NodeType::PowerDisplay => self.power_displays.push(coord),
            NodeType::WirelessTransmitter | NodeType::AdvancedWirelessTransmitter => {
                self.wireless_transmitters.push(coord);
            }
            NodeType::WirelessReceiver => self.wireless_receivers.push(coord),
            NodeType::Transfer | NodeType::TransferPusher | NodeType::TransferGrabber => {
                self.transfers.push(coord);
            }
            NodeType::LineTransfer
            | NodeType::LineTransferPusher
            | NodeType::LineTransferGrabber
            | NodeType::LineTransferVanillaPusher
            | NodeType::LineTransferVanillaGrabber => {
                self.line_transfers.push(coord);
            }
            NodeType::ChainGrabber | NodeType::ChainPusher | NodeType::ChainTransceiver => {
                self.chain_machines.push(coord);
            }
            NodeType::AssemblyDrive => self.assembly_drives.push(coord),
            NodeType::AssemblyWorkshop => self.assembly_workshops.push(coord),
            NodeType::FlowViewer => self.flow_viewers.push(coord),
            NodeType::QuantumManager | NodeType::DrawerManager | NodeType::CrafterManager => {
                self.managers.push(coord);
            }
            _ => {}
        }
    }

    fn register_node(&mut self, coord: BlockCoord, machine: &NetworkMachineData) {
        self.nodes.insert(coord.clone());
        if machine.node_type.counts_as_network_node() {
            self.counted_nodes += 1;
        }

        match machine.node_type {
            NodeType::Controller => {}
            NodeType::Bridge => self.bridges.push(coord),
            NodeType::StorageMonitor => self.storage_monitors.push(coord),
            NodeType::InputOnlyMonitor => self.input_only_monitors.push(coord),
            NodeType::OutputOnlyMonitor => self.output_only_monitors.push(coord),
            NodeType::Grid | NodeType::VisualGrid | NodeType::HangingGrid => self.grids.push(coord),
            NodeType::Cell => self.cells.push(coord),
            NodeType::CellDrive => self.cell_drives.push(coord),
            NodeType::EnderDrive => self.ender_drives.push(coord),
            NodeType::Import | NodeType::AdvancedImport => self.imports.push(coord),
            NodeType::Export | NodeType::AdvancedExport => self.exports.push(coord),
            NodeType::Pusher => self.pushers.push(coord),
            NodeType::Grabber | NodeType::SmartGrabber => self.grabbers.push(coord),
            NodeType::Purger | NodeType::AdvancedPurger => self.purgers.push(coord),
            NodeType::Vacuum | NodeType::AdvancedVacuum => self.vacuums.push(coord),
            NodeType::GreedyBlock | NodeType::AdvancedGreedyBlock => self.greedy_blocks.push(coord),
            NodeType::Crafter => self.crafters.push(coord),
            NodeType::Encoder => self.encoders.push(coord),
            NodeType::Decoder => self.decoders.push(coord),
            NodeType::PowerNode => {
                self.root_power = self
                    .root_power
                    .saturating_add(machine.power_stored.max(0));
                self.root_power_capacity = self
                    .root_power_capacity
                    .saturating_add(machine.power_capacity.max(0));
                self.power_nodes.push(coord);
            }
            NodeType::PowerOutlet => self.power_outlets.push(coord),
            NodeType::LinePowerOutlet => self.line_power_outlets.push(coord),
            NodeType::Cutter
            | NodeType::Paster
            | NodeType::Offsetter
            | NodeType::DueMachine => self.aux_machines.push(coord),
            NodeType::PowerDisplay => self.power_displays.push(coord),
            NodeType::WirelessTransmitter | NodeType::AdvancedWirelessTransmitter => {
                self.wireless_transmitters.push(coord);
            }
            NodeType::WirelessReceiver => self.wireless_receivers.push(coord),
            NodeType::Transfer | NodeType::TransferPusher | NodeType::TransferGrabber => {
                self.transfers.push(coord);
            }
            NodeType::LineTransfer
            | NodeType::LineTransferPusher
            | NodeType::LineTransferGrabber
            | NodeType::LineTransferVanillaPusher
            | NodeType::LineTransferVanillaGrabber => {
                self.line_transfers.push(coord);
            }
            NodeType::ChainGrabber | NodeType::ChainPusher | NodeType::ChainTransceiver => {
                self.chain_machines.push(coord);
            }
            NodeType::AssemblyDrive => self.assembly_drives.push(coord),
            NodeType::AssemblyWorkshop => self.assembly_workshops.push(coord),
            NodeType::FlowViewer => self.flow_viewers.push(coord),
            NodeType::QuantumManager | NodeType::DrawerManager | NodeType::CrafterManager => {
                self.managers.push(coord);
            }
            _ => {}
        }
    }
}

#[derive(Clone, Debug)]
struct SubchunkGrid {
    cells: Box<[Option<NodeType>; 4096]>,
    count: u16,
}

impl SubchunkGrid {
    #[inline]
    fn new() -> Self {
        Self {
            cells: Box::new([None; 4096]),
            count: 0,
        }
    }

    #[inline(always)]
    fn local_index(x: i32, y: i32, z: i32) -> usize {
        (((x & 15) as usize) << 8) | (((y & 15) as usize) << 4) | ((z & 15) as usize)
    }

    #[inline(always)]
    fn chunk_key(c: BlockCoord) -> (super::types::DimKey, i32, i32, i32) {
        (c.dim, c.x >> 4, c.y >> 4, c.z >> 4)
    }

    #[inline]
    fn set(&mut self, x: i32, y: i32, z: i32, nt: NodeType) {
        let idx = Self::local_index(x, y, z);
        if self.cells[idx].is_none() {
            self.count += 1;
        }
        self.cells[idx] = Some(nt);
    }

    #[inline]
    fn remove(&mut self, x: i32, y: i32, z: i32) -> bool {
        let idx = Self::local_index(x, y, z);
        if self.cells[idx].take().is_some() {
            self.count = self.count.saturating_sub(1);
        }
        self.count == 0
    }
}

#[derive(Clone, Debug)]
enum ControllerList {
    One(BlockCoord),
    Many(Vec<BlockCoord>),
}

impl ControllerList {
    #[inline]
    fn first(&self) -> Option<&BlockCoord> {
        match self {
            Self::One(c) => Some(c),
            Self::Many(v) => v.first(),
        }
    }

    #[inline]
    fn push_unique(&mut self, ctrl: BlockCoord) {
        match self {
            Self::One(existing) => {
                if *existing != ctrl {
                    let prev = *existing;
                    *self = Self::Many(vec![prev, ctrl]);
                }
            }
            Self::Many(v) => {
                if !v.contains(&ctrl) {
                    v.push(ctrl);
                }
            }
        }
    }

    #[inline]
    fn remove_and_is_empty(&mut self, ctrl: &BlockCoord) -> bool {
        match self {
            Self::One(existing) => existing == ctrl,
            Self::Many(v) => {
                v.retain(|c| c != ctrl);
                match v.len() {
                    0 => true,
                    1 => {
                        let only = v[0];
                        *self = Self::One(only);
                        false
                    }
                    _ => false,
                }
            }
        }
    }

    #[inline]
    fn extend_into(&self, dst: &mut FxHashSet<BlockCoord>) {
        match self {
            Self::One(c) => {
                dst.insert(*c);
            }
            Self::Many(v) => {
                dst.extend(v.iter().copied());
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct NetworkGraph {
    pub machines: FxHashMap<BlockCoord, NetworkMachineData>,
    pub wireless_links: FxHashMap<BlockCoord, BlockCoord>,
    subchunks: FxHashMap<(super::types::DimKey, i32, i32, i32), SubchunkGrid>,
    roots_cache: FxHashMap<BlockCoord, NetworkRoot>,
    node_to_controller: FxHashMap<BlockCoord, ControllerList>,
    controllers_index: FxHashSet<BlockCoord>,
    wireless_rx_to_tx: FxHashMap<BlockCoord, Vec<BlockCoord>>,
    pub flow_tracker: ItemFlowTracker,
    pub max_nodes: usize,
    pub dirty_machines: FxHashSet<BlockCoord>,
    pub deleted_machines: FxHashSet<BlockCoord>,
}

impl Default for NetworkGraph {
    fn default() -> Self {
        Self::new()
    }
}

impl NetworkGraph {
    pub fn new() -> Self {
        Self::with_max_nodes(DEFAULT_MAX_NODES)
    }

    pub fn with_max_nodes(max_nodes: usize) -> Self {
        Self {
            machines: FxHashMap::default(),
            wireless_links: FxHashMap::default(),
            subchunks: FxHashMap::default(),
            roots_cache: FxHashMap::default(),
            node_to_controller: FxHashMap::default(),
            controllers_index: FxHashSet::default(),
            wireless_rx_to_tx: FxHashMap::default(),
            flow_tracker: ItemFlowTracker::new(),
            max_nodes,
            dirty_machines: FxHashSet::default(),
            deleted_machines: FxHashSet::default(),
        }
    }

    pub fn place_machine(&mut self, data: NetworkMachineData) {
        let coord = data.coord;
        let new_type = data.node_type;
        self.dirty_machines.insert(coord);
        self.deleted_machines.remove(&coord);
        let ck = SubchunkGrid::chunk_key(coord);
        self.subchunks
            .entry(ck)
            .or_insert_with(SubchunkGrid::new)
            .set(coord.x, coord.y, coord.z, new_type);

        let had_prev = if let Some(prev) = self.machines.insert(coord, data) {
            if prev.node_type == NodeType::Controller && new_type != NodeType::Controller {
                self.controllers_index.remove(&coord);
                self.flow_tracker.clear_controller(&coord);
            }
            if prev.node_type != new_type {
                if let Some(old_rx) = self.wireless_links.remove(&coord) {
                    if let Some(v) = self.wireless_rx_to_tx.get_mut(&old_rx) {
                        v.retain(|tx| tx != &coord);
                        if v.is_empty() {
                            self.wireless_rx_to_tx.remove(&old_rx);
                        }
                    }
                    self.invalidate_near(&old_rx);
                }
            }
            true
        } else {
            false
        };

        if new_type == NodeType::Controller {
            self.controllers_index.insert(coord);
            self.invalidate_near(&coord);
            return;
        }

        if !had_prev
            && !new_type.is_wireless_transmitter()
            && new_type != NodeType::WirelessReceiver
            && !self.roots_cache.is_empty()
        {
            let mut single_ctrl: Option<BlockCoord> = None;
            let mut can_incremental = true;
            for n in coord.neighbors_6() {
                if let Some(ctrls) = self.node_to_controller.get(&n) {
                    match ctrls {
                        ControllerList::One(c) => match single_ctrl {
                            None => single_ctrl = Some(*c),
                            Some(prev_c) if prev_c == *c => {}
                            Some(_) => {
                                can_incremental = false;
                                break;
                            }
                        },
                        ControllerList::Many(_) => {
                            can_incremental = false;
                            break;
                        }
                    }
                } else if self.machines.contains_key(&n) {
                    can_incremental = false;
                    break;
                }
            }

            if can_incremental {
                if let Some(ctrl) = single_ctrl {
                    let propagates = new_type.propagates_network();
                    let is_hanging_leaf = matches!(
                        new_type,
                        NodeType::HangingGrid | NodeType::SwitchingMonitor
                    );
                    let is_direct_storage = matches!(
                        new_type,
                        NodeType::QuantumStorage
                            | NodeType::NetworksDrawer
                            | NodeType::SimpleStorageChest
                    );
                    if let Some(root) = self.roots_cache.get_mut(&ctrl) {
                        if !root.has_conflict() && !root.truncated {
                            let counts = new_type.counts_as_network_node();
                            if !counts || root.counted_nodes < root.discovered_max_nodes {
                                if is_direct_storage {
                                    root.adjacent_storages.push(coord);
                                    root.adjacent_storages.sort_unstable();
                                    root.adjacent_storages.dedup();
                                }
                                if propagates || is_hanging_leaf {
                                    if let Some(m) = self.machines.get(&coord) {
                                        root.register_node(coord, m);
                                    }
                                    self.node_to_controller
                                        .insert(coord, ControllerList::One(ctrl));
                                }
                                return;
                            }
                        }
                    }
                } else {
                    return;
                }
            }
        }

        self.invalidate_near(&coord);
    }

    pub fn remove_machine(&mut self, coord: &BlockCoord) -> Option<NetworkMachineData> {
        let removed = self.machines.remove(coord);
        self.controllers_index.remove(coord);
        if removed.is_some() {
            self.dirty_machines.remove(coord);
            self.deleted_machines.insert(*coord);
            let ck = SubchunkGrid::chunk_key(*coord);
            if let Some(grid) = self.subchunks.get_mut(&ck) {
                if grid.remove(coord.x, coord.y, coord.z) {
                    self.subchunks.remove(&ck);
                }
            }
        }

        let mut wireless_peers = Vec::new();
        if let Some(target) = self.wireless_links.remove(coord) {
            if let Some(v) = self.wireless_rx_to_tx.get_mut(&target) {
                v.retain(|tx| tx != coord);
                if v.is_empty() {
                    self.wireless_rx_to_tx.remove(&target);
                }
            }
            wireless_peers.push(target);
        }
        if let Some(linked_transmitters) = self.wireless_rx_to_tx.remove(coord) {
            for tx in linked_transmitters {
                self.wireless_links.remove(&tx);
                wireless_peers.push(tx);
            }
        }

        self.invalidate_near(coord);
        for peer in &wireless_peers {
            self.invalidate_near(peer);
        }

        if matches!(removed.as_ref().map(|m| m.node_type), Some(NodeType::Controller)) {
            self.flow_tracker.clear_controller(coord);
        }

        removed
    }

    pub fn get_machine(&self, coord: &BlockCoord) -> Option<&NetworkMachineData> {
        self.machines.get(coord)
    }

    pub fn get_machine_mut(&mut self, coord: &BlockCoord) -> Option<&mut NetworkMachineData> {
        self.machines.get_mut(coord)
    }

    pub fn set_wireless_link(&mut self, transmitter: BlockCoord, receiver: BlockCoord) {
        if transmitter == receiver {
            return;
        }
        let old_target = self.wireless_links.insert(transmitter, receiver);
        if let Some(old) = old_target {
            if let Some(v) = self.wireless_rx_to_tx.get_mut(&old) {
                v.retain(|tx| tx != &transmitter);
                if v.is_empty() {
                    self.wireless_rx_to_tx.remove(&old);
                }
            }
            self.invalidate_near(&old);
        }
        let rx_list = self.wireless_rx_to_tx.entry(receiver).or_default();
        if !rx_list.contains(&transmitter) {
            rx_list.push(transmitter);
        }
        self.invalidate_near(&transmitter);
        self.invalidate_near(&receiver);
    }

    pub fn remove_wireless_link(&mut self, transmitter: &BlockCoord) -> Option<BlockCoord> {
        let old = self.wireless_links.remove(transmitter);
        self.invalidate_near(transmitter);
        if let Some(rx) = old {
            if let Some(v) = self.wireless_rx_to_tx.get_mut(&rx) {
                v.retain(|tx| tx != transmitter);
                if v.is_empty() {
                    self.wireless_rx_to_tx.remove(&rx);
                }
            }
            self.invalidate_near(&rx);
        }
        old
    }

    pub fn controllers(&self) -> Vec<BlockCoord> {
        self.controllers_index.iter().copied().collect()
    }

    pub fn get_cached_root(&self, controller: &BlockCoord) -> Option<&NetworkRoot> {
        self.roots_cache.get(controller)
    }

    pub fn controller_for_node(&self, coord: &BlockCoord) -> Option<&BlockCoord> {
        self.node_to_controller.get(coord).and_then(ControllerList::first)
    }

    pub fn get_or_discover_root(&mut self, controller: &BlockCoord) -> Option<&NetworkRoot> {
        let limit = self.max_nodes;
        self.get_or_discover_root_with_limit(controller, limit)
    }

    pub fn get_or_discover_root_with_limit(
        &mut self,
        controller: &BlockCoord,
        max_nodes: usize,
    ) -> Option<&NetworkRoot> {
        if !self.is_controller(controller) {
            return None;
        }
        let needs_rebuild = match self.roots_cache.get(controller) {
            Some(cached) => cached.discovered_max_nodes != max_nodes,
            None => true,
        };
        if needs_rebuild {
            self.rebuild_root_internal(controller, max_nodes);
        }
        self.roots_cache.get(controller)
    }

    pub fn rebuild_root(
        &mut self,
        controller: &BlockCoord,
        max_nodes: usize,
    ) -> Option<&NetworkRoot> {
        if !self.is_controller(controller) {
            self.invalidate_controller(controller);
            return None;
        }
        self.rebuild_root_internal(controller, max_nodes);
        self.roots_cache.get(controller)
    }

    pub fn invalidate_near(&mut self, coord: &BlockCoord) {
        let mut affected_controllers: FxHashSet<BlockCoord> = FxHashSet::default();

        if self.roots_cache.contains_key(coord) {
            affected_controllers.insert(*coord);
        }
        if let Some(ctrls) = self.node_to_controller.get(coord) {
            ctrls.extend_into(&mut affected_controllers);
        }

        for neighbor in coord.neighbors_6() {
            if self.roots_cache.contains_key(&neighbor) {
                affected_controllers.insert(neighbor);
            }
            if let Some(ctrls) = self.node_to_controller.get(&neighbor) {
                ctrls.extend_into(&mut affected_controllers);
            }
        }

        if let Some(rx) = self.wireless_links.get(coord) {
            if let Some(ctrls) = self.node_to_controller.get(rx) {
                ctrls.extend_into(&mut affected_controllers);
            }
        }
        if let Some(txs) = self.wireless_rx_to_tx.get(coord) {
            for tx in txs {
                if let Some(ctrls) = self.node_to_controller.get(tx) {
                    ctrls.extend_into(&mut affected_controllers);
                }
            }
        }

        for (ctrl, root) in &self.roots_cache {
            if root.conflicting_controllers.contains(coord) {
                affected_controllers.insert(*ctrl);
            }
        }

        for ctrl in affected_controllers {
            self.invalidate_controller(&ctrl);
        }
    }

    pub fn clear_dirty(&mut self) {
        self.dirty_machines.clear();
        self.deleted_machines.clear();
    }

    pub fn invalidate_all(&mut self) {
        self.roots_cache.clear();
        self.node_to_controller.clear();
    }

    pub fn aggregate_network_power(&mut self, controller: &BlockCoord) -> (i64, i64) {
        if self.get_or_discover_root(controller).is_none() {
            return (0, 0);
        }

        let mut total_stored: i64 = 0;
        let mut total_capacity: i64 = 0;
        if let Some(root) = self.roots_cache.get_mut(controller) {
            for coord in &root.power_nodes {
                if let Some(machine) = self.machines.get(coord) {
                    if machine.node_type == NodeType::PowerNode {
                        total_stored = total_stored.saturating_add(machine.power_stored.max(0));
                        total_capacity =
                            total_capacity.saturating_add(machine.power_capacity.max(0));
                    }
                }
            }
            root.root_power = total_stored;
            root.root_power_capacity = total_capacity;
        }

        (total_stored, total_capacity)
    }

    pub fn consume_network_power(&mut self, controller: &BlockCoord, amount: i64) -> bool {
        if amount <= 0 {
            return true;
        }

        let (available, _) = self.aggregate_network_power(controller);
        if available < amount {
            return false;
        }

        let mut remaining = amount;
        if let Some(root) = self.roots_cache.get_mut(controller) {
            for coord in &root.power_nodes {
                if remaining <= 0 {
                    break;
                }
                if let Some(machine) = self.machines.get_mut(coord) {
                    if machine.node_type != NodeType::PowerNode || machine.power_stored <= 0 {
                        continue;
                    }
                    let take = remaining.min(machine.power_stored);
                    machine.power_stored = machine.power_stored.saturating_sub(take);
                    remaining = remaining.saturating_sub(take);
                }
            }
            root.root_power = available.saturating_sub(amount).max(0);
        }

        true
    }

    pub fn add_network_power(&mut self, controller: &BlockCoord, amount: i64) -> i64 {
        if amount <= 0 {
            return 0;
        }

        let (before_stored, _) = self.aggregate_network_power(controller);
        let mut remaining = amount;
        let mut accepted: i64 = 0;

        if let Some(root) = self.roots_cache.get_mut(controller) {
            for coord in &root.power_nodes {
                if remaining <= 0 {
                    break;
                }
                if let Some(machine) = self.machines.get_mut(coord) {
                    if machine.node_type != NodeType::PowerNode {
                        continue;
                    }
                    let stored = machine.power_stored.max(0);
                    let space = machine.power_capacity.saturating_sub(stored).max(0);
                    if space <= 0 {
                        continue;
                    }
                    let add = remaining.min(space);
                    machine.power_stored = stored.saturating_add(add);
                    remaining = remaining.saturating_sub(add);
                    accepted = accepted.saturating_add(add);
                }
            }
            root.root_power = before_stored.saturating_add(accepted);
        }

        accepted
    }

    pub fn tick_power_outlets(&mut self, controller: &BlockCoord) -> Vec<(BlockCoord, i64)> {
        let (mut available, _) = self.aggregate_network_power(controller);
        if available <= 0 {
            return Vec::new();
        }

        let (power_outlets, line_power_outlets) = match self.roots_cache.get(controller) {
            Some(root) => (root.power_outlets.clone(), root.line_power_outlets.clone()),
            None => return Vec::new(),
        };

        let mut deliveries: Vec<(BlockCoord, i64)> = Vec::new();

        for outlet_coord in power_outlets {
            if available <= 0 {
                break;
            }
            let (facing, rate) = match self.machines.get(&outlet_coord) {
                Some(m) => (m.facing, m.power_rate),
                None => continue,
            };
            if rate <= 0 {
                continue;
            }

            let target = outlet_coord.offset(facing, 1);
            if let Some(pushed) = self.push_power_to_target(controller, &target, rate, &mut available)
            {
                deliveries.push((target, pushed));
            }
        }

        for outlet_coord in line_power_outlets {
            if available <= 0 {
                break;
            }
            let (facing, rate, max_distance) = match self.machines.get(&outlet_coord) {
                Some(m) => (m.facing, m.power_rate, m.max_distance),
                None => continue,
            };
            let clamped_dist = max_distance.clamp(0, 64);
            if rate <= 0 || clamped_dist <= 0 {
                continue;
            }

            for dist in 1..=clamped_dist {
                if available <= 0 {
                    break;
                }
                let target = outlet_coord.offset(facing, dist);
                if let Some(pushed) =
                    self.push_power_to_target(controller, &target, rate, &mut available)
                {
                    deliveries.push((target, pushed));
                }
            }
        }

        deliveries
    }

    fn push_power_to_target(
        &mut self,
        controller: &BlockCoord,
        target: &BlockCoord,
        rate: i64,
        available: &mut i64,
    ) -> Option<i64> {
        if *available <= 0 || rate <= 0 {
            return None;
        }

        if let Some(target_machine) = self.machines.get(target) {
            if target_machine.node_type.propagates_network() {
                return None;
            }
            let space = target_machine.power_capacity.saturating_sub(target_machine.power_stored.max(0)).max(0);
            if space <= 0 {
                return None;
            }
            let push = rate.min(space).min(*available);
            if push <= 0 || !self.consume_network_power(controller, push) {
                return None;
            }
            *available = (*available - push).max(0);
            if let Some(tm) = self.machines.get_mut(target) {
                tm.power_stored = tm.power_stored.max(0).saturating_add(push);
            }
            return Some(push);
        }

        let push = rate.min(*available);
        if push <= 0 || !self.consume_network_power(controller, push) {
            return None;
        }
        *available = (*available - push).max(0);
        Some(push)
    }

    fn is_controller(&self, coord: &BlockCoord) -> bool {
        self.machines
            .get(coord)
            .is_some_and(|m| m.node_type == NodeType::Controller)
    }

    fn invalidate_controller(&mut self, controller: &BlockCoord) {
        if let Some(old_root) = self.roots_cache.remove(controller) {
            for node in &old_root.nodes {
                if let Some(ctrls) = self.node_to_controller.get_mut(node) {
                    if ctrls.remove_and_is_empty(controller) {
                        self.node_to_controller.remove(node);
                    }
                }
            }
        }
    }

    fn rebuild_root_internal(&mut self, controller: &BlockCoord, max_nodes: usize) {
        self.invalidate_controller(controller);
        let root = discover_network(self, controller, max_nodes);
        self.node_to_controller.reserve(root.nodes.len());
        let ctrl = *controller;
        for &node in &root.nodes {
            match self.node_to_controller.entry(node) {
                std::collections::hash_map::Entry::Vacant(v) => {
                    v.insert(ControllerList::One(ctrl));
                }
                std::collections::hash_map::Entry::Occupied(mut o) => {
                    o.get_mut().push_unique(ctrl);
                }
            }
        }
        self.roots_cache.insert(ctrl, root);
    }
}

pub fn discover_network(
    graph: &NetworkGraph,
    controller_coord: &BlockCoord,
    max_nodes: usize,
) -> NetworkRoot {
    let mut root = NetworkRoot::new(*controller_coord);
    root.discovered_max_nodes = max_nodes;

    let Some(controller_machine) = graph.machines.get(controller_coord) else {
        return root;
    };
    if controller_machine.node_type != NodeType::Controller {
        return root;
    }

    if max_nodes == 0 {
        root.truncated = true;
        return root;
    }

    let est = graph.machines.len().min(max_nodes).min(4096);
    let mut queue: VecDeque<(BlockCoord, NodeType)> = VecDeque::with_capacity(est.min(512).max(16));
    let has_wireless = !graph.wireless_links.is_empty();
    let use_subchunks = !graph.subchunks.is_empty() && graph.subchunks.len() <= graph.machines.len();
    root.nodes.reserve(est);

    let mut visited_bits: FxHashMap<(super::types::DimKey, i32, i32, i32), [u64; 64]> =
        FxHashMap::with_capacity_and_hasher(graph.subchunks.len().max(4), Default::default());

    let ctrl = *controller_coord;
    root.register_node(ctrl, controller_machine);
    if use_subchunks {
        let ck = SubchunkGrid::chunk_key(ctrl);
        let li = SubchunkGrid::local_index(ctrl.x, ctrl.y, ctrl.z);
        visited_bits.entry(ck).or_insert([0u64; 64])[li >> 6] |= 1u64 << (li & 63);
    }
    queue.push_back((ctrl, controller_machine.node_type));

    let mut cached_ck: Option<(super::types::DimKey, i32, i32, i32)> = None;
    let mut cached_grid: Option<&SubchunkGrid> = None;

    while let Some((current_coord, current_type)) = queue.pop_front() {
        let n6 = current_coord.neighbors_6();
        let mut candidates = [n6[0], n6[1], n6[2], n6[3], n6[4], n6[5], current_coord];
        let mut cand_len: usize = 6;

        if has_wireless && current_type.is_wireless_transmitter() {
            if let Some(&target_coord) = graph.wireless_links.get(&current_coord) {
                let allows_dim = match current_type {
                    NodeType::AdvancedWirelessTransmitter => true,
                    NodeType::WirelessTransmitter => current_coord.dim == target_coord.dim,
                    _ => false,
                };
                if allows_dim {
                    if let Some(target_machine) = graph.machines.get(&target_coord) {
                        if target_machine.node_type == NodeType::WirelessReceiver {
                            candidates[6] = target_coord;
                            cand_len = 7;
                        }
                    }
                }
            }
        }

        for &next_coord in &candidates[..cand_len] {
            let next_type = if use_subchunks {
                let ck = SubchunkGrid::chunk_key(next_coord);
                let li = SubchunkGrid::local_index(next_coord.x, next_coord.y, next_coord.z);
                let grid_opt = if cached_ck == Some(ck) {
                    cached_grid
                } else {
                    let g = graph.subchunks.get(&ck);
                    cached_ck = Some(ck);
                    cached_grid = g;
                    g
                };
                let Some(grid) = grid_opt else {
                    continue;
                };
                let Some(nt) = grid.cells[li] else {
                    continue;
                };
                let bits = visited_bits.entry(ck).or_insert([0u64; 64]);
                let word = &mut bits[li >> 6];
                let mask = 1u64 << (li & 63);
                if (*word & mask) != 0 {
                    continue;
                }
                *word |= mask;
                nt
            } else {
                if root.nodes.contains(&next_coord) {
                    continue;
                }
                let Some(next_machine) = graph.machines.get(&next_coord) else {
                    continue;
                };
                next_machine.node_type
            };

            if next_type == NodeType::Controller && next_coord != ctrl {
                if !root.conflicting_controllers.contains(&next_coord) {
                    root.conflicting_controllers.push(next_coord);
                }
                continue;
            }

            let propagates = next_type.propagates_network();
            let is_hanging_leaf = matches!(
                next_type,
                NodeType::HangingGrid | NodeType::SwitchingMonitor
            );

            if matches!(
                next_type,
                NodeType::QuantumStorage | NodeType::NetworksDrawer | NodeType::SimpleStorageChest
            ) {
                root.adjacent_storages.push(next_coord);
            }

            if !propagates && !is_hanging_leaf {
                continue;
            }

            let counts = next_type.counts_as_network_node();
            if counts && root.counted_nodes >= max_nodes {
                root.truncated = true;
                return root;
            }

            root.register_node_by_type(next_coord, next_type, graph);

            if propagates {
                queue.push_back((next_coord, next_type));
            }
        }
    }

    if !root.adjacent_storages.is_empty() {
        root.adjacent_storages.sort_unstable();
        root.adjacent_storages.dedup();
    }
    root
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::types::Facing;

    fn coord(x: i32, y: i32, z: i32) -> BlockCoord {
        BlockCoord::new("minecraft:overworld", x, y, z)
    }

    fn nether(x: i32, y: i32, z: i32) -> BlockCoord {
        BlockCoord::new("minecraft:the_nether", x, y, z)
    }

    fn machine(c: BlockCoord, item_id: &str, node_type: NodeType) -> NetworkMachineData {
        NetworkMachineData::new(c, item_id, node_type)
    }

    #[test]
    fn test_bfs_discovery_and_categorization() {
        let mut graph = NetworkGraph::new();
        let ctrl = coord(0, 64, 0);
        let bridge = coord(1, 64, 0);
        let monitor = coord(2, 64, 0);
        let grid = coord(1, 65, 0);
        let hanging = coord(1, 66, 0);
        let storage = coord(3, 64, 0);
        let disconnected = coord(10, 64, 0);

        graph.place_machine(machine(ctrl.clone(), "NTW_CONTROLLER", NodeType::Controller));
        graph.place_machine(machine(bridge.clone(), "NTW_BRIDGE", NodeType::Bridge));
        graph.place_machine(machine(
            monitor.clone(),
            "NTW_STORAGE_MONITOR",
            NodeType::StorageMonitor,
        ));
        graph.place_machine(machine(grid.clone(), "NTW_GRID", NodeType::Grid));
        graph.place_machine(machine(
            hanging.clone(),
            "NTW_HANGING_GRID",
            NodeType::HangingGrid,
        ));
        graph.place_machine(machine(
            storage.clone(),
            "NTW_QUANTUM_STORAGE_1",
            NodeType::QuantumStorage,
        ));
        graph.place_machine(machine(
            disconnected.clone(),
            "NTW_BRIDGE",
            NodeType::Bridge,
        ));

        let root = discover_network(&graph, &ctrl, 100);
        assert_eq!(root.controller, ctrl);
        assert!(!root.truncated);
        assert!(!root.has_conflict());
        assert_eq!(root.counted_nodes, 4);
        assert_eq!(root.nodes.len(), 5);
        assert!(root.contains(&hanging));
        assert!(!root.contains(&storage));
        assert!(!root.contains(&disconnected));
        assert_eq!(root.bridges, vec![bridge]);
        assert_eq!(root.storage_monitors, vec![monitor]);
        assert_eq!(root.grids.len(), 2);
    }

    #[test]
    fn test_max_nodes_cap_truncation() {
        let mut graph = NetworkGraph::new();
        let ctrl = coord(0, 64, 0);
        graph.place_machine(machine(ctrl.clone(), "NTW_CONTROLLER", NodeType::Controller));
        for x in 1..=10 {
            graph.place_machine(machine(coord(x, 64, 0), "NTW_BRIDGE", NodeType::Bridge));
        }

        let root = discover_network(&graph, &ctrl, 5);
        assert!(root.truncated);
        assert_eq!(root.counted_nodes, 5);
        assert_eq!(root.nodes.len(), 5);
    }

    #[test]
    fn test_multi_controller_conflict_detection() {
        let mut graph = NetworkGraph::new();
        let ctrl1 = coord(0, 64, 0);
        let bridge = coord(1, 64, 0);
        let ctrl2 = coord(2, 64, 0);
        let behind_ctrl2 = coord(3, 64, 0);

        graph.place_machine(machine(ctrl1.clone(), "NTW_CONTROLLER", NodeType::Controller));
        graph.place_machine(machine(bridge.clone(), "NTW_BRIDGE", NodeType::Bridge));
        graph.place_machine(machine(ctrl2.clone(), "NTW_CONTROLLER", NodeType::Controller));
        graph.place_machine(machine(
            behind_ctrl2.clone(),
            "NTW_CELL",
            NodeType::Cell,
        ));

        let root = discover_network(&graph, &ctrl1, 100);
        assert!(root.has_conflict());
        assert_eq!(root.conflicting_controllers, vec![ctrl2.clone()]);
        assert!(!root.contains(&ctrl2));
        assert!(!root.contains(&behind_ctrl2));
    }

    #[test]
    fn test_wireless_bridging_same_dim_and_cross_dim() {
        let mut graph = NetworkGraph::new();
        let ctrl = coord(0, 64, 0);
        let tx_basic = coord(1, 64, 0);
        let rx_same = coord(100, 64, 100);
        let cell_same = coord(101, 64, 100);

        let tx_basic_cross = coord(0, 64, 1);
        let rx_nether_blocked = nether(50, 64, 50);

        let tx_adv = coord(-1, 64, 0);
        let rx_nether_ok = nether(10, 64, 10);
        let cell_nether = nether(11, 64, 10);

        graph.place_machine(machine(ctrl.clone(), "NTW_CONTROLLER", NodeType::Controller));
        graph.place_machine(machine(
            tx_basic.clone(),
            "NTW_WIRELESS_TRANSMITTER",
            NodeType::WirelessTransmitter,
        ));
        graph.place_machine(machine(
            rx_same.clone(),
            "NTW_WIRELESS_RECEIVER",
            NodeType::WirelessReceiver,
        ));
        graph.place_machine(machine(cell_same.clone(), "NTW_CELL", NodeType::Cell));

        graph.place_machine(machine(
            tx_basic_cross.clone(),
            "NTW_WIRELESS_TRANSMITTER",
            NodeType::WirelessTransmitter,
        ));
        graph.place_machine(machine(
            rx_nether_blocked.clone(),
            "NTW_WIRELESS_RECEIVER",
            NodeType::WirelessReceiver,
        ));

        graph.place_machine(machine(
            tx_adv.clone(),
            "NTW_ADVANCED_WIRELESS_TRANSMITTER",
            NodeType::AdvancedWirelessTransmitter,
        ));
        graph.place_machine(machine(
            rx_nether_ok.clone(),
            "NTW_WIRELESS_RECEIVER",
            NodeType::WirelessReceiver,
        ));
        graph.place_machine(machine(cell_nether.clone(), "NTW_CELL", NodeType::Cell));

        graph.set_wireless_link(tx_basic.clone(), rx_same.clone());
        graph.set_wireless_link(tx_basic_cross.clone(), rx_nether_blocked.clone());
        graph.set_wireless_link(tx_adv.clone(), rx_nether_ok.clone());

        let root = discover_network(&graph, &ctrl, 100);
        assert!(root.contains(&rx_same));
        assert!(root.contains(&cell_same));
        assert!(!root.contains(&rx_nether_blocked));
        assert!(root.contains(&rx_nether_ok));
        assert!(root.contains(&cell_nether));
        assert_eq!(root.cells.len(), 2);
    }

    #[test]
    fn test_power_pool_deposit_deduct_and_outlets() {
        let mut graph = NetworkGraph::new();
        let ctrl = coord(0, 64, 0);
        let pn1 = coord(1, 64, 0);
        let pn2 = coord(-1, 64, 0);
        let outlet = coord(0, 64, 1);
        let line_outlet = coord(0, 65, 0);

        graph.place_machine(machine(ctrl.clone(), "NTW_CONTROLLER", NodeType::Controller));

        let mut m_pn1 = machine(pn1.clone(), "NTW_POWER_NODE_1", NodeType::PowerNode);
        m_pn1.power_capacity = 1000;
        m_pn1.power_stored = 400;
        graph.place_machine(m_pn1);

        let mut m_pn2 = machine(pn2.clone(), "NTW_POWER_NODE_2", NodeType::PowerNode);
        m_pn2.power_capacity = 2000;
        m_pn2.power_stored = 200;
        graph.place_machine(m_pn2);

        let mut m_outlet = machine(outlet.clone(), "NTW_POWER_OUTLET_1", NodeType::PowerOutlet);
        m_outlet.facing = Facing::South;
        m_outlet.power_rate = 250;
        graph.place_machine(m_outlet);

        let mut m_line = machine(
            line_outlet.clone(),
            "NTW_LINE_POWER_OUTLET",
            NodeType::LinePowerOutlet,
        );
        m_line.facing = Facing::East;
        m_line.power_rate = 150;
        m_line.max_distance = 3;
        graph.place_machine(m_line);

        assert_eq!(graph.aggregate_network_power(&ctrl), (600, 3000));

        assert!(!graph.consume_network_power(&ctrl, 700));
        assert_eq!(graph.aggregate_network_power(&ctrl), (600, 3000));

        assert_eq!(graph.add_network_power(&ctrl, 500), 500);
        assert_eq!(graph.aggregate_network_power(&ctrl), (1100, 3000));

        assert!(graph.consume_network_power(&ctrl, 500));
        assert_eq!(graph.aggregate_network_power(&ctrl), (600, 3000));

        let deliveries = graph.tick_power_outlets(&ctrl);
        assert_eq!(
            deliveries,
            vec![
                (coord(0, 64, 2), 250),
                (coord(1, 65, 0), 150),
                (coord(2, 65, 0), 150),
                (coord(3, 65, 0), 50),
            ]
        );
        assert_eq!(graph.aggregate_network_power(&ctrl), (0, 3000));

        assert_eq!(graph.add_network_power(&ctrl, 3500), 3000);
        assert_eq!(graph.aggregate_network_power(&ctrl), (3000, 3000));
    }

    #[test]
    fn test_cache_invalidation_and_reverse_lookup() {
        let mut graph = NetworkGraph::new();
        let ctrl1 = coord(0, 64, 0);
        let bridge1 = coord(1, 64, 0);
        let ctrl2 = coord(50, 64, 0);
        let bridge2 = coord(51, 64, 0);

        graph.place_machine(machine(ctrl1.clone(), "NTW_CONTROLLER", NodeType::Controller));
        graph.place_machine(machine(bridge1.clone(), "NTW_BRIDGE", NodeType::Bridge));
        graph.place_machine(machine(ctrl2.clone(), "NTW_CONTROLLER", NodeType::Controller));
        graph.place_machine(machine(bridge2.clone(), "NTW_BRIDGE", NodeType::Bridge));

        graph.get_or_discover_root(&ctrl1);
        graph.get_or_discover_root(&ctrl2);

        assert_eq!(graph.controller_for_node(&bridge1), Some(&ctrl1));
        assert_eq!(graph.controller_for_node(&bridge2), Some(&ctrl2));

        let new_cell = coord(2, 64, 0);
        graph.place_machine(machine(new_cell.clone(), "NTW_CELL", NodeType::Cell));

        assert!(graph.get_cached_root(&ctrl1).is_some());
        assert!(graph.get_cached_root(&ctrl1).unwrap().contains(&new_cell));
        assert_eq!(graph.controller_for_node(&new_cell), Some(&ctrl1));
        assert!(graph.get_cached_root(&ctrl2).is_some());
        assert_eq!(graph.controller_for_node(&bridge2), Some(&ctrl2));

        graph.remove_machine(&new_cell);
        assert!(graph.get_cached_root(&ctrl1).is_none());
        assert!(graph.controller_for_node(&bridge1).is_none());
        assert!(graph.get_cached_root(&ctrl2).is_some());
        assert_eq!(graph.controller_for_node(&bridge2), Some(&ctrl2));

        graph.place_machine(machine(new_cell.clone(), "NTW_CELL", NodeType::Cell));
        let root1 = graph.get_or_discover_root(&ctrl1).unwrap();
        assert!(root1.contains(&new_cell));
        assert_eq!(graph.controller_for_node(&new_cell), Some(&ctrl1));

        graph.invalidate_all();
        assert!(graph.get_cached_root(&ctrl1).is_none());
        assert!(graph.get_cached_root(&ctrl2).is_none());
        assert!(graph.controller_for_node(&bridge2).is_none());
    }

    #[test]
    fn test_item_flow_tracker_and_gc() {
        let mut tracker = ItemFlowTracker::new();
        let ctrl1 = coord(0, 64, 0);
        let ctrl2 = coord(10, 64, 0);
        let diamond = ItemKey::vanilla("minecraft:diamond");
        let iron = ItemKey::vanilla("minecraft:iron_ingot");

        tracker.record_in(&ctrl1, diamond.clone(), 64, 1_000);
        tracker.record_out(&ctrl1, diamond.clone(), 16, 1_200);
        tracker.record_in(&ctrl1, iron.clone(), 32, 1_500);

        let diamond_flow = tracker.get_flow(&ctrl1, &diamond).unwrap();
        assert_eq!(diamond_flow.total_in, 64);
        assert_eq!(diamond_flow.total_out, 16);
        assert_eq!(diamond_flow.net_delta(), 48);
        assert_eq!(tracker.get_flows(&ctrl1).len(), 2);

        let removed = tracker.gc(100, 500, 2_000);
        assert_eq!(removed, 1);
        assert!(tracker.get_flow(&ctrl1, &diamond).is_none());
        assert!(tracker.get_flow(&ctrl1, &iron).is_some());

        for i in 0..5 {
            tracker.record_in(&ctrl2, diamond.clone(), 1, 2_000 + i);
        }
        assert_eq!(tracker.event_count(&ctrl2), 5);
        let removed2 = tracker.gc(4, 10_000, 2_010);
        assert_eq!(removed2, 1);
        assert!(tracker.get_flows(&ctrl2).is_empty());
        assert_eq!(tracker.get_flows(&ctrl1).len(), 1);
    }
}
