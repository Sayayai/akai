//! Exhaustive Component Test Suite 3:
//! GridSearchEngine (ASCII/CJK/Pinyin/Sort/strip_color_codes),
//! GuiEffectBatch QuantumDeposit/DepositAll & pending_input cleanup,
//! All Survival Workbenches rendering,
//! All 18+ Tools (canonical IDs, ItemMover anti-overwrite, AdminDebugger OP check),
//! Commands & Tab-Completion, World Bridge Furnace Fuel fix,
//! and Existing Akai Module Audit Regression Checks.

use akai::modules::networks::commands::{
    CommandContext, execute_command, parse_command_tokens, suggest_arguments,
};
use akai::modules::networks::crafting::RecipeRegistry;
use akai::modules::networks::gui::{
    GridSearchEngine, GuiAction, GuiKind, GuiSessionManager, strip_color_codes,
};
use akai::modules::networks::gui_runtime::{apply_gui_action, render_gui_kind};
use akai::modules::networks::storage::{QuantumStorageState, StorageRegistry};
use akai::modules::networks::tools::{
    ToolData, ToolInteractionContext, ToolKind, handle_tool_use,
};
use akai::modules::networks::topology::NetworkGraph;
use akai::modules::networks::types::{
    BlockCoord, CraftType, ItemKey, MatchOption, NetworkMachineData, NodeType, SortOrder,
    StoredItemStack,
};
use akai::modules::networks::workbench_gui::{
    MockPlayerInventory, WorkbenchSession, build_full_recipe_registry,
    render_storage_upgrade_table_gui, render_workbench_gui,
};
use akai::modules::networks::world_bridge::{
    is_vanilla_container_block, is_vanilla_furnace_block, is_vanilla_furnace_fuel,
};
use akai::modules::quick_shulker::registry::is_shulker_box_id;
use akai::util::i18n;

fn ow(x: i32, y: i32, z: i32) -> BlockCoord {
    BlockCoord::new("minecraft:overworld", x, y, z)
}

#[test]
fn test_grid_search_engine_strip_color_codes_and_all_sorts() {
    assert_eq!(strip_color_codes("§a§l量子存储"), "量子存储");
    assert_eq!(strip_color_codes("&6Diamond &rSword"), "Diamond Sword");
    assert_eq!(strip_color_codes("Q&Z & Co."), "Q&Z & Co.");

    let engine = GridSearchEngine::new(true);
    let items = vec![
        StoredItemStack::new(
            ItemKey::custom("minecraft:diamond", "NTW_CONTROLLER", Some("§b网络控制器".into())),
            10,
        ),
        StoredItemStack::new(ItemKey::vanilla("minecraft:oak_log"), 500),
        StoredItemStack::new(
            ItemKey::custom("minecraft:chest", "NTW_QUANTUM_STORAGE_1", Some("§e量子存储 1".into())),
            50,
        ),
    ];

    let r_ascii = engine.filter_and_sort(&items, Some("OAK_LOG"), SortOrder::AmountDesc);
    assert_eq!(r_ascii.len(), 1);
    assert_eq!(r_ascii[0].key.item_id.as_ref(), "minecraft:oak_log");

    let r_cjk = engine.filter_and_sort(&items, Some("控制器"), SortOrder::AmountDesc);
    assert_eq!(r_cjk.len(), 1);

    let r_py = engine.filter_and_sort(&items, Some("lzcc"), SortOrder::AmountDesc);
    assert_eq!(r_py.len(), 1);
    assert_eq!(r_py[0].key.custom_item_id.as_deref(), Some("NTW_QUANTUM_STORAGE_1"));

    assert_eq!(engine.filter_and_sort(&items, None, SortOrder::AmountDesc)[0].amount, 500);
    assert_eq!(engine.filter_and_sort(&items, None, SortOrder::AmountAsc)[0].amount, 10);
    assert_eq!(engine.filter_and_sort(&items, None, SortOrder::Alphabetical).len(), 3);
    assert_eq!(engine.filter_and_sort(&items, None, SortOrder::ItemId).len(), 3);
}

#[test]
fn test_gui_quantum_deposit_and_session_pending_input_cleanup() {
    let mut graph = NetworkGraph::new();
    let mut storage = StorageRegistry::new();
    let ctrl = ow(0, 64, 0);
    let qs_c = ow(1, 64, 0);
    graph.place_machine(NetworkMachineData::new(ctrl, "NTW_CONTROLLER", NodeType::Controller));

    let log = ItemKey::vanilla("minecraft:oak_log");
    let mut qs = QuantumStorageState::for_tier(1);
    qs.deposit(&log, 64, MatchOption::Exact, true);
    storage.quantum_storages.insert(qs_c, qs);

    let mut gui_mgr = GuiSessionManager::new();
    let recipes = RecipeRegistry::with_vanilla_defaults();
    let player_uuid: u128 = 42;

    let kind = GuiKind::QuantumStorage { coord: qs_c };
    let cfg = akai::modules::networks::config::NetworksConfig::default();
    let view = render_gui_kind(&kind, &mut graph, &storage, &recipes, &cfg, true, true);
    assert!(view.rows == 3 || view.rows == 6);
    assert!(!view.title.is_empty());

    let batch = apply_gui_action(
        player_uuid,
        GuiAction::QuantumDeposit {
            coord: qs_c,
            amount: 32,
        },
        &mut graph,
        &mut storage,
        &recipes,
        &mut gui_mgr,
        true,
    );
    assert_eq!(batch.consume_items.len(), 1);
    assert_eq!(batch.consume_items[0].1, 32);
    assert_eq!(batch.quantum_deposits.len(), 1);
    assert_eq!(batch.quantum_deposits[0].0, qs_c);
    assert_eq!(batch.quantum_deposits[0].2, 32);

    gui_mgr.clear_pending_input(player_uuid);
    assert!(!gui_mgr.has_pending_input(player_uuid));
}

#[test]
fn test_all_survival_workbenches_render() {
    let reg = build_full_recipe_registry(true);
    let inv = MockPlayerInventory::new();
    for craft_type in [
        CraftType::ExpansionWorkbench,
        CraftType::QuantumWorkbench,
        CraftType::CraftingTable,
    ] {
        let session = WorkbenchSession::new(None, craft_type, true);
        let view = render_workbench_gui(&session, &reg, &inv);
        assert_eq!(view.rows, 6);
        assert!(!view.title.is_empty());
    }
    let up_session = WorkbenchSession::new(None, CraftType::ExpansionWorkbench, true);
    let upgrade_view = render_storage_upgrade_table_gui(&up_session, &reg, &inv);
    assert_eq!(upgrade_view.rows, 6);
    assert!(!upgrade_view.title.is_empty());
}

#[test]
fn test_tools_canonical_ids_item_mover_anti_overwrite_and_remote_tiers() {
    for (id, expected) in [
        ("NTW_REMOTE", ToolKind::NetworkRemote { tier: 1 }),
        ("NTW_REMOTE_EMPOWERED", ToolKind::NetworkRemote { tier: 2 }),
        ("NTW_REMOTE_PRISTINE", ToolKind::NetworkRemote { tier: 3 }),
        ("NTW_REMOTE_4", ToolKind::NetworkRemote { tier: 4 }),
        ("NTW_RAKE_1", ToolKind::NetworkRake),
        ("NTW_RAKE_2", ToolKind::NetworkRake),
        ("NTW_RAKE_3", ToolKind::NetworkRake),
        ("NTW_DEBUG_STICK", ToolKind::NetworkAdminDebugger),
        ("NTW_EXPANSION_RUNE_COLLECT", ToolKind::CollectRune),
    ] {
        assert_eq!(
            ToolKind::from_item_id(id),
            Some(expected),
            "ToolKind::from_item_id failed for {}",
            id
        );
    }

    assert_eq!(
        ToolKind::from_item_id("NTW_EXPANSION_ITEM_FLOW_VIEWER"),
        None,
        "NTW_EXPANSION_ITEM_FLOW_VIEWER is a placeable block, not a tool"
    );
    assert!(
        ToolKind::from_item_id("NTW_EXPANSION_ENDER_CHANNEL_CONTROLLER").is_some(),
        "NTW_EXPANSION_ENDER_CHANNEL_CONTROLLER must resolve to a ToolKind"
    );

    let diamond = ItemKey::vanilla("minecraft:diamond");
    let emerald = ItemKey::vanilla("minecraft:emerald");
    let target = ow(5, 64, 5);
    let filled_data = ToolData::ItemMoverBuffer {
        stored: Some(StoredItemStack::new(diamond, 64)),
    };
    let mut ctx = ToolInteractionContext::new(1, ow(4, 64, 5));
    ctx.sneaking = true;
    ctx.target_coord = Some(target);
    ctx.secondary_item = Some(StoredItemStack::new(emerald, 16));

    let res = handle_tool_use(ToolKind::ItemMover, &filled_data, &ctx);
    assert!(!res.success, "ItemMover must refuse Shift+Right-Click when buffer is non-empty");

    ctx.sneaking = false;
    let res_dep = handle_tool_use(ToolKind::ItemMover, &filled_data, &ctx);
    assert!(res_dep.success);
    assert_eq!(res_dep.updated_tool_data, Some(ToolData::ItemMoverBuffer { stored: None }));

    let mut non_op_ctx = ToolInteractionContext::new(2, ow(0, 64, 0));
    non_op_ctx.target_coord = Some(ow(1, 64, 0));
    let dbg_res = handle_tool_use(ToolKind::NetworkAdminDebugger, &ToolData::None, &non_op_ctx);
    assert!(!dbg_res.success);
}

#[test]
fn test_commands_tab_completion_world_bridge_fuel_and_akai_regressions() {
    let cmd = parse_command_tokens(&["help"]).expect("parse help");
    let ctx = CommandContext {
        sender_uuid: Some(1),
        sender_name: "Saya".to_string(),
        is_op: true,
        status: akai::modules::networks::commands::RuntimeStatusSnapshot { network_count: 1, total_nodes: 4, open_gui_sessions: 0, debug_enabled: false, cached_entries: 0 },
        registered_items: vec![],
        inspected_network: None,
        targeted_storage: None,
    };
    let out = execute_command(cmd, &ctx);
    assert!(!out.messages.is_empty());

    let sugg = suggest_arguments(&["gi"], true, &[], &[]);
    assert!(sugg.iter().any(|s| s == "give"));

    // World Bridge furnace fuel fix: wooden slabs YES, stone/mineral slabs NO!
    assert!(is_vanilla_furnace_block("minecraft:blast_furnace"));
    assert!(is_vanilla_container_block("minecraft:barrel"));
    assert!(is_vanilla_furnace_fuel("minecraft:oak_slab"));
    assert!(is_vanilla_furnace_fuel("minecraft:cherry_slab"));
    assert!(is_vanilla_furnace_fuel("minecraft:bamboo_mosaic_slab"));
    assert!(!is_vanilla_furnace_fuel("minecraft:stone_slab"), "stone_slab is NOT fuel!");
    assert!(!is_vanilla_furnace_fuel("minecraft:cobblestone_slab"));
    assert!(!is_vanilla_furnace_fuel("minecraft:deepslate_brick_slab"));
    assert!(!is_vanilla_furnace_fuel("minecraft:quartz_slab"));

    // Existing Akai module regression: UTF-8 safe is_shulker_box_id
    assert!(is_shulker_box_id("minecraft:shulker_box"));
    assert!(is_shulker_box_id("minecraft:cyan_shulker_box"));
    assert!(!is_shulker_box_id("minecraft:潜影盒_shulker"));
    assert!(!is_shulker_box_id("潜影盒"));

    // i18n zero-alloc lookup & synced keys
    let placed_zh = i18n::get_for("zh-CN", "networks.placed");
    assert_ne!(placed_zh, "networks.placed");
    let list_hdr_en = i18n::get_for("en-US", "networks.cmd.list_header");
    assert!(list_hdr_en.contains("{items}"), "list_header must include {{items}}");
}
