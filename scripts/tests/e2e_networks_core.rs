//! Module E2E: NetworksExpansion core subsystems — config & TOML comments, bilingual i18n parity,
//! item & recipe catalog completeness, SQLite CRUD / WAL / backup, BFS topology / wireless / power /
//! item flow GC, and Quantum / Drawer / CellNet / StorageRegistry access modes.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use akai::AkaiMod;
use akai::config::{AkaiConfig, ConfigManager};
use akai::modules::networks::config::{
    CellnetConfig, CellnetStorageConfig, ChainConfig, NetworksConfig, key_comment_zh,
    section_comment_zh,
};
use akai::modules::networks::items::{
    self, ItemCategory, all_items, all_recipes, find_item, items_by_category, match_recipe,
    recipes_for_output, to_item_key,
};
use akai::modules::networks::persistence::{
    BlueprintRecord, CellRecord, DrawerRecord, DriveRecord, EnderChannelRecord, NetworksDatabase,
    QuantumStorageRecord, SCHEMA_VERSION, now_epoch_secs,
};
use akai::modules::networks::storage::{
    CELL_DEFAULT_MAX_ITEM_TYPES, CELL_DRIVE_MAX_CELLS, CELL_MAX_ITEM_NBT_BYTES, CellAcceptRules,
    CellDriveState, CellState, CellTier, DrawerState, EnderChannelState, EnderDriveState,
    NetworkCellState, QUANTUM_TIER_LIMITS, QuantumStorageState, SimpleStorageChestState,
    StorageRegistry, StorageUnitType, VanillaContainerSnapshot, convert_cell_to_quantums,
    is_quantum_storage_item, transfer_cell_to_drawer, transfer_cell_to_quantum,
    transfer_drawer_to_cell, transfer_drawer_to_quantum, transfer_quantum_to_cell,
    transfer_quantum_to_drawer,
};
use akai::modules::networks::topology::{
    DEFAULT_MAX_NODES, ItemFlowTracker, NetworkGraph, discover_network,
};
use akai::modules::networks::types::{
    AccessMode, BlockCoord, CraftType, Facing, FilterMode, ItemKey, ItemRequest, MatchOption,
    NetworkMachineData, NodeType, StoredItemStack, TransferDirection, WorkMode,
};
use akai::util::i18n;
use mod_api::{
    ChatVisibility, ClientInfo, ClientInformationUpdatedEvent, Hooks, MainHand, ParticleStatus,
    testing::FakeHost,
};

fn fresh_temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system time after epoch")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "akai-ntw-core-{label}-{}-{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn coord(x: i32, y: i32, z: i32) -> BlockCoord {
    BlockCoord::new("minecraft:overworld", x, y, z)
}

fn nether_coord(x: i32, y: i32, z: i32) -> BlockCoord {
    BlockCoord::new("minecraft:the_nether", x, y, z)
}

fn make_client_info(lang: &str) -> ClientInfo {
    ClientInfo {
        language: lang.to_string(),
        view_distance: 10,
        chat_visibility: ChatVisibility::Full,
        chat_colors: true,
        model_customisation: 0x7f,
        main_hand: MainHand::Right,
        text_filtering: false,
        allows_listing: true,
        particle_status: ParticleStatus::All,
    }
}

fn flatten_toml_strings(prefix: &str, val: &toml::Value, out: &mut BTreeMap<String, String>) {
    match val {
        toml::Value::Table(table) => {
            for (k, v) in table {
                let next = if prefix.is_empty() {
                    k.clone()
                } else {
                    format!("{prefix}.{k}")
                };
                flatten_toml_strings(&next, v, out);
            }
        }
        toml::Value::String(s) => {
            if !prefix.is_empty() {
                out.insert(prefix.to_string(), s.clone());
            }
        }
        _ => {}
    }
}

// ============================================================================
// 1. Config TOML Roundtrip, Sanitization, Chinese Comments & Hot-Reload Safety
// ============================================================================

#[test]
fn config_toml_roundtrip_and_sanitization() {
    // Default NetworksConfig values
    let def = NetworksConfig::default();
    assert!(def.enabled);
    assert!(!def.debug);
    assert_eq!(def.max_nodes_per_network, 8_000);
    assert_eq!(def.grid_new_style_max_custom_amount, 2_304);
    assert!(!def.ban_quantum_in_quantum);
    assert_eq!(def.drawer_auto_save_period_secs, 300);
    assert!(def.fast_interact_quantum);
    assert!(def.enable_pinyin_search);
    assert_eq!(def.cellnet.max_item_types, 64);
    assert!(def.cellnet.assembly_batch_fetch);
    assert!(def.cellnet_storage.wal_mode);
    assert_eq!(def.cellnet_storage.checkpoint_interval_secs, 60);
    assert!(def.cellnet_storage.backup_enabled);
    assert_eq!(def.cellnet_storage.backup_keep, 10);
    assert_eq!(def.chain.base_distance, 16);
    assert_eq!(def.chain.distance_per_module, 16);
    assert_eq!(def.chain.max_distance, 64);
    assert_eq!(def.chain.cache_ttl_ticks, 40);
    assert_eq!(def.chain.idle_ttl_ticks, 200);
    assert_eq!(def.chain.work_interval_seconds, 0);
    assert!(def.collect_rune_enabled);
    assert_eq!(def.record_gc_threshold, 131_072);
    assert_eq!(def.record_gc_deadline_ms, 120_000);
    assert_eq!(def.line_transfer_default_distance, 32);
    assert_eq!(def.line_transfer_plus_distance, 64);
    assert_eq!(def.tick_interval_ticks, 10);

    // Invalid zero/negative values reset to defaults; out-of-range values clamped
    let mut dirty = NetworksConfig {
        enabled: true,
        debug: true,
        max_nodes_per_network: 0,
        grid_new_style_max_custom_amount: -10,
        ban_quantum_in_quantum: true,
        drawer_auto_save_period_secs: 0,
        fast_interact_quantum: false,
        enable_pinyin_search: false,
        cellnet: CellnetConfig {
            max_item_types: 0,
            assembly_batch_fetch: false,
        },
        cellnet_storage: CellnetStorageConfig {
            wal_mode: false,
            checkpoint_interval_secs: 0,
            backup_enabled: false,
            backup_keep: 0,
        },
        chain: ChainConfig {
            base_distance: -5,
            distance_per_module: -2,
            max_distance: 4,
            cache_ttl_ticks: 0,
            idle_ttl_ticks: 0,
            work_interval_seconds: 999,
        },
        collect_rune_enabled: false,
        record_gc_threshold: 0,
        record_gc_deadline_ms: 0,
        line_transfer_default_distance: 0,
        line_transfer_plus_distance: 8,
        tick_interval_ticks: 0,
    };
    dirty.sanitized();
    assert_eq!(dirty.max_nodes_per_network, 8_000);
    assert_eq!(dirty.grid_new_style_max_custom_amount, 2_304);
    assert_eq!(dirty.drawer_auto_save_period_secs, 300);
    assert_eq!(dirty.cellnet.max_item_types, 64);
    assert_eq!(dirty.cellnet_storage.checkpoint_interval_secs, 60);
    assert_eq!(dirty.cellnet_storage.backup_keep, 0);
    assert_eq!(dirty.chain.base_distance, 16);
    assert_eq!(dirty.chain.distance_per_module, 16);
    assert_eq!(dirty.chain.max_distance, 64);
    assert_eq!(dirty.chain.cache_ttl_ticks, 40);
    assert_eq!(dirty.chain.idle_ttl_ticks, 200);
    assert_eq!(dirty.chain.work_interval_seconds, 60);
    assert_eq!(dirty.record_gc_threshold, 131_072);
    assert_eq!(dirty.record_gc_deadline_ms, 120_000);
    assert_eq!(dirty.line_transfer_default_distance, 32);
    assert_eq!(dirty.line_transfer_plus_distance, 64);
    assert_eq!(dirty.tick_interval_ticks, 10);

    // Upper and lower clamping on non-zero invalid values
    let mut upper = NetworksConfig::default();
    upper.max_nodes_per_network = 999_999;
    upper.grid_new_style_max_custom_amount = 5_000_000;
    upper.drawer_auto_save_period_secs = 2;
    upper.cellnet.max_item_types = 99_999;
    upper.cellnet_storage.checkpoint_interval_secs = 1;
    upper.chain.base_distance = 500;
    upper.chain.distance_per_module = 500;
    upper.chain.max_distance = 1_000;
    upper.record_gc_threshold = 10;
    upper.record_gc_deadline_ms = 50;
    upper.line_transfer_default_distance = 999;
    upper.line_transfer_plus_distance = 999;
    upper.tick_interval_ticks = 999;
    upper.sanitized();
    assert_eq!(upper.max_nodes_per_network, 50_000);
    assert_eq!(upper.grid_new_style_max_custom_amount, 1_000_000);
    assert_eq!(upper.drawer_auto_save_period_secs, 10);
    assert_eq!(upper.cellnet.max_item_types, 4_096);
    assert_eq!(upper.cellnet_storage.checkpoint_interval_secs, 5);
    assert_eq!(upper.chain.base_distance, 256);
    assert_eq!(upper.chain.distance_per_module, 256);
    assert_eq!(upper.chain.max_distance, 512);
    assert_eq!(upper.record_gc_threshold, 1_024);
    assert_eq!(upper.record_gc_deadline_ms, 1_000);
    assert_eq!(upper.line_transfer_default_distance, 256);
    assert_eq!(upper.line_transfer_plus_distance, 512);
    assert_eq!(upper.tick_interval_ticks, 200);

    // AkaiConfig::sanitized() propagates sanitization into networks
    let mut akai_cfg = AkaiConfig::default();
    akai_cfg.networks.max_nodes_per_network = 3;
    akai_cfg.networks.tick_interval_ticks = 0;
    let clean_akai = akai_cfg.sanitized();
    assert_eq!(clean_akai.networks.max_nodes_per_network, 10);
    assert_eq!(clean_akai.networks.tick_interval_ticks, 10);

    // Every serialized [networks*] section and key has a Chinese comment helper
    for section in [
        "[networks]",
        "[networks.cellnet]",
        "[networks.cellnet_storage]",
        "[networks.chain]",
    ] {
        assert!(
            section_comment_zh(section).is_some(),
            "missing Chinese section comment for {section}"
        );
    }
    assert!(key_comment_zh("[networks]", "enabled").is_some());
    assert!(key_comment_zh("[networks.cellnet]", "max_item_types").is_some());
    assert!(key_comment_zh("[networks.cellnet_storage]", "wal_mode").is_some());
    assert!(key_comment_zh("[networks.chain]", "base_distance").is_some());

    // Akai TOML rendering includes [networks] Chinese comments and round-trips cleanly
    let dir = fresh_temp_dir("cfg");
    let cfg_path = dir.join("config").join("akai.toml");
    let mgr = ConfigManager::load_or_create(cfg_path.clone()).expect("load_or_create akai.toml");
    assert!(cfg_path.is_file());
    assert_eq!(*mgr.snapshot(), AkaiConfig::default());

    let raw = fs::read_to_string(&cfg_path).expect("read rendered akai.toml");
    for expected in [
        "[networks]",
        "[networks.cellnet]",
        "[networks.cellnet_storage]",
        "[networks.chain]",
        "网络拓展（NetworksExpansion）",
        "元件网络（CellNet）",
        "链式传输框架（Chain）",
        "【独立总开关】是否启用网络拓展（NetworksExpansion）模块",
        "单个网络控制器允许连接的最大节点数量上限",
    ] {
        assert!(
            raw.contains(expected),
            "rendered akai.toml missing expected networks comment/section: {expected}"
        );
    }

    let reparsed: AkaiConfig = toml::from_str(&raw).expect("reparse rendered akai.toml");
    assert_eq!(reparsed, AkaiConfig::default());

    // Valid partial reload updates [networks] while preserving omitted defaults
    fs::write(
        &cfg_path,
        r#"
[networks]
enabled = false
max_nodes_per_network = 12000
ban_quantum_in_quantum = true

[networks.chain]
base_distance = 24
work_interval_seconds = 5
"#,
    )
    .expect("write partial networks config");
    let reloaded = mgr.reload().expect("reload valid partial config");
    assert!(!reloaded.networks.enabled);
    assert_eq!(reloaded.networks.max_nodes_per_network, 12_000);
    assert!(reloaded.networks.ban_quantum_in_quantum);
    assert_eq!(reloaded.networks.chain.base_distance, 24);
    assert_eq!(reloaded.networks.chain.work_interval_seconds, 5);
    assert_eq!(reloaded.networks.cellnet.max_item_types, 64);

    // Hot-reload preserves previous active config on TOML syntax error
    fs::write(&cfg_path, "[networks\nbroken_toml = ===\n").expect("write broken toml");
    assert!(mgr.reload().is_err(), "broken TOML must return Err");
    let preserved = mgr.snapshot();
    assert!(!preserved.networks.enabled);
    assert_eq!(preserved.networks.max_nodes_per_network, 12_000);
    assert!(preserved.networks.ban_quantum_in_quantum);
    assert_eq!(preserved.networks.chain.base_distance, 24);

    let _ = fs::remove_dir_all(&dir);
}

// ============================================================================
// 2. Bilingual i18n Parity (zh_cn & en_us) and Per-Player Language Switching
// ============================================================================

#[test]
fn i18n_zh_cn_and_en_us_parity() {
    // Parse bundled networks lang files to assert exact 1:1 key parity across all tables
    let zh_raw = include_str!("../../networks/lang_zh_cn.toml");
    let en_raw = include_str!("../../networks/lang_en_us.toml");
    let zh_val: toml::Value = toml::from_str(zh_raw).expect("parse networks/lang_zh_cn.toml");
    let en_val: toml::Value = toml::from_str(en_raw).expect("parse networks/lang_en_us.toml");

    let mut zh_keys = BTreeMap::new();
    let mut en_keys = BTreeMap::new();
    flatten_toml_strings("", &zh_val, &mut zh_keys);
    flatten_toml_strings("", &en_val, &mut en_keys);

    assert!(
        zh_keys.len() >= 100,
        "expected >= 100 networks i18n keys, got {}",
        zh_keys.len()
    );

    let zh_set: HashSet<&String> = zh_keys.keys().collect();
    let en_set: HashSet<&String> = en_keys.keys().collect();
    let missing_in_en: Vec<&&String> = zh_set.difference(&en_set).collect();
    let missing_in_zh: Vec<&&String> = en_set.difference(&zh_set).collect();
    assert!(
        missing_in_en.is_empty(),
        "keys present in zh_cn but missing in en_us: {missing_in_en:?}"
    );
    assert!(
        missing_in_zh.is_empty(),
        "keys present in en_us but missing in zh_cn: {missing_in_zh:?}"
    );

    // Verify every networks.* key resolves in Akai's global i18n registry for both zh_cn & en_us
    for key in zh_keys.keys() {
        assert!(
            key.starts_with("networks."),
            "unexpected non-networks key: {key}"
        );
        let resolved_zh = i18n::get_for("zh_cn", key);
        let resolved_en = i18n::get_for("en_us", key);
        assert_ne!(
            resolved_zh, *key,
            "zh_cn key not registered in Akai i18n: {key}"
        );
        assert_ne!(
            resolved_en, *key,
            "en_us key not registered in Akai i18n: {key}"
        );
        assert!(!resolved_zh.is_empty(), "empty zh_cn value for {key}");
        assert!(!resolved_en.is_empty(), "empty en_us value for {key}");
    }

    // Verify placeholder formatting in both languages
    let page_zh = i18n::fmt_for("zh_cn", "networks.page_indicator", &[("page", "2"), ("total", "5")]);
    let page_en = i18n::fmt_for("en_us", "networks.page_indicator", &[("page", "2"), ("total", "5")]);
    assert!(page_zh.contains("2/5"));
    assert!(page_en.contains("2/5"));
    assert_ne!(page_zh, page_en);

    // Per-player language switching via ClientInformationUpdatedEvent hook
    let akai = AkaiMod::default();
    let mut host = FakeHost::new();
    let alice = 0xaaaa_1001u128;
    let bob = 0xbbbb_2002u128;
    let charlie = 0xcccc_3003u128;

    let en_info = make_client_info("en_us");
    let zh_info = make_client_info("zh_cn");
    let tw_info = make_client_info("zh_tw");

    Hooks::client_information_updated(
        &akai,
        &mut host,
        &mut ClientInformationUpdatedEvent {
            player: alice,
            player_entity_id: 1,
            name: "Alice",
            old: &en_info,
            new: &zh_info,
        },
    );
    Hooks::client_information_updated(
        &akai,
        &mut host,
        &mut ClientInformationUpdatedEvent {
            player: bob,
            player_entity_id: 2,
            name: "Bob",
            old: &zh_info,
            new: &en_info,
        },
    );
    Hooks::client_information_updated(
        &akai,
        &mut host,
        &mut ClientInformationUpdatedEvent {
            player: charlie,
            player_entity_id: 3,
            name: "Charlie",
            old: &en_info,
            new: &tw_info,
        },
    );

    let key = "networks.gui.grid_title";
    let expected_zh = i18n::get_for("zh_cn", key);
    let expected_en = i18n::get_for("en_us", key);
    assert_ne!(expected_zh, expected_en);
    assert_eq!(i18n::get_for_player(alice, key), expected_zh);
    assert_eq!(i18n::get_for_player(bob, key), expected_en);
    assert_eq!(i18n::get_for_player(charlie, key), expected_zh);

    // Live switch Bob from en_us -> zh_cn and back to en_us
    Hooks::client_information_updated(
        &akai,
        &mut host,
        &mut ClientInformationUpdatedEvent {
            player: bob,
            player_entity_id: 2,
            name: "Bob",
            old: &en_info,
            new: &zh_info,
        },
    );
    assert_eq!(i18n::get_for_player(bob, key), expected_zh);
    assert_eq!(
        i18n::get_for_player(bob, "networks.error.no_permission"),
        i18n::get_for("zh_cn", "networks.error.no_permission")
    );

    Hooks::client_information_updated(
        &akai,
        &mut host,
        &mut ClientInformationUpdatedEvent {
            player: bob,
            player_entity_id: 2,
            name: "Bob",
            old: &zh_info,
            new: &en_info,
        },
    );
    assert_eq!(i18n::get_for_player(bob, key), expected_en);

    i18n::remove_player_language(alice);
    i18n::remove_player_language(bob);
    i18n::remove_player_language(charlie);
}

// ============================================================================
// 3. Item & Recipe Catalog Completeness
// ============================================================================

#[test]
fn item_and_recipe_catalog_completeness() {
    let catalog = all_items();
    assert!(
        catalog.len() >= 250,
        "expected comprehensive item catalog, found {}",
        catalog.len()
    );

    // Global invariants: unique IDs, valid vanilla IDs, non-empty bilingual names
    let mut seen_ids = HashSet::new();
    for def in catalog {
        assert!(
            seen_ids.insert(def.id),
            "duplicate item ID in catalog: {}",
            def.id
        );
        assert!(
            def.vanilla_item.starts_with("minecraft:"),
            "item {} has invalid vanilla_item: {}",
            def.id,
            def.vanilla_item
        );
        if !def.vanilla_block.is_empty() {
            assert!(
                def.vanilla_block.starts_with("minecraft:"),
                "item {} has invalid vanilla_block: {}",
                def.id,
                def.vanilla_block
            );
        }
        if def.node_type.is_some() {
            assert!(
                def.vanilla_block.starts_with("minecraft:"),
                "placeable node {} must declare a valid vanilla_block",
                def.id
            );
        }
        assert!(!def.name_zh.is_empty(), "empty name_zh for {}", def.id);
        assert!(!def.name_en.is_empty(), "empty name_en for {}", def.id);

        // Case-insensitive lookup works
        assert_eq!(
            find_item(&def.id.to_ascii_lowercase()).map(|d| d.id),
            Some(def.id)
        );
    }

    // All 16 categories have bilingual display names and at least one item
    for cat in ItemCategory::ALL {
        assert!(!cat.display_name_zh().is_empty());
        assert!(!cat.display_name_en().is_empty());
        assert!(
            !items_by_category(cat).is_empty(),
            "category {:?} has no registered items",
            cat
        );
    }

    // Core Networks & Bridges & Monitors
    for id in [
        "NTW_CONTROLLER",
        "NTW_BRIDGE",
        "NTW_EXPANSION_BRIDGE_ORDINAL",
        "NTW_MONITOR",
        "NTW_INPUT_ONLY_MONITOR",
        "NTW_OUTPUT_ONLY_MONITOR",
        "NTW_EXPANSION_SWITCHING_MONITOR",
    ] {
        let def = find_item(id).unwrap_or_else(|| panic!("missing core item: {id}"));
        assert!(def.node_type.is_some(), "{id} should have a NodeType");
    }

    // Grids
    for id in [
        "NTW_GRID",
        "NTW_CRAFTING_GRID",
        "NTW_EXPANSION_GRID_NEW_STYLE",
        "NTW_EXPANSION_CRAFTING_GRID_NEW_STYLE",
        "NTW_EXPANSION_SMART_NETWORK_CRAFTING_GRID_NEW_STYLE",
        "NTW_EXPANSION_VISUAL_GRID",
        "NTW_EXPANSION_HANGING_GRID_NEW_STYLE",
    ] {
        assert!(find_item(id).is_some(), "missing grid item: {id}");
    }

    // Quantum Storages 0..=8 + Advanced
    for tier in 0..=8 {
        let id = format!("NTW_QUANTUM_STORAGE_{tier}");
        let def = find_item(&id).unwrap_or_else(|| panic!("missing quantum storage: {id}"));
        assert_eq!(def.node_type, Some(NodeType::QuantumStorage));
    }
    assert_eq!(
        find_item("NTW_EXPANSION_ADVANCED_QUANTUM_STORAGE").and_then(|d| d.node_type),
        Some(NodeType::QuantumStorage)
    );

    // Drawers (Cargo Storage Units) 1..=13
    for tier in 1..=13 {
        let id = format!("NTW_EXPANSION_CARGO_STORAGE_UNIT_{tier}");
        let def = find_item(&id).unwrap_or_else(|| panic!("missing drawer tier {tier}: {id}"));
        assert_eq!(def.node_type, Some(NodeType::NetworksDrawer));
    }

    // Cells (1..=15 + Infinity + Void), Drives, EnderDrive & CellNet converters
    for tier in 1..=15 {
        let id = format!("NTW_EXPANSION_CELL_{tier}");
        assert!(find_item(&id).is_some(), "missing CellNet cell: {id}");
    }
    for id in [
        "NTW_EXPANSION_CELL_INFINITY",
        "NTW_EXPANSION_VOID_CELL",
        "NTW_EXPANSION_CELL_DRIVE",
        "NTW_EXPANSION_ENDER_DRIVE",
        "NTW_EXPANSION_DRIVE_MONITOR",
        "NTW_EXPANSION_CELL_CLEANER",
        "NTW_EXPANSION_CELL_CONVERTER",
        "NTW_EXPANSION_CELL_QUANTUM_CONVERTER",
        "NTW_CELL",
        "NTW_EXPANSION_SIMPLE_STORAGE_CHEST",
    ] {
        assert!(find_item(id).is_some(), "missing CellNet/storage item: {id}");
    }

    // Transfers & LineTransfers
    for id in [
        "NTW_IMPORT",
        "NTW_EXPORT",
        "NTW_GRABBER",
        "NTW_PUSHER",
        "NTW_EXPANSION_TRANSFER",
        "NTW_EXPANSION_TRANSFER_PUSHER",
        "NTW_EXPANSION_TRANSFER_GRABBER",
        "NTW_EXPANSION_LINE_TRANSFER",
        "NTW_EXPANSION_LINE_TRANSFER_PUSHER",
        "NTW_EXPANSION_LINE_TRANSFER_GRABBER",
        "NTW_EXPANSION_LINE_TRANSFER_PLUS",
        "NTW_EXPANSION_LINE_TRANSFER_VANILLA_PUSHER",
        "NTW_EXPANSION_LINE_TRANSFER_VANILLA_GRABBER",
    ] {
        assert!(find_item(id).is_some(), "missing transfer item: {id}");
    }

    // Chain machines & modules
    for id in [
        "NTW_EXPANSION_CHAIN_GRABBER",
        "NTW_EXPANSION_CHAIN_PUSHER",
        "NTW_EXPANSION_CHAIN_TRANSCEIVER",
        "NTW_EXPANSION_CHAIN_MODULE_RANGE",
        "NTW_EXPANSION_CHAIN_MODULE_CAPACITY",
        "NTW_EXPANSION_CHAIN_MODULE_MODE",
        "NTW_EXPANSION_CHAIN_MODULE_VANILLA",
        "NTW_EXPANSION_CHAIN_MODULE_MULTI_DIRECTION",
        "NTW_EXPANSION_CHAIN_MODULE_BINDING",
    ] {
        assert!(find_item(id).is_some(), "missing chain item: {id}");
    }

    // Crafters, Encoders, Decoders, Workbenches & Assembly
    for id in [
        "NTW_CRAFTING_BLUEPRINT",
        "NTW_RECIPE_ENCODER",
        "NTW_EXPANSION_BLUEPRINT_DECODER",
        "NTW_AUTO_CRAFTER",
        "NTW_AUTO_CRAFTER_WITHHOLDING",
        "NTW_EXPANSION_ADVANCED_AUTO_CRAFTING",
        "NTW_EXPANSION_WORKBENCH",
        "NTW_QUANTUM_WORKBENCH",
        "NTW_EXPANSION_STORAGE_UPGRADE_TABLE",
        "NTW_EXPANSION_ASSEMBLY_CARD",
        "NTW_EXPANSION_ASSEMBLY_WORKSHOP",
        "NTW_EXPANSION_ASSEMBLY_DRIVE",
        "NTW_EXPANSION_ASSEMBLY_MONITOR",
    ] {
        assert!(find_item(id).is_some(), "missing crafting/assembly item: {id}");
    }

    // Power nodes, outlets, line power outlets & wireless
    for id in [
        "NTW_CAPACITOR_1",
        "NTW_CAPACITOR_2",
        "NTW_CAPACITOR_3",
        "NTW_CAPACITOR_4",
        "NTW_EXPANSION_CAPACITOR_5",
        "NTW_EXPANSION_CAPACITOR_6",
        "NTW_POWER_OUTLET_1",
        "NTW_POWER_OUTLET_2",
        "NTW_POWER_DISPLAY",
        "NTW_NETWORK_WIRELESS_TRANSMITTER",
        "NTW_EXPANSION_ADVANCED_WIRELESS_TRANSMITTER",
        "NTW_NETWORK_WIRELESS_RECEIVER",
    ] {
        assert!(find_item(id).is_some(), "missing power/wireless item: {id}");
    }
    for tier in 1..=11 {
        let id = format!("NTW_EXPANSION_LINE_POWER_OUTLET_{tier}");
        assert!(find_item(&id).is_some(), "missing line power outlet: {id}");
    }

    // All 18+ tools
    let expected_tools = [
        "NTW_PROBE",
        "NTW_CRAYON",
        "NTW_CONFIGURATOR",
        "NTW_WIRELESS_CONFIGURATOR",
        "NTW_REMOTE",
        "NTW_REMOTE_EMPOWERED",
        "NTW_REMOTE_PRISTINE",
        "NTW_REMOTE_ULTIMATE",
        "NTW_RAKE_1",
        "NTW_RAKE_2",
        "NTW_RAKE_3",
        "NTW_DEBUG_STICK",
        "NTW_EXPANSION_CARGO_NODE_QUICK_TOOL",
        "NTW_EXPANSION_DUE_MACHINE_CONFIGURATOR",
        "NTW_EXPANSION_ITEM_FRAME_PASTE_STICK",
        "NTW_EXPANSION_ITEM_MOVER",
        "NTW_EXPANSION_INFO_TOOL",
        "NTW_EXPANSION_STATUS_VIEWER",
        "NTW_EXPANSION_CHANNEL_CONFIGURATOR",
        "NTW_EXPANSION_ENDER_CHANNEL_CONTROLLER",
        "NTW_EXPANSION_RUNE_COLLECT",
        "NTW_EXPANSION_CHAIN_CONFIGURATOR",
        "NTW_EXPANSION_CHAIN_BRUSH",
    ];
    for id in expected_tools {
        let def = find_item(id).unwrap_or_else(|| panic!("missing tool: {id}"));
        assert!(def.is_tool, "expected {id} to have is_tool == true");
    }
    let total_tools = catalog.iter().filter(|d| d.is_tool).count();
    assert!(
        total_tools >= 18,
        "expected >= 18 tools, found {total_tools}"
    );

    // Localized ItemKey construction
    let ctrl_def = find_item("NTW_CONTROLLER").expect("NTW_CONTROLLER");
    let ctrl_zh = to_item_key(ctrl_def, true);
    let ctrl_en = to_item_key(ctrl_def, false);
    assert_eq!(ctrl_zh.custom_item_id.as_deref(), Some("NTW_CONTROLLER"));
    assert_eq!(ctrl_en.custom_item_id.as_deref(), Some("NTW_CONTROLLER"));
    assert_eq!(ctrl_zh.display_name.as_deref(), Some(ctrl_def.name_zh));
    assert_eq!(ctrl_en.display_name.as_deref(), Some(ctrl_def.name_en));

    // Recipe catalog integrity and 3x3 grid matching
    let recipes = all_recipes();
    assert!(
        recipes.len() >= 100,
        "expected >= 100 registered recipes, got {}",
        recipes.len()
    );
    for recipe in recipes {
        assert!(
            find_item(recipe.output_id).is_some(),
            "recipe output_id not in item catalog: {}",
            recipe.output_id
        );
        assert!(
            recipe.output_amount > 0,
            "recipe for {} has non-positive output_amount",
            recipe.output_id
        );
        for ing in recipe.ingredients {
            if !ing.is_empty() && !ing.starts_with("minecraft:") {
                assert!(
                    find_item(ing).is_some(),
                    "recipe for {} references unknown custom ingredient: {ing}",
                    recipe.output_id
                );
            }
        }
    }

    // Roundtrip match_recipe on NTW_CONTROLLER's registered recipe
    let ctrl_recipes = recipes_for_output("NTW_CONTROLLER");
    assert!(
        !ctrl_recipes.is_empty(),
        "NTW_CONTROLLER should have at least one recipe"
    );
    let first_recipe = ctrl_recipes[0];
    let grid: [Option<ItemKey>; 9] = std::array::from_fn(|idx| {
        let ing = first_recipe.ingredients[idx];
        if ing.is_empty() {
            None
        } else if ing.starts_with("minecraft:") {
            Some(ItemKey::vanilla(ing))
        } else {
            items::find_item(ing).map(|d| to_item_key(d, false))
        }
    });
    let matched = match_recipe(first_recipe.craft_type, &grid)
        .expect("reconstructed grid should match NTW_CONTROLLER recipe");
    assert_eq!(matched.output_id, "NTW_CONTROLLER");
}

// ============================================================================
// 4. SQLite Persistence Full CRUD, WAL Checkpoint & Backup Integrity
// ============================================================================

#[test]
fn sqlite_persistence_full_crud_wal_and_backup() {
    let dir = fresh_temp_dir("sqlite");
    let db_path = dir.join("networks.db");
    let backup_path = dir.join("backups").join("networks_backup.db");

    let db = NetworksDatabase::open(&db_path).expect("open sqlite db");
    assert_eq!(db.schema_version().expect("schema_version"), SCHEMA_VERSION);

    let now = now_epoch_secs();
    let diamond = ItemKey::vanilla("minecraft:diamond");
    let iron = ItemKey::vanilla("minecraft:iron_ingot");
    let gold = ItemKey::vanilla("minecraft:gold_ingot");

    // 1. Blocks CRUD
    let c_ctrl = coord(0, 64, 0);
    let mut ctrl_data = NetworkMachineData::new(c_ctrl.clone(), "NTW_CONTROLLER", NodeType::Controller);
    ctrl_data.owner_uuid = Some("player-alice".to_string());
    ctrl_data.facing = Facing::East;
    ctrl_data.filter_mode = FilterMode::Blacklist;
    ctrl_data.match_option = MatchOption::CustomIdOrMaterial;
    ctrl_data.access_mode = AccessMode::ReadWrite;
    ctrl_data.template_items = vec![Some(diamond.clone()), None, Some(iron.clone())];
    ctrl_data.max_distance = 48;
    ctrl_data.tick_interval = 4;
    ctrl_data.power_stored = 1_500;
    ctrl_data.power_capacity = 10_000;
    ctrl_data.power_rate = 250;
    ctrl_data.custom_amount = 128;
    ctrl_data.transport_mode = TransferDirection::Push;
    ctrl_data.work_mode = WorkMode::Balanced;
    ctrl_data.extra = serde_json::json!({ "channel": "main", "priority": 5 });
    db.upsert_block(&ctrl_data).expect("upsert_block");

    let loaded_block = db
        .get_block(&c_ctrl)
        .expect("get_block")
        .expect("block present");
    assert_eq!(loaded_block.item_id, "NTW_CONTROLLER");
    assert_eq!(loaded_block.facing, Facing::East);
    assert_eq!(loaded_block.filter_mode, FilterMode::Blacklist);
    assert_eq!(loaded_block.match_option, MatchOption::CustomIdOrMaterial);
    assert_eq!(loaded_block.template_items.len(), 3);
    assert_eq!(loaded_block.power_stored, 1_500);
    assert_eq!(loaded_block.work_mode, WorkMode::Balanced);
    assert_eq!(loaded_block.extra["channel"], "main");
    assert_eq!(db.load_all_blocks().expect("load_all_blocks").len(), 1);

    // 2. Quantum Storage CRUD
    let c_qs = coord(1, 64, 0);
    let qs_rec = QuantumStorageRecord {
        coord: c_qs.clone(),
        item_key: Some(diamond.clone()),
        amount: 42_000,
        limit_amount: 262_144,
        void_excess: true,
        locked: true,
        supports_custom_max: true,
        updated_at: now,
    };
    db.upsert_quantum(&qs_rec).expect("upsert_quantum");
    assert_eq!(db.get_quantum(&c_qs).expect("get_quantum"), Some(qs_rec.clone()));
    assert_eq!(db.load_all_quantum().expect("load_all_quantum").len(), 1);

    // 3. Drawers CRUD
    let c_drawer = coord(2, 64, 0);
    let drawer_rec = DrawerRecord {
        drawer_id: "drawer-001".to_string(),
        coord: c_drawer.clone(),
        tier: 9,
        size_type: 9,
        max_each: 1_048_576,
        void_excess: false,
        locked: true,
        slots: vec![
            Some(StoredItemStack::new(diamond.clone(), 500)),
            Some(StoredItemStack::new(iron.clone(), 1_200)),
        ],
        updated_at: now,
    };
    db.upsert_drawer(&drawer_rec).expect("upsert_drawer");
    assert_eq!(
        db.get_drawer("drawer-001").expect("get_drawer"),
        Some(drawer_rec.clone())
    );
    assert_eq!(
        db.get_drawer_at(&c_drawer).expect("get_drawer_at"),
        Some(drawer_rec.clone())
    );
    assert_eq!(db.load_all_drawers().expect("load_all_drawers").len(), 1);

    // 4. Cells CRUD
    let cell_rec = CellRecord {
        cell_uuid: "cell-uuid-001".to_string(),
        tier: 8,
        max_types: 64,
        max_total_amount: 16_777_216,
        void_excess: false,
        owner_uuid: Some("player-alice".to_string()),
        items: vec![
            StoredItemStack::new(gold.clone(), 9_999),
            StoredItemStack::new(diamond.clone(), 333),
        ],
        updated_at: now,
    };
    db.upsert_cell(&cell_rec).expect("upsert_cell");
    assert_eq!(
        db.get_cell("cell-uuid-001").expect("get_cell"),
        Some(cell_rec.clone())
    );
    assert_eq!(db.load_all_cells().expect("load_all_cells").len(), 1);

    // 5. Drives CRUD
    let c_drive = coord(3, 64, 0);
    let drive_rec = DriveRecord {
        coord: c_drive.clone(),
        drive_type: "ender_drive".to_string(),
        owner_uuid: Some("player-alice".to_string()),
        channel_id: Some("chan-alpha".to_string()),
        cell_uuids: vec![Some("cell-uuid-001".to_string()), None],
        whitelist: vec![diamond.clone()],
        updated_at: now,
    };
    db.upsert_drive(&drive_rec).expect("upsert_drive");
    assert_eq!(
        db.get_drive(&c_drive).expect("get_drive"),
        Some(drive_rec.clone())
    );
    assert_eq!(db.load_all_drives().expect("load_all_drives").len(), 1);

    // 6. Ender Channels CRUD
    let chan_rec = EnderChannelRecord {
        channel_id: "chan-alpha".to_string(),
        owner_uuid: Some("player-alice".to_string()),
        name: "Alpha Vault".to_string(),
        cell_uuids: vec![Some("cell-uuid-001".to_string())],
        whitelist: vec![gold.clone()],
        updated_at: now,
    };
    db.upsert_ender_channel(&chan_rec)
        .expect("upsert_ender_channel");
    assert_eq!(
        db.get_ender_channel("chan-alpha").expect("get_ender_channel"),
        Some(chan_rec.clone())
    );
    assert_eq!(
        db.load_all_ender_channels()
            .expect("load_all_ender_channels")
            .len(),
        1
    );

    // 7. Wireless Links CRUD
    let c_tx = coord(4, 64, 0);
    let c_rx = nether_coord(100, 70, -50);
    db.set_wireless_link(&c_tx, &c_rx)
        .expect("set_wireless_link");
    assert_eq!(
        db.get_wireless_link(&c_tx).expect("get_wireless_link"),
        Some(c_rx.clone())
    );
    assert_eq!(
        db.load_all_wireless_links()
            .expect("load_all_wireless_links"),
        vec![(c_tx.clone(), c_rx.clone())]
    );

    // 8. Chain Bindings CRUD
    let c_chain = coord(5, 64, 0);
    let chain_targets = vec![coord(6, 64, 0), coord(7, 64, 0), coord(8, 64, 0)];
    db.set_chain_bindings(&c_chain, &chain_targets)
        .expect("set_chain_bindings");
    assert_eq!(
        db.get_chain_bindings(&c_chain).expect("get_chain_bindings"),
        Some(chain_targets.clone())
    );
    assert_eq!(
        db.load_all_chain_bindings()
            .expect("load_all_chain_bindings")
            .len(),
        1
    );

    // 9. Blueprints CRUD
    let bp_rec = BlueprintRecord {
        blueprint_id: "bp-diamond-block".to_string(),
        craft_type: CraftType::CraftingTable,
        inputs: vec![Some(diamond.clone()); 9],
        output: Some(StoredItemStack::new(
            ItemKey::vanilla("minecraft:diamond_block"),
            1,
        )),
        updated_at: now,
    };
    db.upsert_blueprint(&bp_rec).expect("upsert_blueprint");
    assert_eq!(
        db.get_blueprint("bp-diamond-block").expect("get_blueprint"),
        Some(bp_rec.clone())
    );
    assert_eq!(
        db.load_all_blueprints()
            .expect("load_all_blueprints")
            .len(),
        1
    );

    // 10. Journal append + WAL checkpoint + prune
    db.append_journal_at("old_op", "k1", &serde_json::json!({"v": 1}), now - 10_000)
        .expect("append old journal");
    db.append_journal("recent_op", "k2", &serde_json::json!({"v": 2}))
        .expect("append recent journal");
    let recent = db.list_recent_journal(10).expect("list_recent_journal");
    assert_eq!(recent.len(), 2);

    // Verify stats before backup
    let stats = db.stats().expect("stats");
    assert_eq!(stats.schema_version, SCHEMA_VERSION);
    assert_eq!(stats.blocks, 1);
    assert_eq!(stats.quantum_storage, 1);
    assert_eq!(stats.drawers, 1);
    assert_eq!(stats.cells, 1);
    assert_eq!(stats.drives, 1);
    assert_eq!(stats.ender_channels, 1);
    assert_eq!(stats.wireless_links, 1);
    assert_eq!(stats.chain_bindings, 1);
    assert_eq!(stats.blueprints, 1);
    assert_eq!(stats.journal_entries, 2);

    // Transaction rollback leaves state clean
    let temp_block = coord(99, 64, 99);
    let tx_res: Result<(), String> = db.with_transaction(|conn| {
        conn.execute(
            "INSERT INTO ne_blocks (coord_key, dim, x, y, z, item_id, node_type, facing, filter_mode, match_option, access_mode, template_json, max_distance, tick_interval, tick_counter, power_stored, power_capacity, power_rate, custom_amount, transport_mode, work_mode, extra_json, updated_at)
             VALUES (?1, 'minecraft:overworld', 99, 64, 99, 'NTW_BRIDGE', 'bridge', 'north', 'whitelist', 'exact', 'read_write', '[]', 32, 1, 0, 0, 0, 0, 64, 'both', 'round_robin', '{}', ?2)",
            rusqlite::params![temp_block.key_string(), now],
        )
        .map_err(|e| e.to_string())?;
        Err("simulated rollback".to_string())
    });
    assert!(tx_res.is_err());
    assert!(db.get_block(&temp_block).expect("get_block").is_none());

    // WAL checkpoint + prune old journal entries + backup
    db.checkpoint_wal().expect("checkpoint_wal");
    let pruned = db.checkpoint_and_prune(3_600).expect("checkpoint_and_prune");
    assert_eq!(pruned, 1, "expected 1 expired journal entry pruned");
    assert_eq!(db.list_recent_journal(10).expect("list_recent").len(), 1);

    db.backup_to(&backup_path).expect("backup_to");
    assert!(backup_path.is_file(), "backup file must exist on disk");

    // Re-open backup DB independently and verify full data integrity
    let backup_db = NetworksDatabase::open(&backup_path).expect("open backup sqlite db");
    let b_stats = backup_db.stats().expect("backup stats");
    assert_eq!(b_stats.blocks, 1);
    assert_eq!(b_stats.quantum_storage, 1);
    assert_eq!(b_stats.drawers, 1);
    assert_eq!(b_stats.cells, 1);
    assert_eq!(b_stats.drives, 1);
    assert_eq!(b_stats.ender_channels, 1);
    assert_eq!(b_stats.wireless_links, 1);
    assert_eq!(b_stats.chain_bindings, 1);
    assert_eq!(b_stats.blueprints, 1);
    assert_eq!(backup_db.get_quantum(&c_qs).unwrap(), Some(qs_rec));
    assert_eq!(backup_db.get_drawer("drawer-001").unwrap(), Some(drawer_rec));
    assert_eq!(backup_db.get_cell("cell-uuid-001").unwrap(), Some(cell_rec));
    assert_eq!(backup_db.get_drive(&c_drive).unwrap(), Some(drive_rec));
    assert_eq!(
        backup_db.get_ender_channel("chan-alpha").unwrap(),
        Some(chan_rec)
    );
    assert_eq!(backup_db.get_wireless_link(&c_tx).unwrap(), Some(c_rx));
    assert_eq!(
        backup_db.get_chain_bindings(&c_chain).unwrap(),
        Some(chain_targets)
    );
    assert_eq!(
        backup_db.get_blueprint("bp-diamond-block").unwrap(),
        Some(bp_rec)
    );

    // Delete operations on primary DB
    assert!(db.delete_block(&c_ctrl).expect("delete_block"));
    assert!(db.delete_quantum(&c_qs).expect("delete_quantum"));
    assert!(db.delete_drawer("drawer-001").expect("delete_drawer"));
    assert!(db.delete_cell("cell-uuid-001").expect("delete_cell"));
    assert!(db.delete_drive(&c_drive).expect("delete_drive"));
    assert!(db.delete_ender_channel("chan-alpha").expect("delete_ender_channel"));
    assert!(db.delete_wireless_link(&c_tx).expect("delete_wireless_link"));
    assert!(db.delete_chain_bindings(&c_chain).expect("delete_chain_bindings"));
    assert!(db.delete_blueprint("bp-diamond-block").expect("delete_blueprint"));

    let empty_stats = db.stats().expect("empty stats");
    assert_eq!(empty_stats.blocks, 0);
    assert_eq!(empty_stats.quantum_storage, 0);
    assert_eq!(empty_stats.drawers, 0);
    assert_eq!(empty_stats.cells, 0);
    assert_eq!(empty_stats.drives, 0);
    assert_eq!(empty_stats.ender_channels, 0);
    assert_eq!(empty_stats.wireless_links, 0);
    assert_eq!(empty_stats.chain_bindings, 0);
    assert_eq!(empty_stats.blueprints, 0);

    drop(backup_db);
    drop(db);
    let _ = fs::remove_dir_all(&dir);
}

// ============================================================================
// 5. Topology: 6-Way BFS, Limits, Conflicts, Wireless, Power & Item Flow GC
// ============================================================================

#[test]
fn topology_bfs_limits_conflicts_wireless_and_power() {
    let mut graph = NetworkGraph::new();
    let ctrl = coord(0, 64, 0);
    graph.place_machine(NetworkMachineData::new(
        ctrl.clone(),
        "NTW_CONTROLLER",
        NodeType::Controller,
    ));

    // Place 6-way neighbors around the controller
    let north = ctrl.offset(Facing::North, 1);
    let south = ctrl.offset(Facing::South, 1);
    let east = ctrl.offset(Facing::East, 1);
    let west = ctrl.offset(Facing::West, 1);
    let up = ctrl.offset(Facing::Up, 1);
    let down = ctrl.offset(Facing::Down, 1);

    graph.place_machine(NetworkMachineData::new(
        north.clone(),
        "NTW_GRID",
        NodeType::Grid,
    ));
    graph.place_machine(NetworkMachineData::new(
        south.clone(),
        "NTW_MONITOR",
        NodeType::StorageMonitor,
    ));
    graph.place_machine(NetworkMachineData::new(
        east.clone(),
        "NTW_BRIDGE",
        NodeType::Bridge,
    ));
    graph.place_machine(NetworkMachineData::new(
        west.clone(),
        "NTW_INPUT_ONLY_MONITOR",
        NodeType::InputOnlyMonitor,
    ));
    graph.place_machine(NetworkMachineData::new(
        up.clone(),
        "NTW_OUTPUT_ONLY_MONITOR",
        NodeType::OutputOnlyMonitor,
    ));
    // Non-counted hanging leaf attached to controller
    graph.place_machine(NetworkMachineData::new(
        down.clone(),
        "NTW_EXPANSION_HANGING_GRID_NEW_STYLE",
        NodeType::HangingGrid,
    ));

    let root = graph
        .get_or_discover_root(&ctrl)
        .expect("discover 6-way network");
    assert!(!root.truncated);
    assert!(!root.has_conflict());
    assert_eq!(root.nodes.len(), 7);
    // HangingGrid does not count toward counted_nodes
    assert_eq!(root.counted_nodes, 6);
    assert_eq!(root.grids.len(), 2); // Grid + HangingGrid
    assert_eq!(root.storage_monitors, vec![south.clone()]);
    assert_eq!(root.input_only_monitors, vec![west.clone()]);
    assert_eq!(root.output_only_monitors, vec![up.clone()]);
    assert_eq!(root.bridges, vec![east.clone()]);
    assert_eq!(graph.controller_for_node(&north), Some(&ctrl));
    assert!(graph.get_cached_root(&ctrl).is_some());

    // max_nodes truncation
    let mut chain_graph = NetworkGraph::with_max_nodes(5);
    let c0 = coord(0, 70, 0);
    chain_graph.place_machine(NetworkMachineData::new(
        c0.clone(),
        "NTW_CONTROLLER",
        NodeType::Controller,
    ));
    for x in 1..=12 {
        chain_graph.place_machine(NetworkMachineData::new(
            coord(x, 70, 0),
            "NTW_BRIDGE",
            NodeType::Bridge,
        ));
    }
    let truncated = chain_graph
        .get_or_discover_root(&c0)
        .expect("discover truncated");
    assert!(truncated.truncated);
    assert_eq!(truncated.counted_nodes, 5);
    let full = discover_network(&chain_graph, &c0, DEFAULT_MAX_NODES);
    assert!(!full.truncated);
    assert_eq!(full.counted_nodes, 13);

    // Multi-controller conflict detection and resolution after removing bridge
    let mut conflict_graph = NetworkGraph::new();
    let ctrl_a = coord(0, 80, 0);
    let mid_bridge = coord(1, 80, 0);
    let ctrl_b = coord(2, 80, 0);
    conflict_graph.place_machine(NetworkMachineData::new(
        ctrl_a.clone(),
        "NTW_CONTROLLER",
        NodeType::Controller,
    ));
    conflict_graph.place_machine(NetworkMachineData::new(
        mid_bridge.clone(),
        "NTW_BRIDGE",
        NodeType::Bridge,
    ));
    conflict_graph.place_machine(NetworkMachineData::new(
        ctrl_b.clone(),
        "NTW_CONTROLLER",
        NodeType::Controller,
    ));

    let root_a = conflict_graph
        .get_or_discover_root(&ctrl_a)
        .expect("root_a");
    assert!(root_a.has_conflict());
    assert_eq!(root_a.conflicting_controllers, vec![ctrl_b.clone()]);

    // Removing the bridge invalidates cache and clears the conflict
    conflict_graph.remove_machine(&mid_bridge);
    assert!(conflict_graph.get_cached_root(&ctrl_a).is_none());
    let clean_a = conflict_graph
        .get_or_discover_root(&ctrl_a)
        .expect("rebuilt root_a");
    assert!(!clean_a.has_conflict());
    assert_eq!(clean_a.counted_nodes, 1);

    // Same-dimension & cross-dimension wireless bridging
    let mut wl_graph = NetworkGraph::new();
    let w_ctrl = coord(0, 90, 0);
    let w_tx_basic = coord(1, 90, 0);
    let w_tx_adv = coord(-1, 90, 0);
    let w_rx_same = coord(100, 90, 0);
    let w_grid_same = coord(101, 90, 0);
    let w_rx_nether = nether_coord(10, 64, 10);
    let w_drive_nether = nether_coord(11, 64, 10);

    wl_graph.place_machine(NetworkMachineData::new(
        w_ctrl.clone(),
        "NTW_CONTROLLER",
        NodeType::Controller,
    ));
    wl_graph.place_machine(NetworkMachineData::new(
        w_tx_basic.clone(),
        "NTW_NETWORK_WIRELESS_TRANSMITTER",
        NodeType::WirelessTransmitter,
    ));
    wl_graph.place_machine(NetworkMachineData::new(
        w_tx_adv.clone(),
        "NTW_EXPANSION_ADVANCED_WIRELESS_TRANSMITTER",
        NodeType::AdvancedWirelessTransmitter,
    ));
    wl_graph.place_machine(NetworkMachineData::new(
        w_rx_same.clone(),
        "NTW_NETWORK_WIRELESS_RECEIVER",
        NodeType::WirelessReceiver,
    ));
    wl_graph.place_machine(NetworkMachineData::new(
        w_grid_same.clone(),
        "NTW_GRID",
        NodeType::Grid,
    ));
    wl_graph.place_machine(NetworkMachineData::new(
        w_rx_nether.clone(),
        "NTW_NETWORK_WIRELESS_RECEIVER",
        NodeType::WirelessReceiver,
    ));
    wl_graph.place_machine(NetworkMachineData::new(
        w_drive_nether.clone(),
        "NTW_EXPANSION_CELL_DRIVE",
        NodeType::CellDrive,
    ));

    // Basic WirelessTransmitter must NOT bridge across dimensions
    wl_graph.set_wireless_link(w_tx_basic.clone(), w_rx_nether.clone());
    let root_blocked = wl_graph.get_or_discover_root(&w_ctrl).expect("wl root");
    assert!(
        !root_blocked.contains(&w_drive_nether),
        "basic WirelessTransmitter should not bridge cross-dimension"
    );

    // Basic bridges same-dim; Advanced bridges cross-dim
    wl_graph.set_wireless_link(w_tx_basic.clone(), w_rx_same.clone());
    wl_graph.set_wireless_link(w_tx_adv.clone(), w_rx_nether.clone());
    let root_wl = wl_graph
        .get_or_discover_root(&w_ctrl)
        .expect("wl root bridged");
    assert!(root_wl.contains(&w_rx_same));
    assert!(root_wl.contains(&w_grid_same));
    assert!(root_wl.contains(&w_rx_nether));
    assert!(root_wl.contains(&w_drive_nether));
    assert_eq!(root_wl.cell_drives, vec![w_drive_nether.clone()]);

    // Power aggregation, atomic deduction, addition & PowerOutlet / LinePowerOutlet
    let mut p_graph = NetworkGraph::new();
    let p_ctrl = coord(0, 100, 0);
    let cap1 = coord(1, 100, 0);
    let cap2 = coord(-1, 100, 0);
    let outlet = coord(0, 100, 1);
    let line_outlet = coord(0, 100, -1);

    p_graph.place_machine(NetworkMachineData::new(
        p_ctrl.clone(),
        "NTW_CONTROLLER",
        NodeType::Controller,
    ));
    let mut m_cap1 = NetworkMachineData::new(cap1.clone(), "NTW_CAPACITOR_1", NodeType::PowerNode);
    m_cap1.power_stored = 300;
    m_cap1.power_capacity = 1_000;
    p_graph.place_machine(m_cap1);

    let mut m_cap2 = NetworkMachineData::new(cap2.clone(), "NTW_CAPACITOR_2", NodeType::PowerNode);
    m_cap2.power_stored = 200;
    m_cap2.power_capacity = 1_000;
    p_graph.place_machine(m_cap2);

    let mut m_outlet =
        NetworkMachineData::new(outlet.clone(), "NTW_POWER_OUTLET_1", NodeType::PowerOutlet);
    m_outlet.facing = Facing::South;
    m_outlet.power_rate = 100;
    p_graph.place_machine(m_outlet);

    let mut m_line = NetworkMachineData::new(
        line_outlet.clone(),
        "NTW_EXPANSION_LINE_POWER_OUTLET_1",
        NodeType::LinePowerOutlet,
    );
    m_line.facing = Facing::North;
    m_line.power_rate = 50;
    m_line.max_distance = 3;
    p_graph.place_machine(m_line);

    assert_eq!(p_graph.aggregate_network_power(&p_ctrl), (500, 2_000));
    // Atomic deduction fails without mutating any PowerNode when insufficient
    assert!(!p_graph.consume_network_power(&p_ctrl, 600));
    assert_eq!(p_graph.aggregate_network_power(&p_ctrl), (500, 2_000));
    // Atomic deduction succeeds
    assert!(p_graph.consume_network_power(&p_ctrl, 400));
    assert_eq!(p_graph.aggregate_network_power(&p_ctrl), (100, 2_000));
    // Power addition caps at total capacity
    let added = p_graph.add_network_power(&p_ctrl, 5_000);
    assert_eq!(added, 1_900);
    assert_eq!(p_graph.aggregate_network_power(&p_ctrl), (2_000, 2_000));

    // Tick outlets: 1x PowerOutlet (100) + 3x LinePowerOutlet targets (50 each) = 250 total
    let deliveries = p_graph.tick_power_outlets(&p_ctrl);
    assert_eq!(deliveries.len(), 4);
    assert!(deliveries.contains(&(outlet.offset(Facing::South, 1), 100)));
    for dist in 1..=3 {
        assert!(deliveries.contains(&(line_outlet.offset(Facing::North, dist), 50)));
    }
    assert_eq!(p_graph.aggregate_network_power(&p_ctrl), (1_750, 2_000));

    // Cache invalidation via invalidate_near & invalidate_all
    assert!(p_graph.get_cached_root(&p_ctrl).is_some());
    p_graph.invalidate_near(&cap1);
    assert!(p_graph.get_cached_root(&p_ctrl).is_none());
    assert!(p_graph.get_or_discover_root(&p_ctrl).is_some());
    p_graph.invalidate_all();
    assert!(p_graph.get_cached_root(&p_ctrl).is_none());

    // ItemFlowTracker: record_in, record_out, net_delta, deadline GC & threshold GC
    let mut tracker = ItemFlowTracker::new();
    let diamond = ItemKey::vanilla("minecraft:diamond");
    let coal = ItemKey::vanilla("minecraft:coal");
    let ctrl2 = coord(50, 64, 50);

    tracker.record_in(&p_ctrl, diamond.clone(), 120, 1_000);
    tracker.record_out(&p_ctrl, diamond.clone(), 45, 1_100);
    tracker.record_in(&p_ctrl, coal.clone(), 300, 1_000);
    assert_eq!(tracker.event_count(&p_ctrl), 3);

    let d_flow = tracker.get_flow(&p_ctrl, &diamond).expect("diamond flow");
    assert_eq!(d_flow.total_in, 120);
    assert_eq!(d_flow.total_out, 45);
    assert_eq!(d_flow.net_delta(), 75);
    assert_eq!(tracker.get_flows(&p_ctrl).len(), 2);

    // Deadline GC prunes expired coal record (age 1100 > deadline 1050) while keeping diamond (age 1000)
    let removed_deadline = tracker.gc(100, 1_050, 2_100);
    assert_eq!(removed_deadline, 1);
    assert!(tracker.get_flow(&p_ctrl, &coal).is_none());
    assert!(tracker.get_flow(&p_ctrl, &diamond).is_some());

    // Threshold GC clears ctrl2 bucket once event_count > threshold
    for i in 0..5 {
        tracker.record_in(&ctrl2, coal.clone(), 10, 2_100 + i);
    }
    assert_eq!(tracker.event_count(&ctrl2), 5);
    let removed_threshold = tracker.gc(3, 60_000, 2_200);
    assert_eq!(removed_threshold, 1);
    assert_eq!(tracker.event_count(&ctrl2), 0);

    tracker.clear_controller(&p_ctrl);
    assert!(tracker.get_flows(&p_ctrl).is_empty());
}

// ============================================================================
// 6. Storage: Quantum 0-8 + Advanced, Drawers 1-13, CellNet & AccessModes
// ============================================================================

#[test]
fn storage_quantum_drawer_cellnet_and_access_modes() {
    let diamond = ItemKey::vanilla("minecraft:diamond");
    let iron = ItemKey::vanilla("minecraft:iron_ingot");
    let gold = ItemKey::vanilla("minecraft:gold_ingot");
    let emerald = ItemKey::vanilla("minecraft:emerald");

    // --- A. Quantum Storage Tiers 0..=8 + Advanced ---
    assert_eq!(QUANTUM_TIER_LIMITS.len(), 9);
    for tier in 0u8..=8 {
        let mut qs = QuantumStorageState::for_tier(tier);
        assert_eq!(qs.limit, QUANTUM_TIER_LIMITS[tier as usize]);
        assert!(!qs.supports_custom_max);
        assert!(!qs.set_custom_limit(123));
        if tier > 0 {
            assert!(qs.limit > QUANTUM_TIER_LIMITS[(tier - 1) as usize]);
        }
    }
    assert_eq!(QUANTUM_TIER_LIMITS[8], i32::MAX as i64);

    // Advanced Quantum Storage supports custom limits
    let mut adv_qs = QuantumStorageState::advanced(100);
    assert!(adv_qs.supports_custom_max);
    assert!(adv_qs.set_custom_limit(200));
    assert_eq!(adv_qs.limit, 200);
    assert!(!adv_qs.set_custom_limit(0));

    // Deposit, withdraw, void_excess, lock/unlock
    assert_eq!(adv_qs.deposit(&diamond, 150, MatchOption::Exact, false), 150);
    assert_eq!(adv_qs.available_space(), 50);
    // Without void_excess, only remaining 50 accepted
    assert_eq!(adv_qs.deposit(&diamond, 100, MatchOption::Exact, false), 50);
    assert_eq!(adv_qs.amount, 200);
    // With void_excess enabled, excess is accepted/voided without exceeding limit
    assert!(adv_qs.toggle_void_excess());
    assert_eq!(adv_qs.deposit(&diamond, 500, MatchOption::Exact, false), 500);
    assert_eq!(adv_qs.amount, 200);
    // Wrong item is never accepted
    assert_eq!(adv_qs.deposit(&iron, 10, MatchOption::Exact, false), 0);

    // Lock preserves bound item at 0; unlock clears it
    adv_qs.set_locked(true);
    assert_eq!(adv_qs.withdraw(&ItemRequest::new(diamond.clone(), 200)), 200);
    assert_eq!(adv_qs.amount, 0);
    assert_eq!(adv_qs.item, Some(diamond.clone()));
    assert_eq!(adv_qs.deposit(&iron, 5, MatchOption::Exact, false), 0);
    adv_qs.set_locked(false);
    assert!(adv_qs.is_empty());

    // Anti-quantum-in-quantum check
    let quantum_item = ItemKey::custom("minecraft:chest", "NTW_QUANTUM_STORAGE_1", None);
    assert!(is_quantum_storage_item(&quantum_item));
    let mut qs_guard = QuantumStorageState::for_tier(1);
    assert_eq!(
        qs_guard.deposit(&quantum_item, 1, MatchOption::Exact, true),
        0,
        "ban_quantum_in_quantum=true must reject quantum storage items"
    );
    assert_eq!(
        qs_guard.deposit(&quantum_item, 1, MatchOption::Exact, false),
        1,
        "ban_quantum_in_quantum=false must allow quantum storage items"
    );

    // --- B. Drawers Tiers 1..=13 + Upgrade Preserving Items ---
    assert_eq!(StorageUnitType::ALL.len(), 13);
    for (idx, ut) in StorageUnitType::ALL.iter().enumerate() {
        let tier = (idx + 1) as u8;
        assert_eq!(ut.tier(), tier);
        assert_eq!(StorageUnitType::from_tier(tier), Some(*ut));
        assert!(ut.max_types() > 0);
        assert!(ut.max_each() > 0);
        if tier < 13 {
            assert_eq!(ut.next(), StorageUnitType::from_tier(tier + 1));
        } else {
            assert_eq!(ut.next(), None);
        }
    }

    let mut drawer = DrawerState::from_tier(1).expect("drawer tier 1");
    let tier1_max_each = drawer.max_each();
    assert_eq!(drawer.deposit(&diamond, 100, MatchOption::Exact), 100);
    assert_eq!(drawer.deposit(&iron, 50, MatchOption::Exact), 50);
    assert!(drawer.upgrade_next());
    assert_eq!(drawer.unit_type, StorageUnitType::Mini);
    assert!(drawer.upgrade_tier(StorageUnitType::EndGameMax));
    assert!(drawer.max_each() > tier1_max_each);
    assert_eq!(drawer.count_of(&diamond, MatchOption::Exact), 100);
    assert_eq!(drawer.count_of(&iron, MatchOption::Exact), 50);
    assert!(!drawer.upgrade_next(), "EndGameMax cannot upgrade further");

    // --- C. CellNet: Cell Upgrades, Accept Rules, CellDrive, EnderDrive & Converters ---
    assert_eq!(CellTier::ALL.len(), 16);
    let mut cell = CellState::new("cell-main", CellTier::T4);
    assert_eq!(cell.max_types, 1);
    assert_eq!(cell.deposit(&diamond, 500, MatchOption::Exact), 500);
    // Second type rejected before upgrading max_types
    assert_eq!(cell.deposit(&iron, 100, MatchOption::Exact), 0);
    // Upgrade max_types up to CELL_DEFAULT_MAX_ITEM_TYPES (64)
    let added_types = cell.upgrade_max_types(100, CELL_DEFAULT_MAX_ITEM_TYPES);
    assert_eq!(added_types, CELL_DEFAULT_MAX_ITEM_TYPES - 1);
    assert_eq!(cell.max_types, CELL_DEFAULT_MAX_ITEM_TYPES);
    assert_eq!(cell.deposit(&iron, 250, MatchOption::Exact), 250);

    // CellAcceptRules: oversized NBT and used cells rejected
    let oversized = ItemKey::vanilla("minecraft:written_book")
        .with_nbt(vec![0xAB; CELL_MAX_ITEM_NBT_BYTES + 1]);
    assert!(CellAcceptRules::is_nbt_oversized(&oversized));
    assert_eq!(cell.deposit(&oversized, 1, MatchOption::Exact), 0);

    let used_cell_item =
        ItemKey::custom("minecraft:nether_star", "NTW_EXPANSION_CELL_1", None).with_nbt(vec![1, 2]);
    assert!(CellAcceptRules::is_used_cell(&used_cell_item));
    assert_eq!(cell.deposit(&used_cell_item, 1, MatchOption::Exact), 0);

    // CellDrive capacity (10 cells) + whitelist access control
    let mut drive = CellDriveState::new(Some("owner-1".to_string()));
    assert!(drive.can_access("owner-1"));
    assert!(!drive.can_access("guest-2"));
    assert!(drive.add_whitelist("guest-2"));
    assert!(drive.can_access("guest-2"));
    assert!(drive.remove_whitelist("guest-2"));
    assert!(!drive.can_access("guest-2"));
    for i in 0..CELL_DRIVE_MAX_CELLS {
        assert!(drive.insert_cell(format!("c-{i}")));
    }
    assert!(!drive.insert_cell("c-overflow"));
    assert!(!drive.insert_cell("c-0"));
    assert!(drive.remove_cell("c-0"));

    // CellConverter lossless transfers (Quantum <-> Cell <-> Drawer)
    let mut src_qs = QuantumStorageState::for_tier(2);
    src_qs.deposit(&gold, 1_000, MatchOption::Exact, false);
    let mut conv_cell = CellState::new("cell-conv", CellTier::T3);
    conv_cell.upgrade_max_types(4, CELL_DEFAULT_MAX_ITEM_TYPES);
    conv_cell.void_excess = true; // must NOT destroy items during conversion
    let moved_q2c = transfer_quantum_to_cell(&mut src_qs, &mut conv_cell, Some(400));
    assert_eq!(moved_q2c, 400);
    assert_eq!(src_qs.amount, 600);
    assert_eq!(conv_cell.count_of(&gold, MatchOption::Exact), 400);

    let mut dst_qs = QuantumStorageState::for_tier(2);
    let moved_c2q = transfer_cell_to_quantum(&mut conv_cell, &mut dst_qs, &gold, Some(150), false);
    assert_eq!(moved_c2q, 150);
    assert_eq!(dst_qs.amount, 150);
    assert_eq!(conv_cell.count_of(&gold, MatchOption::Exact), 250);

    let mut conv_drawer = DrawerState::from_tier(3).expect("drawer tier 3");
    let moved_c2d = transfer_cell_to_drawer(&mut conv_cell, &mut conv_drawer, Some(&gold), None);
    assert_eq!(moved_c2d, 250);
    assert_eq!(conv_drawer.count_of(&gold, MatchOption::Exact), 250);
    assert_eq!(conv_cell.count_of(&gold, MatchOption::Exact), 0);

    let moved_d2c = transfer_drawer_to_cell(&mut conv_drawer, &mut conv_cell, Some(&gold), Some(100));
    assert_eq!(moved_d2c, 100);
    assert_eq!(conv_drawer.count_of(&gold, MatchOption::Exact), 150);

    let moved_q2d = transfer_quantum_to_drawer(&mut src_qs, &mut conv_drawer, Some(200));
    assert_eq!(moved_q2d, 200);
    let moved_d2q = transfer_drawer_to_quantum(&mut conv_drawer, &mut dst_qs, &gold, Some(50), false);
    assert_eq!(moved_d2q, 50);

    // CellQuantumConverter: splits cell contents into bounded QuantumStorages losslessly
    let mut split_cell = CellState::new("cell-split", CellTier::T4);
    split_cell.upgrade_max_types(2, CELL_DEFAULT_MAX_ITEM_TYPES);
    split_cell.deposit(&diamond, 250, MatchOption::Exact);
    split_cell.deposit(&emerald, 120, MatchOption::Exact);
    let quantums = convert_cell_to_quantums(&mut split_cell, 100, false);
    assert_eq!(split_cell.total_stored(), 0);
    let total_out: i64 = quantums.iter().map(|q| q.amount).sum();
    assert_eq!(total_out, 370);
    assert!(quantums.iter().all(|q| q.amount <= 100));

    // CellCleaner (`clear`) empties cell and returns all removed stacks
    let cleaned = conv_cell.clear();
    assert_eq!(cleaned.len(), 1);
    assert_eq!(cleaned[0].amount, 100);
    assert_eq!(conv_cell.total_stored(), 0);

    // --- D. Unified StorageRegistry: EnderDrive Dedup, Priority & AccessModes ---
    let mut reg = StorageRegistry::new();

    // Shared EnderDrive channel across two EnderDrive coordinates (must NOT double-count!)
    let ed1 = coord(10, 64, 0);
    let ed2 = coord(20, 64, 0);
    let mut shared_cell = CellState::new("ender-cell-1", CellTier::T4);
    shared_cell.upgrade_max_types(4, CELL_DEFAULT_MAX_ITEM_TYPES);
    shared_cell.deposit(&emerald, 777, MatchOption::Exact);
    reg.cells.insert("ender-cell-1".to_string(), shared_cell);

    let mut ch = EnderChannelState::new("shared-vault");
    assert!(ch.insert_cell("ender-cell-1"));
    reg.ender_channels.insert("shared-vault".to_string(), ch);
    reg.ender_drives.insert(
        ed1.clone(),
        EnderDriveState::new(Some("shared-vault".to_string()), Some("owner-1".to_string())),
    );
    reg.ender_drives.insert(
        ed2.clone(),
        EnderDriveState::new(Some("shared-vault".to_string()), Some("owner-1".to_string())),
    );

    let shared_view = [(ed1.clone(), AccessMode::ReadWrite), (ed2.clone(), AccessMode::ReadWrite)];
    assert_eq!(
        reg.network_count(&shared_view, &emerald, MatchOption::Exact),
        777,
        "shared EnderChannel cell must be deduplicated"
    );

    // Deposit priority order:
    // 1. Existing matching Quantum Storage -> 2. Drawer -> 3. CellDrive -> 4. Empty Quantum ->
    // 5. NetworkCell -> 6. SimpleStorageChest -> 7. VanillaContainer
    let c_qs_match = coord(0, 65, 1);
    let c_drawer = coord(0, 65, 2);
    let c_drive = coord(0, 65, 3);
    let c_qs_empty = coord(0, 65, 4);
    let c_ncell = coord(0, 65, 5);
    let c_schest = coord(0, 65, 6);
    let c_vanilla = coord(0, 65, 7);

    let mut qs_match = QuantumStorageState::new(100, false);
    qs_match.deposit(&diamond, 90, MatchOption::Exact, false); // 10 space left
    reg.quantum_storages.insert(c_qs_match.clone(), qs_match);

    let mut prio_drawer = DrawerState::from_tier(1).expect("tier 1");
    prio_drawer.deposit(&diamond, prio_drawer.max_each() - 20, MatchOption::Exact); // 20 space left
    reg.drawers.insert(c_drawer.clone(), prio_drawer);

    let mut prio_cell = CellState::new("prio-cell", CellTier::T1); // 64 cap
    prio_cell.deposit(&diamond, 34, MatchOption::Exact); // 30 space left
    reg.cells.insert("prio-cell".to_string(), prio_cell);
    let mut prio_drive = CellDriveState::new(None);
    prio_drive.insert_cell("prio-cell");
    reg.cell_drives.insert(c_drive.clone(), prio_drive);

    reg.quantum_storages
        .insert(c_qs_empty.clone(), QuantumStorageState::new(40, false));
    reg.network_cells
        .insert(c_ncell.clone(), NetworkCellState::new());
    reg.simple_chests
        .insert(c_schest.clone(), SimpleStorageChestState::with_slots(1));
    reg.vanilla_containers
        .insert(c_vanilla.clone(), VanillaContainerSnapshot::new(1));

    // Pass coords in reverse order to prove priority order is enforced regardless of list order
    let prio_nodes = vec![
        (c_vanilla.clone(), AccessMode::ReadWrite),
        (c_schest.clone(), AccessMode::ReadWrite),
        (c_ncell.clone(), AccessMode::ReadWrite),
        (c_qs_empty.clone(), AccessMode::ReadWrite),
        (c_drive.clone(), AccessMode::ReadWrite),
        (c_drawer.clone(), AccessMode::ReadWrite),
        (c_qs_match.clone(), AccessMode::ReadWrite),
    ];

    // Deposit 10 + 20 + 30 + 40 + 5 = 105 diamonds:
    // fills qs_match (+10), drawer (+20), cell_drive (+30), qs_empty (+40), network_cell (+5)
    let deposited = reg.network_deposit(&prio_nodes, &diamond, 105, false);
    assert_eq!(deposited, 105);
    assert_eq!(reg.quantum_storages[&c_qs_match].amount, 100);
    assert_eq!(
        reg.drawers[&c_drawer].count_of(&diamond, MatchOption::Exact),
        reg.drawers[&c_drawer].max_each()
    );
    assert_eq!(reg.cells["prio-cell"].count_of(&diamond, MatchOption::Exact), 64);
    assert_eq!(reg.quantum_storages[&c_qs_empty].amount, 40);
    assert_eq!(reg.network_cells[&c_ncell].count_of(&diamond, MatchOption::Exact), 5);
    assert_eq!(reg.simple_chests[&c_schest].count_of(&diamond, MatchOption::Exact), 0);
    assert_eq!(reg.vanilla_containers[&c_vanilla].count_of(&diamond, MatchOption::Exact), 0);

    // AccessMode enforcement: InputOnly, OutputOnly, Locked, ReadWrite
    let c_in = coord(0, 66, 1);
    let c_out = coord(0, 66, 2);
    let c_lock = coord(0, 66, 3);
    let c_rw = coord(0, 66, 4);

    let mut qs_in = QuantumStorageState::new(100, false);
    qs_in.deposit(&iron, 10, MatchOption::Exact, false);
    reg.quantum_storages.insert(c_in.clone(), qs_in);

    let mut qs_out = QuantumStorageState::new(100, false);
    qs_out.deposit(&iron, 25, MatchOption::Exact, false);
    reg.quantum_storages.insert(c_out.clone(), qs_out);

    let mut qs_lock = QuantumStorageState::new(100, false);
    qs_lock.deposit(&iron, 50, MatchOption::Exact, false);
    reg.quantum_storages.insert(c_lock.clone(), qs_lock);

    let mut qs_rw = QuantumStorageState::new(100, false);
    qs_rw.deposit(&iron, 15, MatchOption::Exact, false);
    reg.quantum_storages.insert(c_rw.clone(), qs_rw);

    let access_nodes = vec![
        (c_in.clone(), AccessMode::InputOnly),
        (c_out.clone(), AccessMode::OutputOnly),
        (c_lock.clone(), AccessMode::Locked),
        (c_rw.clone(), AccessMode::ReadWrite),
    ];

    // Readable count only includes OutputOnly (25) + ReadWrite (15) = 40
    assert_eq!(reg.network_count(&access_nodes, &iron, MatchOption::Exact), 40);
    let all_visible = reg.network_all_items(&access_nodes);
    assert_eq!(all_visible.len(), 1);
    assert_eq!(all_visible[0].amount, 40);

    // Deposit goes to InputOnly (90 space) + ReadWrite (85 space) = 175 max; OutputOnly & Locked untouched
    let dep_iron = reg.network_deposit(&access_nodes, &iron, 200, false);
    assert_eq!(dep_iron, 175);
    assert_eq!(reg.quantum_storages[&c_in].amount, 100);
    assert_eq!(reg.quantum_storages[&c_out].amount, 25);
    assert_eq!(reg.quantum_storages[&c_lock].amount, 50);
    assert_eq!(reg.quantum_storages[&c_rw].amount, 100);

    // Withdraw can only pull from OutputOnly (25) + ReadWrite (100) = 125; InputOnly & Locked untouched
    let withdrawn = reg.network_withdraw(&access_nodes, &ItemRequest::new(iron.clone(), 500));
    assert_eq!(withdrawn, 125);
    assert_eq!(reg.quantum_storages[&c_in].amount, 100);
    assert_eq!(reg.quantum_storages[&c_out].amount, 0);
    assert_eq!(reg.quantum_storages[&c_lock].amount, 50);
    assert_eq!(reg.quantum_storages[&c_rw].amount, 0);
}
