//! Exhaustive Component Test Suite 1:
//! Core Config Toggle & Hot-Reload, Types (DimKey/BlockCoord/ItemKey FNV-1a),
//! Items/Recipes Catalog (318+ items, 316+ recipes), Topology & Power,
//! Storage & CellNet (all 9 backends, anti-dupe, two-pass void_excess),
//! and SQLite WAL Persistence (batched flush, atomic backup, all 10 ne_* tables).

use std::collections::HashSet;

use akai::modules::networks::NetworksModule;
use akai::modules::networks::config::NetworksConfig;
use akai::modules::networks::items::{
    ItemCategory, all_items, all_recipes, find_item, items_by_category, match_recipe,
    recipes_for_output,
};
use akai::modules::networks::persistence::{
    BlueprintRecord, NetworksDatabase, now_epoch_secs,
};
use akai::modules::networks::storage::{
    CELL_DRIVE_MAX_CELLS, CELL_MAX_ITEM_NBT_BYTES, CellAcceptRules, CellDriveState, CellState,
    CellTier, DrawerState, EnderChannelState, EnderDriveState, NetworkCellState,
    QUANTUM_TIER_LIMITS, QuantumStorageState, SimpleStorageChestState, StorageRegistry,
    StorageUnitType, VanillaContainerSnapshot, convert_cell_to_quantums, is_quantum_storage_item,
    transfer_cell_to_drawer, transfer_cell_to_quantum, transfer_drawer_to_cell,
    transfer_quantum_to_cell,
};
use akai::modules::networks::tick_engine::{flush_runtime_to_db, hydrate_runtime_from_db};
use akai::modules::networks::topology::{ItemFlowTracker, NetworkGraph};
use akai::modules::networks::types::{
    AccessMode, BlockCoord, CraftType, DimKey, Facing, ItemKey, MatchOption, NetworkMachineData,
    NodeType, StoredItemStack,
};

fn ow(x: i32, y: i32, z: i32) -> BlockCoord {
    BlockCoord::new("minecraft:overworld", x, y, z)
}

fn nether(x: i32, y: i32, z: i32) -> BlockCoord {
    BlockCoord::new("minecraft:the_nether", x, y, z)
}

#[test]
fn test_config_toggle_sanitize_and_hot_reload_lifecycle() {
    let toml_disabled = r#"
[networks]
enabled = false
max_nodes_per_network = 0
tick_interval_ticks = 0
record_gc_threshold = 999999999
record_gc_deadline_ms = 999999999
[networks.chain]
cache_ttl_ticks = 999999
idle_ttl_ticks = 999999
[networks.cellnet_storage]
backup_keep = 999
"#;
    let tmp_cfg_dir = std::env::temp_dir().join(format!("akai_cfg_san_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&tmp_cfg_dir);
    std::fs::write(tmp_cfg_dir.join("akai.toml"), toml_disabled).unwrap();
    let cfg_mgr = akai::config::ConfigManager::load_or_create(tmp_cfg_dir.join("akai.toml")).expect("load cfg");
    let cfg = cfg_mgr.snapshot();
    let _ = std::fs::remove_dir_all(&tmp_cfg_dir);
    assert!(!cfg.networks.enabled);
    
    assert_eq!(cfg.networks.max_nodes_per_network, 8_000);
    assert_eq!(cfg.networks.tick_interval_ticks, 10);
    assert_eq!(cfg.networks.cellnet_storage.backup_keep, 100);
    assert_eq!(cfg.networks.chain.cache_ttl_ticks, 12_000);
    assert_eq!(cfg.networks.chain.idle_ttl_ticks, 72_000);
    assert_eq!(cfg.networks.record_gc_threshold, 10_000_000);
    assert_eq!(cfg.networks.record_gc_deadline_ms, 86_400_000);

    let tmp_dir = std::env::temp_dir().join(format!(
        "akai_toggle_test_{}_{}",
        std::process::id(),
        now_epoch_secs()
    ));
    let _ = std::fs::create_dir_all(&tmp_dir);

    let module = NetworksModule::new();
    let mut ncfg = NetworksConfig::default();
    ncfg.enabled = false;
    module.on_server_started(Some(&tmp_dir), &tmp_dir, &ncfg);
    assert!(!module.is_db_open(), "DB must stay closed when started disabled");

    // Hot-reload false -> true
    ncfg.enabled = true;
    module.on_config_reloaded(&ncfg);
    assert!(module.is_db_open(), "DB must open cleanly on hot-reload false -> true");
    assert!(tmp_dir.join("networks.db").exists());

    // Hot-reload true -> false
    ncfg.enabled = false;
    module.on_config_reloaded(&ncfg);
    assert!(!module.is_db_open(), "DB must close cleanly on hot-reload true -> false");

    // Hot-reload false -> true again
    ncfg.enabled = true;
    module.on_config_reloaded(&ncfg);
    assert!(module.is_db_open());

    module.on_server_stopping();
    assert!(!module.is_db_open());
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn test_types_dimkey_copy_coord_and_itemkey_fnv1a_determinism() {
    let d1 = DimKey::from("minecraft:overworld");
    let d2 = DimKey::from("minecraft:overworld");
    assert_eq!(d1, d2);
    assert_eq!(&*d1, "minecraft:overworld");

    let custom_dim = DimKey::from("custom:void_realm");
    assert_eq!(custom_dim.as_str(), "custom:void_realm");

    let edge = BlockCoord::new("minecraft:overworld", i32::MAX, i32::MIN, 0);
    assert_eq!(edge.offset(Facing::East, 10).x, i32::MAX);
    assert_eq!(edge.offset(Facing::Down, 10).y, i32::MIN);
    assert_eq!(edge.neighbors_6().len(), 6);

    let k1 = ItemKey::custom("minecraft:chest", "NTW_CONTROLLER", Some("控制器".into()));
    let k2 = ItemKey::custom("minecraft:chest", "NTW_CONTROLLER", Some("控制器".into()));
    assert_eq!(k1.fingerprint, k2.fingerprint);
    assert_ne!(k1.fingerprint, 0);

    let json_zero_fp = r#"{"item_id":"minecraft:chest","custom_item_id":"NTW_CONTROLLER","display_name":"控制器","fingerprint":0}"#;
    let deserialized: ItemKey = serde_json::from_str(json_zero_fp).expect("deserialize");
    assert_eq!(deserialized.fingerprint, k1.fingerprint);
    assert_eq!(deserialized, k1);

    let upper = ItemKey::custom("minecraft:stone", "NTW_BRIDGE", None);
    let lower = ItemKey::custom("minecraft:dirt", "ntw_bridge", None);
    assert!(upper.matches(&lower, MatchOption::CustomIdOrMaterial));
    assert!(!upper.matches(&lower, MatchOption::Exact));
}

#[test]
fn test_items_catalog_aliases_categories_and_recipes() {
    let items = all_items();
    let recipes = all_recipes();
    assert!(items.len() >= 318, "expected >=318 items, got {}", items.len());
    assert!(recipes.len() >= 316, "expected >=316 recipes, got {}", recipes.len());

    for cat in ItemCategory::ALL {
        let cat_items = items_by_category(cat);
        assert!(!cat_items.is_empty(), "category {:?} should not be empty", cat);
    }

    for alias in [
        "NTW_REMOTE_4",
        "NTW_ADMIN_DEBUGGER",
        "NTW_EXPANSION_COLLECT_RUNE",
        "NTW_RAKE",
        "ntw_controller",
        "NTW_EXPANSION_DRAWER_1",
        "NTW_EXPANSION_DRAWER_13",
    ] {
        assert!(find_item(alias).is_some(), "alias {} must resolve", alias);
    }

    let ctrl_recipes = recipes_for_output("NTW_CONTROLLER");
    assert!(!ctrl_recipes.is_empty());
    let r = ctrl_recipes[0];
    let grid: [Option<ItemKey>; 9] = r.ingredients.map(|s| {
        if s.is_empty() { None } else if let Some(def) = find_item(s) { Some(akai::modules::networks::items::to_item_key(def, false)) } else { Some(ItemKey::vanilla(s)) }
    });
    let matched = match_recipe(r.craft_type, &grid);
    assert!(matched.is_some());
    assert_eq!(matched.unwrap().output_id, "NTW_CONTROLLER");
}

#[test]
fn test_topology_bfs_multi_controller_wireless_flow_gc_and_power() {
    let mut graph = NetworkGraph::new();
    let c1 = ow(0, 64, 0);
    let c2 = ow(10, 64, 0);
    graph.place_machine(NetworkMachineData::new(c1, "NTW_CONTROLLER", NodeType::Controller));
    graph.place_machine(NetworkMachineData::new(c2, "NTW_CONTROLLER", NodeType::Controller));

    for x in 1..=9 {
        graph.place_machine(NetworkMachineData::new(ow(x, 64, 0), "NTW_BRIDGE", NodeType::Bridge));
    }
    let r1 = graph.get_or_discover_root_with_limit(&c1, 100).unwrap().clone();
    assert!(r1.conflicting_controllers.contains(&c2));
    assert_eq!(r1.discovered_max_nodes, 100);

    let r1_trunc = graph.get_or_discover_root_with_limit(&c1, 5).unwrap().clone();
    assert!(r1_trunc.truncated);
    assert_eq!(r1_trunc.counted_nodes, 5);
    assert_eq!(r1_trunc.discovered_max_nodes, 5);

    let tx_basic = ow(0, 65, 0);
    let tx_adv = ow(0, 66, 0);
    let rx_nether = nether(50, 64, 50);
    graph.place_machine(NetworkMachineData::new(tx_basic, "NTW_WIRELESS_TRANSMITTER", NodeType::WirelessTransmitter));
    graph.place_machine(NetworkMachineData::new(tx_adv, "NTW_EXPANSION_ADVANCED_WIRELESS_TRANSMITTER", NodeType::AdvancedWirelessTransmitter));
    graph.place_machine(NetworkMachineData::new(rx_nether, "NTW_WIRELESS_RECEIVER", NodeType::WirelessReceiver));

    graph.set_wireless_link(tx_basic, rx_nether);
    let r_no_jump = graph.get_or_discover_root_with_limit(&c1, 100).unwrap().clone();
    assert!(!r_no_jump.nodes.contains(&rx_nether));

    graph.set_wireless_link(tx_adv, rx_nether);
    let r_jump = graph.get_or_discover_root_with_limit(&c1, 100).unwrap().clone();
    assert!(r_jump.nodes.contains(&rx_nether));

    let pnode = ow(0, 63, 0);
    let mut pm = NetworkMachineData::new(pnode, "NTW_POWER_NODE_1", NodeType::PowerNode);
    pm.power_capacity = 5000;
    pm.power_stored = 1000;
    graph.place_machine(pm);

    let lpo = ow(-1, 64, 0);
    let mut lm = NetworkMachineData::new(lpo, "NTW_EXPANSION_LINE_POWER_OUTLET", NodeType::LinePowerOutlet);
    lm.facing = Facing::West;
    lm.power_rate = 10;
    lm.max_distance = 500;
    graph.place_machine(lm);

    assert_eq!(graph.add_network_power(&c1, 10_000), 4000);
    assert_eq!(graph.aggregate_network_power(&c1), (5000, 5000));
    let deliveries = graph.tick_power_outlets(&c1);
    assert_eq!(deliveries.len(), 64, "LinePowerOutlet must clamp distance to 64");

    let mut tracker = ItemFlowTracker::new();
    let d = ItemKey::vanilla("minecraft:diamond");
    tracker.record_in(&c1, d.clone(), 64, 1000);
    tracker.record_out(&c1, d.clone(), 16, 1001);
    let stats = tracker.get_flows(&c1);
    assert_eq!(stats.len(), 1);
    assert_eq!(stats[0].total_in - stats[0].total_out, 48);
    tracker.gc(20_000, 1, 5_000);
    assert!(tracker.get_flows(&c1).is_empty());
}

#[test]
fn test_storage_all_9_backends_anti_dupe_and_two_pass_void_excess() {
    let diamond = ItemKey::vanilla("minecraft:diamond");
    let emerald = ItemKey::vanilla("minecraft:emerald");

    for (tier, &expected) in QUANTUM_TIER_LIMITS.iter().enumerate() {
        let qs = QuantumStorageState::for_tier(tier as u8);
        assert_eq!(qs.limit, expected);
    }
    let mut adv_qs = QuantumStorageState::advanced(1000);
    assert_eq!(adv_qs.deposit(&diamond, 600, MatchOption::Exact, true), 600);
    assert!(adv_qs.set_custom_limit(200));
    assert_eq!(adv_qs.limit, 600, "set_custom_limit must not drop below stored amount");

    let qs_item = ItemKey::custom("minecraft:chest", "NTW_QUANTUM_STORAGE_1", None);
    assert!(is_quantum_storage_item(&qs_item));
    assert_eq!(adv_qs.deposit(&qs_item, 1, MatchOption::Exact, true), 0);

    let mut used_cell = ItemKey::custom("minecraft:chest", "NTW_EXPANSION_CELL_1", None);
    used_cell.nbt_bytes = vec![1, 2, 3];
    assert!(CellAcceptRules::is_used_cell(&used_cell));
    assert!(!CellAcceptRules::can_accept(&used_cell));

    let mut drive_item = ItemKey::custom("minecraft:chest", "NTW_EXPANSION_CELL_DRIVE", None);
    drive_item.nbt_bytes = vec![1, 2, 3];
    assert!(!CellAcceptRules::is_used_cell(&drive_item));
    assert!(CellAcceptRules::can_accept(&drive_item));

    let mut oversized = ItemKey::vanilla("minecraft:written_book");
    oversized.nbt_bytes = vec![0u8; CELL_MAX_ITEM_NBT_BYTES + 1];
    assert!(CellAcceptRules::is_nbt_oversized(&oversized));
    assert!(!CellAcceptRules::can_accept(&oversized));

    let mut inf_cell = CellState::new("cell-inf", CellTier::Unlimited);
    inf_cell.upgrade_max_types(usize::MAX, usize::MAX);
    assert_eq!(inf_cell.max_total_amount, i64::MAX);
    assert_eq!(inf_cell.deposit(&diamond, 1000, MatchOption::Exact), 1000);

    let mut reg = StorageRegistry::new();
    let q_coord = ow(1, 64, 0);
    let d_coord = ow(2, 64, 0);
    let c_coord = ow(3, 64, 0);
    let e_coord = ow(4, 64, 0);
    let nc_coord = ow(5, 64, 0);
    let sc_coord = ow(6, 64, 0);
    let vc_coord = ow(7, 64, 0);

    let mut q_void = QuantumStorageState::new(64, false);
    q_void.void_excess = true;
    q_void.deposit(&diamond, 64, MatchOption::Exact, true);
    reg.quantum_storages.insert(q_coord, q_void);

    let drawer = DrawerState::new(StorageUnitType::Tiny);
    reg.drawers.insert(d_coord, drawer);

    let access = vec![
        (q_coord, AccessMode::ReadWrite),
        (d_coord, AccessMode::ReadWrite),
        (q_coord, AccessMode::ReadWrite),
    ];

    let accepted = reg.network_deposit(&access, &diamond, 300, true);
    assert_eq!(accepted, 300);
    assert_eq!(reg.quantum_storages[&q_coord].amount, 64);
    assert_eq!(reg.drawers[&d_coord].count_of(&diamond, MatchOption::Exact), 256);

    assert_eq!(reg.network_count(&access, &diamond, MatchOption::Exact), 320);
    let all = reg.network_all_items(&access);
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].amount, 320);
    assert_eq!(reg.count_distinct_item_types(&access), 1);

    let mut drive = CellDriveState::new(Some("owner-1".into()));
    for i in 0..CELL_DRIVE_MAX_CELLS {
        assert!(drive.insert_cell(format!("cell-{i}")));
    }
    assert!(!drive.insert_cell("cell-overflow"));
    reg.cell_drives.insert(c_coord, drive);

    let mut shared_cell = CellState::new("shared-1", CellTier::T4);
    shared_cell.deposit(&emerald, 500, MatchOption::Exact);
    reg.cells.insert("shared-1".into(), shared_cell);
    let mut ch = EnderChannelState::new("ch-main");
    ch.insert_cell("shared-1");
    reg.ender_channels.insert("ch-main".into(), ch);
    reg.ender_drives.insert(e_coord, EnderDriveState::new(Some("ch-main".into()), None));
    reg.ender_drives.insert(ow(4, 65, 0), EnderDriveState::new(Some("ch-main".into()), None));

    reg.network_cells.insert(nc_coord, NetworkCellState::new());
    reg.simple_chests.insert(sc_coord, SimpleStorageChestState::new());
    reg.vanilla_containers.insert(vc_coord, VanillaContainerSnapshot::new(27));

    let full_access = vec![
        (e_coord, AccessMode::ReadWrite),
        (ow(4, 65, 0), AccessMode::ReadWrite),
        (nc_coord, AccessMode::ReadWrite),
        (sc_coord, AccessMode::ReadWrite),
        (vc_coord, AccessMode::ReadWrite),
    ];
    assert_eq!(reg.network_count(&full_access, &emerald, MatchOption::Exact), 500);

    let mut q_src = QuantumStorageState::for_tier(2);
    q_src.deposit(&diamond, 1000, MatchOption::Exact, true);
    let mut c_mid = CellState::new("conv-cell", CellTier::T5);
    c_mid.upgrade_max_types(4, 64);
    let mut d_dst = DrawerState::new(StorageUnitType::Medium);

    assert_eq!(transfer_quantum_to_cell(&mut q_src, &mut c_mid, Some(1000)), 1000);
    assert_eq!(q_src.amount, 0);
    assert_eq!(transfer_cell_to_drawer(&mut c_mid, &mut d_dst, Some(&diamond), None), 1000);
    assert_eq!(transfer_drawer_to_cell(&mut d_dst, &mut c_mid, Some(&diamond), None), 1000);
    assert_eq!(transfer_cell_to_quantum(&mut c_mid, &mut q_src, &diamond, Some(400), true), 400);
    let out_qs = convert_cell_to_quantums(&mut c_mid, 250, true);
    assert_eq!(out_qs.len(), 3);
    assert_eq!(out_qs.iter().map(|q| q.amount).sum::<i64>() + q_src.amount, 1000);
}

#[test]
fn test_persistence_all_10_tables_batched_flush_and_atomic_backup() {
    let tmp_dir = std::env::temp_dir().join(format!(
        "akai_persist_test_{}_{}",
        std::process::id(),
        now_epoch_secs()
    ));
    let _ = std::fs::create_dir_all(&tmp_dir);
    let db_path = tmp_dir.join("networks.db");
    let backup_path = tmp_dir.join("backup_snapshot.db");

    let db = NetworksDatabase::open(&db_path).expect("open db");
    let mut graph = NetworkGraph::new();
    let mut storage = StorageRegistry::new();

    let ctrl = ow(0, 64, 0);
    let qs_c = ow(1, 64, 0);
    let dr_c = ow(2, 64, 0);
    let cd_c = ow(3, 64, 0);
    let ed_c = ow(4, 64, 0);
    let tx_c = ow(5, 64, 0);
    let rx_c = ow(50, 64, 50);

    graph.place_machine(NetworkMachineData::new(ctrl, "NTW_CONTROLLER", NodeType::Controller));
    graph.place_machine(NetworkMachineData::new(tx_c, "NTW_WIRELESS_TRANSMITTER", NodeType::WirelessTransmitter));
    graph.place_machine(NetworkMachineData::new(rx_c, "NTW_WIRELESS_RECEIVER", NodeType::WirelessReceiver));
    graph.set_wireless_link(tx_c, rx_c);

    let mut qs = QuantumStorageState::for_tier(3);
    qs.deposit(&ItemKey::vanilla("minecraft:iron_ingot"), 12345, MatchOption::Exact, true);
    storage.quantum_storages.insert(qs_c, qs);

    let mut dr = DrawerState::new(StorageUnitType::Large);
    dr.deposit(&ItemKey::vanilla("minecraft:gold_ingot"), 777, MatchOption::Exact);
    storage.drawers.insert(dr_c, dr);

    let mut cell = CellState::new("cell-persist-1", CellTier::T6);
    cell.deposit(&ItemKey::vanilla("minecraft:diamond"), 42, MatchOption::Exact);
    storage.cells.insert("cell-persist-1".into(), cell);

    let mut cd = CellDriveState::new(Some("uuid-owner".into()));
    cd.insert_cell("cell-persist-1");
    cd.add_whitelist("uuid-friend");
    storage.cell_drives.insert(cd_c, cd);

    let mut ch = EnderChannelState::new("chan-1");
    ch.insert_cell("cell-persist-1");
    storage.ender_channels.insert("chan-1".into(), ch);
    storage.ender_drives.insert(ed_c, EnderDriveState::new(Some("chan-1".into()), Some("uuid-owner".into())));

    let written = flush_runtime_to_db(&db, &graph, &storage).expect("flush batch");
    assert!(written >= 9);

    db.set_chain_bindings(&ow(6, 64, 0), &[ow(7, 64, 0)]).expect("chain binding");
    db.upsert_blueprint(&BlueprintRecord {
        blueprint_id: "bp-1".into(),
        craft_type: CraftType::CraftingTable,
        inputs: vec![None; 9],
        output: Some(StoredItemStack::new(ItemKey::vanilla("minecraft:stick"), 4)),
        updated_at: now_epoch_secs(),
    })
    .expect("blueprint");
    db.append_journal("deposit", "cell-persist-1", &serde_json::json!({"delta": 42}))
        .expect("journal");

    let st = db.stats().expect("stats");
    assert_eq!(st.blocks, 3);
    assert_eq!(st.quantum_storage, 1);
    assert_eq!(st.drawers, 1);
    assert_eq!(st.cells, 1);
    assert_eq!(st.drives, 2);
    assert_eq!(st.ender_channels, 1);
    assert_eq!(st.wireless_links, 1);
    assert_eq!(st.chain_bindings, 1);
    assert_eq!(st.blueprints, 1);
    assert_eq!(st.journal_entries, 1);

    db.backup_to(&backup_path).expect("atomic backup");
    assert!(backup_path.exists());
    let backup_db = NetworksDatabase::open(&backup_path).expect("open backup");
    let mut g2 = NetworkGraph::new();
    let mut s2 = StorageRegistry::new();
    let hydrated = hydrate_runtime_from_db(&backup_db, &mut g2, &mut s2).expect("hydrate backup");
    assert_eq!(hydrated.blocks, 3);
    assert_eq!(s2.quantum_storages[&qs_c].amount, 12345);
    assert_eq!(s2.drawers[&dr_c].count_of(&ItemKey::vanilla("minecraft:gold_ingot"), MatchOption::Exact), 777);
    assert_eq!(s2.cells["cell-persist-1"].count_of(&ItemKey::vanilla("minecraft:diamond"), MatchOption::Exact), 42);
    let wl_set: HashSet<&str> = s2.cell_drives[&cd_c].whitelist.iter().map(|s| s.as_str()).collect();
    assert!(wl_set.contains("uuid-friend"));

    drop(backup_db);
    drop(db);
    let _ = std::fs::remove_dir_all(&tmp_dir);
}
