//! Performance benchmark & stress suite for Akai NetworksExpansion.
//! Run with: `cargo test --release --test e2e_networks_perf -- --nocapture`

use std::time::Instant;

use akai::modules::networks::cargo::{ChainMachineKind, ChainTransportEngine};
use akai::modules::networks::config::NetworksConfig;
use akai::modules::networks::crafting::RecipeRegistry;
use akai::modules::networks::gui::GridSearchEngine;
use akai::modules::networks::items::{all_items, find_item, match_recipe, recipes_for_output};
use akai::modules::networks::persistence::NetworksDatabase;
use akai::modules::networks::storage::{
    CellDriveState, CellState, CellTier, DrawerState, QuantumStorageState, StorageRegistry,
};
use akai::modules::networks::tick_engine::{
    VirtualWorldInventories, flush_runtime_to_db, tick_all_networks,
};
use akai::modules::networks::topology::NetworkGraph;
use akai::modules::networks::types::{
    AccessMode, BlockCoord, CraftType, Facing, ItemKey, ItemRequest, MatchOption,
    NetworkMachineData, NodeType, SortOrder, StoredItemStack, WorkMode,
};

fn ow(x: i32, y: i32, z: i32) -> BlockCoord {
    BlockCoord::new("minecraft:overworld", x, y, z)
}

#[test]
fn bench_networks_hot_paths() {
    println!("\n================ NETWORKS PERFORMANCE BENCHMARK ================");

    // 1. Item & Recipe Catalog Lookups
    let t0 = Instant::now();
    let mut found_hits = 0usize;
    let probe_ids = [
        "NTW_CONTROLLER",
        "NTW_BRIDGE",
        "NTW_QUANTUM_STORAGE_8",
        "NTW_EXPANSION_CELL_UNLIMITED",
        "ntw_remote_4",
        "NTW_EXPANSION_ADVANCED_EXPORT",
        "NON_EXISTENT_ITEM_XYZ",
    ];
    for i in 0..100_000usize {
        if find_item(probe_ids[i % probe_ids.len()]).is_some() {
            found_hits += 1;
        }
    }
    let dt_find_item = t0.elapsed();
    assert!(found_hits > 0);
    println!(
        "[1] find_item (100k lookups):                 {:>8.2} ms",
        dt_find_item.as_secs_f64() * 1000.0
    );

    let t0 = Instant::now();
    let mut rec_hits = 0usize;
    let items = all_items();
    for i in 0..50_000usize {
        let id = items[i % items.len()].id;
        rec_hits += recipes_for_output(id).len();
    }
    let dt_recipes_out = t0.elapsed();
    assert!(rec_hits > 0);
    println!(
        "[2] recipes_for_output (50k lookups):         {:>8.2} ms",
        dt_recipes_out.as_secs_f64() * 1000.0
    );

    let iron = ItemKey::vanilla("minecraft:iron_ingot");
    let redstone = ItemKey::vanilla("minecraft:redstone_block");
    let grid: [Option<ItemKey>; 9] = [
        Some(iron.clone()), Some(iron.clone()), Some(iron.clone()),
        Some(iron.clone()), Some(redstone),     Some(iron.clone()),
        Some(iron.clone()), Some(iron.clone()), Some(iron.clone()),
    ];
    let t0 = Instant::now();
    let mut match_cnt = 0usize;
    for _ in 0..10_000 {
        if match_recipe(CraftType::EnhancedCraftingTable, &grid).is_some() {
            match_cnt += 1;
        }
    }
    let dt_match_recipe = t0.elapsed();
    let _ = match_cnt;
    println!(
        "[3] match_recipe (10k checks):                {:>8.2} ms",
        dt_match_recipe.as_secs_f64() * 1000.0
    );

    // 2. Topology BFS (4,000 nodes x 50 runs)
    let mut graph = NetworkGraph::new();
    let ctrl = ow(0, 64, 0);
    graph.place_machine(NetworkMachineData::new(ctrl.clone(), "NTW_CONTROLLER", NodeType::Controller));
    let mut placed = 0usize;
    'outer: for dx in 0..20 {
        for dz in 0..20 {
            for dy in 0..10 {
                if dx == 0 && dy == 0 && dz == 0 {
                    continue;
                }
                let c = ow(dx, 64 + dy, dz);
                graph.place_machine(NetworkMachineData::new(c, "NTW_BRIDGE", NodeType::Bridge));
                placed += 1;
                if placed >= 3_999 {
                    break 'outer;
                }
            }
        }
    }
    let t0 = Instant::now();
    for _ in 0..50 {
        graph.invalidate_all();
        let root = graph.get_or_discover_root(&ctrl).unwrap();
        assert_eq!(root.counted_nodes, 4_000);
    }
    let dt_bfs = t0.elapsed();
    println!(
        "[4] discover_network BFS (4k nodes x 50):     {:>8.2} ms",
        dt_bfs.as_secs_f64() * 1000.0
    );

    // 3. StorageRegistry (49 storages, 50k deposit/withdraw + 500 all_items)
    let mut storage = StorageRegistry::new();
    let mut access_coords: Vec<(BlockCoord, AccessMode)> = Vec::new();
    for i in 0..32i32 {
        let c = ow(i, 70, 0);
        storage
            .quantum_storages
            .insert(c.clone(), QuantumStorageState::new(i32::MAX as i64, true));
        access_coords.push((c, AccessMode::ReadWrite));
    }
    for i in 0..16i32 {
        let c = ow(i, 70, 1);
        storage
            .drawers
            .insert(c.clone(), DrawerState::from_tier(10).unwrap());
        access_coords.push((c, AccessMode::ReadWrite));
    }
    let drive_c = ow(0, 70, 2);
    let mut drive = CellDriveState::new(None);
    for i in 0..4 {
        let uuid = format!("cell-bench-{i}");
        let mut cell = CellState::new(uuid.clone(), CellTier::T15);
        cell.upgrade_max_types(64, 64);
        storage.cells.insert(uuid.clone(), cell);
        drive.insert_cell(uuid);
    }
    storage.cell_drives.insert(drive_c.clone(), drive);
    access_coords.push((drive_c, AccessMode::ReadWrite));

    let keys: Vec<ItemKey> = (0..64)
        .map(|i| ItemKey::vanilla(format!("minecraft:bench_item_{i}")))
        .collect();

    let t0 = Instant::now();
    for i in 0..25_000usize {
        let k = &keys[i % keys.len()];
        let _ = storage.network_deposit(&access_coords, k, 16, true);
    }
    for i in 0..25_000usize {
        let k = &keys[i % keys.len()];
        let req = ItemRequest::new(k.clone(), 8);
        let _ = storage.network_withdraw(&access_coords, &req);
    }
    let dt_storage_io = t0.elapsed();
    println!(
        "[5] Storage deposit+withdraw (50k ops):       {:>8.2} ms",
        dt_storage_io.as_secs_f64() * 1000.0
    );

    let t0 = Instant::now();
    let mut total_types = 0usize;
    for _ in 0..500 {
        total_types += storage.network_all_items(&access_coords).len();
    }
    let dt_all_items = t0.elapsed();
    assert!(total_types > 0);
    println!(
        "[6] Storage network_all_items (500 calls):    {:>8.2} ms",
        dt_all_items.as_secs_f64() * 1000.0
    );

    // 4. GridSearchEngine (1,000 items x 200 searches)
    let grid_items: Vec<StoredItemStack> = (0..1_000)
        .map(|i| {
            let mut k = ItemKey::vanilla(format!("minecraft:stone_brick_{i}"));
            k.display_name = Some(std::sync::Arc::from(format!("§a量子钻石核心 #{i}")));
            k.recompute_fingerprint();
            StoredItemStack::new(k, (i as i64 + 1) * 10)
        })
        .collect();
    let search_engine = GridSearchEngine::new(true);
    let t0 = Instant::now();
    let mut matched_sum = 0usize;
    for i in 0..200 {
        let q = if i % 2 == 0 { "lzzs" } else { "stone_brick_5" };
        let out = search_engine.filter_and_sort(&grid_items, Some(q), SortOrder::Alphabetical);
        matched_sum += out.len();
    }
    let dt_grid_search = t0.elapsed();
    assert!(matched_sum > 0);
    println!(
        "[7] GridSearchEngine (1k items x 200):        {:>8.2} ms",
        dt_grid_search.as_secs_f64() * 1000.0
    );

    // 5. SQLite flush_runtime_to_db (200 machines + 32 quantums + 16 drawers + 4 cells x 5 flushes)
    let mut db_graph = NetworkGraph::new();
    db_graph.place_machine(NetworkMachineData::new(ow(0, 64, 0), "NTW_CONTROLLER", NodeType::Controller));
    for i in 1..200i32 {
        db_graph.place_machine(NetworkMachineData::new(ow(i, 64, 0), "NTW_BRIDGE", NodeType::Bridge));
    }
    let db = NetworksDatabase::open_in_memory().unwrap();
    let t0 = Instant::now();
    for _ in 0..5 {
        flush_runtime_to_db(&db, &db_graph, &storage).unwrap();
    }
    let dt_sqlite_flush = t0.elapsed();
    println!(
        "[8] SQLite flush_runtime_to_db (252 rows x5): {:>8.2} ms",
        dt_sqlite_flush.as_secs_f64() * 1000.0
    );

    // 6. Live tick_all_networks (200 ticks on active cargo + power + chain network)
    let mut tick_graph = NetworkGraph::new();
    let mut tick_storage = StorageRegistry::new();
    let mut world_invs = VirtualWorldInventories::new();
    let recipes = RecipeRegistry::with_vanilla_defaults();
    let cfg = NetworksConfig::default();

    let tctrl = ow(0, 64, 0);
    tick_graph.place_machine(NetworkMachineData::new(tctrl.clone(), "NTW_CONTROLLER", NodeType::Controller));
    let mut cap = NetworkMachineData::new(ow(1, 64, 0), "NTW_CAPACITOR_1", NodeType::PowerNode);
    cap.power_capacity = 10_000_000;
    cap.power_stored = 10_000_000;
    tick_graph.place_machine(cap);

    let qpos = ow(2, 64, 0);
    let mut qm = NetworkMachineData::new(qpos.clone(), "NTW_QUANTUM_STORAGE_8", NodeType::QuantumStorage);
    qm.facing = Facing::East;
    tick_graph.place_machine(qm);
    let mut qs = QuantumStorageState::new(i32::MAX as i64, true);
    let diamond = ItemKey::vanilla("minecraft:diamond");
    qs.deposit(&diamond, 100_000, MatchOption::Exact, true);
    tick_storage.quantum_storages.insert(qpos, qs);

    for i in 0..10i32 {
        let bpos = ow(i, 64, 1);
        tick_graph.place_machine(NetworkMachineData::new(bpos, "NTW_BRIDGE", NodeType::Bridge));
        let ppos = ow(i, 64, 2);
        let mut pm = NetworkMachineData::new(ppos.clone(), "NTW_PUSHER", NodeType::Pusher);
        pm.facing = Facing::South;
        pm.template_items.push(Some(diamond.clone()));
        tick_graph.place_machine(pm);
        let chest_pos = ow(i, 64, 3);
        world_invs.containers.insert(chest_pos, Vec::new());
    }

    let chain_pos = ow(0, 65, 0);
    let cm = NetworkMachineData::new(chain_pos.clone(), "NTW_EXPANSION_CHAIN_PUSHER", NodeType::ChainPusher);
    tick_graph.place_machine(cm);
    let mut ce = ChainTransportEngine::new(chain_pos.clone(), ChainMachineKind::Pusher, Facing::South);
    ce.work_mode = WorkMode::Balanced;
    ce.bound_targets.push(ow(0, 64, 3));
    ce.bound_targets.push(ow(1, 64, 3));
    world_invs.chain_engines.insert(chain_pos, ce);

    let t0 = Instant::now();
    for tick in 1..=200u64 {
        let _ = tick_all_networks(
            &mut tick_graph,
            &mut tick_storage,
            &mut world_invs,
            &recipes,
            &cfg,
            tick as i64 * 50,
        );
    }
    let dt_ticks = t0.elapsed();
    println!(
        "[9] tick_all_networks (200 ticks, 24 nodes): {:>8.2} ms",
        dt_ticks.as_secs_f64() * 1000.0
    );
    println!("================================================================\n");
}

#[test]
fn bench_mega_storage_and_multistage_crafting() {
    use akai::modules::networks::crafting::{
        AssemblyCardData, AssemblyDriveState, AssemblyWorkshopState, CraftLimit,
        CraftingBlueprint, CraftingNetworkAccess,
    };
    use akai::modules::networks::tick_engine::flush_dirty_runtime_to_db;

    println!("\n================ MEGA-STORAGE + MULTI-STAGE CRAFTING ================");

    // [10] Mega-Storage: 256 Quantum Storages + 64 Drawers + 8 CellDrives (328 storages), 50k ops
    let mut mega_storage = StorageRegistry::new();
    let mut mega_coords: Vec<(BlockCoord, AccessMode)> = Vec::new();
    for i in 0..256i32 {
        let c = ow(i, 80, 0);
        mega_storage
            .quantum_storages
            .insert(c, QuantumStorageState::new(i32::MAX as i64, true));
        mega_coords.push((c, AccessMode::ReadWrite));
    }
    for i in 0..64i32 {
        let c = ow(i, 80, 1);
        mega_storage
            .drawers
            .insert(c, DrawerState::from_tier(10).unwrap());
        mega_coords.push((c, AccessMode::ReadWrite));
    }
    let mega_keys: Vec<ItemKey> = (0..256)
        .map(|i| ItemKey::vanilla(format!("minecraft:mega_item_{i}")))
        .collect();
    // Seed each of the 256 quantum storages with its own distinct item
    for (i, k) in mega_keys.iter().enumerate() {
        if let Some(qs) = mega_storage.quantum_storages.get_mut(&ow(i as i32, 80, 0)) {
            qs.deposit(k, 1_000, MatchOption::Exact, true);
        }
    }
    let t0 = Instant::now();
    for i in 0..25_000usize {
        let k = &mega_keys[i % mega_keys.len()];
        let _ = mega_storage.network_deposit(&mega_coords, k, 16, true);
    }
    for i in 0..25_000usize {
        let k = &mega_keys[i % mega_keys.len()];
        let req = ItemRequest::new(k.clone(), 8);
        let _ = mega_storage.network_withdraw(&mega_coords, &req);
    }
    let dt_mega_io = t0.elapsed();
    println!(
        "[10] Mega-Storage 328 backends (50k ops):     {:>8.2} ms",
        dt_mega_io.as_secs_f64() * 1000.0
    );

    // [11] 5-Stage Cascaded DAG Crafting in a SINGLE tick (registered in reverse order!)
    struct BenchNet(akai::modules::networks::types::FxHashMap<ItemKey, i64>);
    impl CraftingNetworkAccess for BenchNet {
        fn count_item(&self, key: &ItemKey) -> i64 {
            *self.0.get(key).unwrap_or(&0)
        }
        fn withdraw_item(&mut self, key: &ItemKey, amount: i64) -> i64 {
            let e = self.0.entry(key.clone()).or_insert(0);
            let take = (*e).min(amount);
            *e -= take;
            take
        }
        fn deposit_item(&mut self, stack: StoredItemStack) -> i64 {
            let amt = stack.amount;
            *self.0.entry(stack.key).or_insert(0) += amt;
            amt
        }
        fn available_capacity(&self, _: &ItemKey) -> i64 {
            1_000_000
        }
        fn consume_power(&mut self, _: i64) -> bool {
            true
        }
    }

    let stages: Vec<ItemKey> = (0..=5)
        .map(|s| ItemKey::vanilla(format!("minecraft:tier_{s}_core")))
        .collect();
    let mut ws = AssemblyWorkshopState::new();
    // Push drives in REVERSE dependency order (Stage 5 -> Stage 1) to verify DAG topological sort!
    for s in (1..=5).rev() {
        let mut grid: [Option<ItemKey>; 9] = Default::default();
        grid[0] = Some(stages[s - 1].clone());
        grid[1] = Some(stages[s - 1].clone());
        let bp = CraftingBlueprint {
            blueprint_id: format!("bp-tier-{s}"),
            craft_type: CraftType::CraftingTable,
            inputs: grid,
            output: StoredItemStack::new(stages[s].clone(), 1),
        };
        let mut drv = AssemblyDriveState::new(format!("drv-{s}"));
        drv.overclock_cores = 4; // 16x speed
        drv.cards.push(
            AssemblyCardData::new(format!("card-{s}"), CraftLimit::StockTarget(16))
                .with_blueprint(bp)
                .unwrap(),
        );
        ws.drives.push(drv);
    }
    let mut net = BenchNet(Default::default());
    net.0.insert(stages[0].clone(), 100_000);
    let t0 = Instant::now();
    let _reports = ws.tick_all_drives(&mut net);
    let dt_dag = t0.elapsed();
    // Because DAG topological sort ran Stage 1 -> 2 -> 3 -> 4 -> 5 in ONE tick, Stage 5 is produced immediately!
    let t5_stock = *net.0.get(&stages[5]).unwrap_or(&0);
    assert!(t5_stock >= 1, "5-stage reverse-registered DAG must produce Tier 5 in 1 tick! got {t5_stock}");
    println!(
        "[11] 5-Stage DAG Cascade (1 tick -> T5={:>2}):  {:>8.2} ms",
        t5_stock,
        dt_dag.as_secs_f64() * 1000.0
    );

    // [12] Incremental Dirty SQLite Flush vs Full Flush on 1,000-node mega-base (10 dirty rows x 5)
    let mut big_graph = NetworkGraph::new();
    big_graph.place_machine(NetworkMachineData::new(ow(0, 64, 0), "NTW_CONTROLLER", NodeType::Controller));
    for i in 1..1_000i32 {
        big_graph.place_machine(NetworkMachineData::new(ow(i, 64, 0), "NTW_BRIDGE", NodeType::Bridge));
    }
    let db = NetworksDatabase::open_in_memory().unwrap();
    flush_runtime_to_db(&db, &big_graph, &mega_storage).unwrap();
    big_graph.clear_dirty();
    mega_storage.clear_dirty();

    let t0 = Instant::now();
    for round in 0..5 {
        for j in 0..10usize {
            let k = &mega_keys[(round * 10 + j) % mega_keys.len()];
            mega_storage.network_deposit(&mega_coords, k, 4, true);
        }
        let written = flush_dirty_runtime_to_db(&db, &mut big_graph, &mut mega_storage).unwrap();
        assert_eq!(written, 10);
    }
    let dt_dirty = t0.elapsed();
    println!(
        "[12] Incremental Dirty SQLite (10/1320 x 5):  {:>8.2} ms",
        dt_dirty.as_secs_f64() * 1000.0
    );

    // [13] O(1) Incremental Topology Attach: 1,000 new bridges onto a live 4,000-node cached network
    let mut inc_graph = NetworkGraph::new();
    let ictrl = ow(0, 64, 0);
    inc_graph.place_machine(NetworkMachineData::new(ictrl, "NTW_CONTROLLER", NodeType::Controller));
    let mut cnt = 0;
    'inc_seed: for dx in 0..20 {
        for dz in 0..20 {
            for dy in 0..10 {
                if dx == 0 && dy == 0 && dz == 0 { continue; }
                inc_graph.place_machine(NetworkMachineData::new(ow(dx, 64 + dy, dz), "NTW_BRIDGE", NodeType::Bridge));
                cnt += 1;
                if cnt >= 3_999 { break 'inc_seed; }
            }
        }
    }
    assert_eq!(inc_graph.get_or_discover_root(&ictrl).unwrap().counted_nodes, 4_000);
    let t0 = Instant::now();
    for step in 0..1_000i32 {
        inc_graph.place_machine(NetworkMachineData::new(ow(20 + step, 64, 0), "NTW_BRIDGE", NodeType::Bridge));
    }
    let dt_inc_attach = t0.elapsed();
    assert_eq!(inc_graph.get_or_discover_root(&ictrl).unwrap().counted_nodes, 5_000);
    println!(
        "[13] O(1) Incremental Attach (1k on 4k net):  {:>8.2} ms",
        dt_inc_attach.as_secs_f64() * 1000.0
    );

    // [14] Paginated GridSearchEngine::filter_and_sort_page (10,000 items x 200 pages of 45 slots!)
    let mega_grid_items: Vec<StoredItemStack> = (0..10_000)
        .map(|i| {
            let mut k = ItemKey::vanilla(format!("minecraft:mega_block_{i}"));
            k.display_name = Some(std::sync::Arc::from(format!("§b量子核心组件 #{i}")));
            k.recompute_fingerprint();
            StoredItemStack::new(k, (i as i64 + 1) * 5)
        })
        .collect();
    let se = GridSearchEngine::new(true);
    // Warm up meta cache once (simulating steady-state server)
    let _ = se.filter_and_sort_page(&mega_grid_items, Some("lzhx"), SortOrder::Alphabetical, 0, 45);
    let t0 = Instant::now();
    let mut page_sum = 0usize;
    for i in 0..200 {
        let q = if i % 2 == 0 { "lzhx" } else { "mega_block_5" };
        let (page_items, _tot) = se.filter_and_sort_page(&mega_grid_items, Some(q), SortOrder::Alphabetical, i % 5, 45);
        page_sum += page_items.len();
    }
    let dt_page = t0.elapsed();
    assert!(page_sum > 0);
    println!(
        "[14] Paginated GridSearch (10k items x 200):  {:>8.2} ms",
        dt_page.as_secs_f64() * 1000.0
    );

    // [15] O(1) Epoch-Cached network_all_items_cached (328 storages x 500 calls)
    let t0 = Instant::now();
    let mut cached_len = 0usize;
    for _ in 0..500 {
        cached_len += mega_storage.network_all_items_cached(&mega_coords).len();
    }
    let dt_cached_all = t0.elapsed();
    assert_eq!(cached_len, 256 * 500);
    println!(
        "[15] Cached network_all_items (328x500):      {:>8.2} ms",
        dt_cached_all.as_secs_f64() * 1000.0
    );
    println!("=====================================================================\n");
}
