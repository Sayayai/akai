//! Exhaustive Component Test Suite 2:
//! Cargo (Vacuum anti-loss, SmartGrabber non-double-tick, DueMachine residual drain),
//! ChainTransportEngine (target dedup, RoundRobin),
//! Crafting & Assembly (AutoCrafter non-withhold OutputFull, O(log N) power probe,
//! atomic rollback, AssemblyWorkshop, SmartCraftingGrid),
//! and Live Multi-Tick Engine conservation.

use std::collections::HashMap;

use akai::modules::networks::cargo::{
    ChainMachineKind, ChainTransportEngine, DueMachineState, GrabberConfig, NetworkAccess,
    WorldContainerAccess, is_item_allowed, is_item_allowed_strict, tick_advanced_vacuum,
    tick_due_machine_with_network, tick_grabber_with_config, tick_vacuum,
};
use akai::modules::networks::config::NetworksConfig;
use akai::modules::networks::crafting::{
    AssemblyCardData, AssemblyDriveState, AssemblyWorkshopState, AutoCraftOutcome,
    AutoCrafterState, CraftLimit, CraftingBlueprint, CraftingNetworkAccess, RecipeRegistry, craft_from_grid, decode_blueprint,
    tick_auto_crafter,
};
use akai::modules::networks::storage::{QuantumStorageState, StorageRegistry};
use akai::modules::networks::tick_engine::{VirtualWorldInventories, tick_all_networks};
use akai::modules::networks::topology::NetworkGraph;
use akai::modules::networks::types::{
    BlockCoord, CraftType, Facing, FilterMode, ItemKey, ItemRequest, MatchOption,
    NetworkMachineData, NodeType, StoredItemStack, WorkMode,
};

fn ow(x: i32, y: i32, z: i32) -> BlockCoord {
    BlockCoord::new("minecraft:overworld", x, y, z)
}

struct MockNet {
    items: HashMap<ItemKey, i64>,
    capacity: i64,
    power: i64,
    flow: Vec<(ItemKey, i64)>,
    fail_key: Option<ItemKey>,
}

impl MockNet {
    fn new(power: i64, capacity: i64) -> Self {
        Self {
            items: HashMap::new(),
            capacity,
            power,
            flow: Vec::new(),
            fail_key: None,
        }
    }
    fn total(&self) -> i64 {
        self.items.values().copied().sum()
    }
    fn stock(&self, key: &ItemKey) -> i64 {
        self.items.get(key).copied().unwrap_or(0)
    }
    fn add(&mut self, key: &ItemKey, amt: i64) {
        *self.items.entry(key.clone()).or_insert(0) += amt;
    }
}

impl NetworkAccess for MockNet {
    fn deposit_item(&mut self, key: &ItemKey, amount: i64) -> i64 {
        let free = self.capacity.saturating_sub(self.total()).max(0);
        let add = amount.min(free);
        if add > 0 {
            *self.items.entry(key.clone()).or_insert(0) += add;
        }
        add
    }
    fn withdraw_item(&mut self, req: &ItemRequest) -> i64 {
        let e = self.items.entry(req.key.clone()).or_insert(0);
        let take = req.amount.min(*e);
        *e -= take;
        take
    }
    fn count_item(&self, key: &ItemKey, _m: MatchOption) -> i64 {
        self.stock(key)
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
        self.flow.push((key.clone(), delta));
    }
}

impl CraftingNetworkAccess for MockNet {
    fn count_item(&self, key: &ItemKey) -> i64 {
        self.stock(key)
    }
    fn withdraw_item(&mut self, key: &ItemKey, amount: i64) -> i64 {
        if self.fail_key.as_ref() == Some(key) {
            return 0;
        }
        let e = self.items.entry(key.clone()).or_insert(0);
        let take = amount.min(*e);
        *e -= take;
        take
    }
    fn deposit_item(&mut self, stack: StoredItemStack) -> i64 {
        <Self as NetworkAccess>::deposit_item(self, &stack.key, stack.amount)
    }
    fn available_capacity(&self, _key: &ItemKey) -> i64 {
        self.capacity.saturating_sub(self.total()).max(0)
    }
    fn consume_power(&mut self, amount: i64) -> bool {
        <Self as NetworkAccess>::consume_power(self, amount)
    }
}

#[derive(Default)]
struct MockWorld {
    containers: HashMap<BlockCoord, Vec<StoredItemStack>>,
    dropped: Vec<StoredItemStack>,
}

impl WorldContainerAccess for MockWorld {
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
        let slots = self.containers.get_mut(coord)?;
        for s in slots.iter_mut() {
            if s.amount <= 0 {
                continue;
            }
            if let Some(f) = filter
                && !s.key.matches(f, match_opt)
            {
                continue;
            }
            if blacklist.iter().any(|b| s.key.matches(b, match_opt)) {
                continue;
            }
            let take = max_amount.min(s.amount);
            s.amount -= take;
            return Some(StoredItemStack::new(s.key.clone(), take));
        }
        None
    }
    fn insert_into_container(&mut self, coord: &BlockCoord, key: &ItemKey, amount: i64) -> i64 {
        let Some(slots) = self.containers.get_mut(coord) else {
            return 0;
        };
        if let Some(s) = slots.iter_mut().find(|s| s.key == *key) {
            s.amount += amount;
        } else {
            slots.push(StoredItemStack::new(key.clone(), amount));
        }
        amount
    }
    fn collect_dropped_items(
        &mut self,
        _center: &BlockCoord,
        _radius: i32,
        max_stacks: usize,
    ) -> Vec<StoredItemStack> {
        let n = self.dropped.len().min(max_stacks);
        self.dropped.drain(0..n).collect()
    }
    fn return_dropped_item(&mut self, _center: &BlockCoord, stack: StoredItemStack) {
        self.dropped.push(stack);
    }
    fn cut_block(&mut self, _coord: &BlockCoord) -> Option<ItemKey> {
        None
    }
    fn paste_block(&mut self, _coord: &BlockCoord, _key: &ItemKey) -> bool {
        false
    }
}

#[test]
fn test_vacuum_anti_loss_and_filter_return() {
    let diamond = ItemKey::vanilla("minecraft:diamond");
    let dirt = ItemKey::vanilla("minecraft:dirt");

    let mut net = MockNet::new(1000, 20);
    let mut world = MockWorld::default();
    world.dropped.push(StoredItemStack::new(diamond.clone(), 64));
    let mut vac = NetworkMachineData::new(ow(0, 64, 0), "NTW_VACUUM", NodeType::Vacuum);
    let st = tick_vacuum(&mut vac, &mut net, &mut world);
    assert_eq!(st.items_vacuumed, 20);
    assert_eq!(net.stock(&diamond), 20);
    assert_eq!(world.dropped.len(), 1);
    assert_eq!(world.dropped[0].amount, 44, "Vacuum must return unaccepted remainder");

    let mut net2 = MockNet::new(1000, 1000);
    let mut world2 = MockWorld::default();
    world2.dropped.push(StoredItemStack::new(diamond.clone(), 10));
    world2.dropped.push(StoredItemStack::new(dirt.clone(), 32));
    let mut adv_vac = NetworkMachineData::new(
        ow(0, 64, 0),
        "NTW_EXPANSION_ADVANCED_VACUUM",
        NodeType::AdvancedVacuum,
    );
    adv_vac.filter_mode = FilterMode::Whitelist;
    adv_vac.template_items = vec![Some(diamond.clone())];
    let st2 = tick_advanced_vacuum(&mut adv_vac, &mut net2, &mut world2);
    assert_eq!(st2.items_vacuumed, 10);
    assert_eq!(world2.dropped.len(), 1);
    assert_eq!(world2.dropped[0].key, dirt);
    assert_eq!(world2.dropped[0].amount, 32, "Filtered-out item must not be deleted");
}

#[test]
fn test_smart_grabber_no_double_tick_and_due_machine_residual_drain() {
    let iron = ItemKey::vanilla("minecraft:iron_ingot");
    let mut net = MockNet::new(1000, 1000);
    net.add(&iron, 1);
    let mut world = MockWorld::default();
    world
        .containers
        .insert(ow(1, 64, 0), vec![StoredItemStack::new(iron.clone(), 16)]);

    let mut sg = NetworkMachineData::new(
        ow(0, 64, 0),
        "NTW_EXPANSION_SMART_GRABBER",
        NodeType::SmartGrabber,
    );
    sg.facing = Facing::East;
    sg.tick_interval = 2;
    let cfg = GrabberConfig::from_machine(&sg);
    assert!(cfg.smart_mode);

    let s0 = tick_grabber_with_config(&mut sg, &cfg, &mut net, &mut world);
    assert!(s0.items_grabbed > 0, "SmartGrabber must run on tick 0 without double-skipping");

    let mut due_m = NetworkMachineData::new(ow(10, 64, 0), "NTW_DUE_MACHINE", NodeType::DueMachine);
    due_m.facing = Facing::East;
    let mut due_state = DueMachineState::default();
    due_state.schedule_interval = 10;
    due_state.lanes[0].output = Some(StoredItemStack::new(iron.clone(), 7));
    due_state.tick_counter = 1;
    world.containers.insert(ow(11, 64, 0), vec![]);
    net.flow.clear();
    let _ = tick_due_machine_with_network(&mut due_m, &mut due_state, &mut net, &mut world);
    assert!(due_state.lanes[0].output.is_none(), "Residual output must drain on non-trigger tick");
    assert!(net.flow.is_empty(), "DueMachine container flush must not log bogus negative flow");

    assert!(is_item_allowed(&iron, &[], FilterMode::Whitelist, MatchOption::Exact));
    assert!(!is_item_allowed_strict(&iron, &[], FilterMode::Whitelist, MatchOption::Exact));
}

#[test]
fn test_chain_transport_dedup_and_push() {
    let gold = ItemKey::vanilla("minecraft:gold_ingot");
    let mut net = MockNet::new(10_000, 10_000);
    net.add(&gold, 64);

    let mut world = MockWorld::default();
    let c1 = ow(1, 64, 0);
    world.containers.insert(c1, vec![]);

    let mut engine = ChainTransportEngine::new(ow(0, 64, 0), ChainMachineKind::Pusher, Facing::East);
    engine.work_mode = WorkMode::RoundRobin;
    engine.bound_targets = vec![c1, c1, c1];
    engine.templates = vec![Some(gold.clone())];
    engine.per_target_limit = 8;

    let targets = engine.refresh_targets(1, &world);
    assert_eq!(targets.len(), 1, "Duplicate bound_targets must be deduplicated");

    let st = engine.tick(2, &mut net, &mut world);
    assert_eq!(st.items_pushed, 8);
}

#[test]
fn test_autocrafter_non_withhold_output_full_binary_search_power_and_rollback() {
    let planks = ItemKey::vanilla("minecraft:oak_planks");
    let sticks = ItemKey::vanilla("minecraft:stick");

    let mut grid: [Option<ItemKey>; 9] = Default::default();
    grid[0] = Some(planks.clone());
    grid[3] = Some(planks.clone());
    let bp = CraftingBlueprint { blueprint_id: "bp-sticks".into(), craft_type: CraftType::CraftingTable, inputs: grid.clone(), output: StoredItemStack::new(sticks.clone(), 4) };
    let (_inputs, decoded_out) = decode_blueprint(&bp);
    assert_eq!(decoded_out.amount, 4);

    // 1. Non-withhold mode with residual internal_output and full network must return OutputFull
    let mut net_full = MockNet::new(1000, 0);
    let mut ac = AutoCrafterState::basic(10, false); ac.blueprint = Some(bp.clone());
    ac.advanced = true;
    ac.withhold_mode = false;
    ac.internal_output = Some(StoredItemStack::new(sticks.clone(), 8));
    let out = tick_auto_crafter(&mut ac, &mut net_full);
    assert_eq!(out, AutoCraftOutcome::OutputFull);
    assert_eq!(ac.internal_output.as_ref().unwrap().amount, 8);

    // 2. O(log N) binary-search partial power probe with HUGE craft_limit = 100_000 (power for 7 batches)
    let mut net_pow = MockNet::new(70, 1_000_000);
    net_pow.add(&planks, 200_000);
    let mut ac_big = AutoCrafterState::advanced(10, false, 100_000, 100_000); ac_big.blueprint = Some(bp.clone());
    ac_big.advanced = true;
    ac_big.withhold_mode = false;
    ac_big.blueprint_stack_count = 100_000;
    ac_big.craft_limit = 100_000;
    let out2 = tick_auto_crafter(&mut ac_big, &mut net_pow);
    match out2 {
        AutoCraftOutcome::Crafted { batches, output_amount, power_used } => {
            assert_eq!(batches, 7);
            assert_eq!(output_amount, 28);
            assert_eq!(power_used, 70);
        }
        other => panic!("expected Crafted 7 batches, got {:?}", other),
    }

    // 3. Atomic zero-loss rollback on mid-withdrawal failure
    let mut net_fail = MockNet::new(1000, 1000);
    net_fail.add(&planks, 10);
    net_fail.fail_key = Some(planks.clone());
    let mut ac_rb = AutoCrafterState::basic(10, false); ac_rb.blueprint = Some(bp);
    let _ = tick_auto_crafter(&mut ac_rb, &mut net_fail);
    assert_eq!(net_fail.stock(&planks), 10);

    // 4. Cached craft_from_grid
    let mut net_grid = MockNet::new(1000, 1000);
    net_grid.add(&planks, 8);
    let res = craft_from_grid(&grid, &mut net_grid, 4).expect("craft sticks");
    assert_eq!(res.key, sticks);
    assert_eq!(res.amount, 16);
    assert_eq!(net_grid.stock(&planks), 0);
}

#[test]
fn test_assembly_workshop_and_multi_tick_engine_conservation() {
    let log = ItemKey::vanilla("minecraft:oak_log");
    let planks = ItemKey::vanilla("minecraft:oak_planks");
    let sticks = ItemKey::vanilla("minecraft:stick");

    let mut g_planks: [Option<ItemKey>; 9] = Default::default();
    g_planks[0] = Some(log.clone());
    let bp_planks = CraftingBlueprint { blueprint_id: "bp-planks".into(), craft_type: CraftType::CraftingTable, inputs: g_planks, output: StoredItemStack::new(planks.clone(), 4) };

    let mut g_sticks: [Option<ItemKey>; 9] = Default::default();
    g_sticks[0] = Some(planks.clone());
    g_sticks[3] = Some(planks.clone());
    let bp_sticks = CraftingBlueprint { blueprint_id: "bp-sticks-2".into(), craft_type: CraftType::CraftingTable, inputs: g_sticks, output: StoredItemStack::new(sticks.clone(), 4) };

    let mut drive = AssemblyDriveState::new("drive-1");
    drive.smart_core = true;
    drive.overclock_cores = 1;
    drive.cards.push(AssemblyCardData::new("c-planks", CraftLimit::ExactBatch(4)).with_blueprint(bp_planks).expect("bp_planks"));
    drive.cards.push(AssemblyCardData::new("c-sticks", CraftLimit::StockTarget(8)).with_blueprint(bp_sticks).expect("bp_sticks"));
    let mut ws = AssemblyWorkshopState::new();
    ws.drives.push(drive);

    let mut net = MockNet::new(5000, 5000);
    net.add(&log, 10);
    let mut reports = ws.tick_all_drives(&mut net);
    reports.extend(ws.tick_all_drives(&mut net));
    assert!(reports.iter().map(|r| r.total_batches_crafted).sum::<i64>() >= 1);
    assert!(net.stock(&sticks) >= 8);

    // Live tick_all_networks over 50 ticks verifying zero item loss
    let mut graph = NetworkGraph::new();
    let mut storage = StorageRegistry::new();
    let ctrl = ow(0, 64, 0);
    let qs_c = ow(1, 64, 0);
    graph.place_machine(NetworkMachineData::new(ctrl, "NTW_CONTROLLER", NodeType::Controller));
    let mut q = QuantumStorageState::for_tier(3);
    q.deposit(&log, 1000, MatchOption::Exact, true);
    storage.quantum_storages.insert(qs_c, q);

    let mut world = VirtualWorldInventories::default();
    let cfg = NetworksConfig::default();
    let recipes = RecipeRegistry::with_vanilla_defaults();
    for t in 1..=50 {
        let rep = tick_all_networks(&mut graph, &mut storage, &mut world, &recipes, &cfg, t);
        assert_eq!(rep.controllers_ticked, 1);
    }
    assert_eq!(storage.quantum_storages[&qs_c].amount, 1000);
}
