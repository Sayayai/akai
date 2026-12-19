//! Module E2E: Full NetworksExpansion Runtime Test Suite
//! - All 13+ machine GUIs (27/54 vanilla slots) render + click -> `apply_gui_action` roundtrips
//! - `PendingChatInput` + `handle_player_chat_input` (English/Pinyin search, custom amount, Quantum limit, EnderDrive channel)
//! - Live `tick_all_networks` multi-tick engine (cargo, line transfer, chain grabber/pusher, auto-crafter, power outlets, item flow & GC)
//! - Full SQLite `flush_runtime_to_db` -> restart -> `hydrate_runtime_from_db` lossless roundtrip
//! - `apply_all_tool_effects`, `build_targeted_storage_snapshot`, `build_inspected_network_stats`, and `apply_storage_command_mutation`

use std::collections::HashSet;

use akai::modules::networks::config::NetworksConfig;
use akai::modules::networks::crafting::{
    AssemblyCardData, AssemblyDriveState, CraftLimit, CraftingBlueprint, CraftingRecipe,
    RecipeRegistry,
};
use akai::modules::networks::gui::{
    ClickType, GuiAction, GuiKind, GuiSessionManager, GuiView, PendingChatInput, SlotTag,
};
use akai::modules::networks::gui_runtime::{
    apply_gui_action, gui_kind_for_machine, handle_player_chat_input, render_gui_kind,
};
use akai::modules::networks::persistence::NetworksDatabase;
use akai::modules::networks::storage::{
    CellDriveState, CellState, CellTier, DrawerState, EnderChannelState, EnderDriveState,
    QuantumStorageState, StorageRegistry, StorageUnitType,
};
use akai::modules::networks::tick_engine::{
    VirtualWorldInventories, flush_runtime_to_db, hydrate_runtime_from_db, tick_all_networks,
};
use akai::modules::networks::tool_runtime::{
    apply_all_tool_effects, apply_storage_command_mutation, build_inspected_network_stats,
    build_targeted_storage_snapshot,
};
use akai::modules::networks::tools::{
    ToolData, ToolEffect, ToolInteractionContext, ToolKind, ToolMessage, ToolResult,
    handle_tool_use,
};
use akai::modules::networks::topology::NetworkGraph;
use akai::modules::networks::types::{
    BlockCoord, CraftType, Facing, FilterMode, ItemKey, MatchOption, NetworkMachineData, NodeType,
    SortOrder, StoredItemStack, TransferDirection,
};

fn coord(x: i32, y: i32, z: i32) -> BlockCoord {
    BlockCoord::new("minecraft:overworld", x, y, z)
}

fn assert_vanilla_chest_view(view: &GuiView, label: &str) {
    assert!(
        view.rows == 3 || view.rows == 6,
        "{label}: expected 3 or 6 vanilla chest rows, got {}",
        view.rows
    );
    let slots = view.slot_count();
    assert!(
        slots == 27 || slots == 54,
        "{label}: expected strictly 27 or 54 vanilla slots, got {slots}"
    );
    assert_eq!(
        slots,
        usize::from(view.rows) * 9,
        "{label}: slot count must equal rows * 9"
    );
}

fn find_slot_by_tag<F>(view: &GuiView, pred: F) -> usize
where
    F: Fn(&SlotTag) -> bool,
{
    view.slots
        .iter()
        .enumerate()
        .find_map(|(idx, slot)| {
            slot.as_ref()
                .and_then(|item| item.tag.as_ref())
                .filter(|tag| pred(tag))
                .map(|_| idx)
        })
        .expect("expected matching SlotTag in rendered GuiView")
}

fn build_test_recipes() -> RecipeRegistry {
    let mut recipes = RecipeRegistry::with_vanilla_defaults();
    let mut plank_inputs: [Option<ItemKey>; 9] = Default::default();
    plank_inputs[0] = Some(ItemKey::vanilla("minecraft:oak_log"));
    recipes.register_recipe(CraftingRecipe {
        id: "test:oak_planks".to_string(),
        craft_type: CraftType::CraftingTable,
        inputs: plank_inputs,
        output: StoredItemStack::new(ItemKey::vanilla("minecraft:oak_planks"), 4),
        shapeless: false,
    });
    recipes
}

// ============================================================================
// 1. All 13 Machine GUIs Render & Click Roundtrip
// ============================================================================

#[test]
fn test_all_13_machine_guis_render_and_click_roundtrip() {
    let mut graph = NetworkGraph::new();
    let mut storage = StorageRegistry::new();
    let recipes = build_test_recipes();
    let mut gui_mgr = GuiSessionManager::new();
    let cfg = NetworksConfig::default();
    let player: u128 = 0xAA01;

    // Backbone: Controller at (0,64,0) + Bridges along +X
    let ctrl = coord(0, 64, 0);
    graph.place_machine(NetworkMachineData::new(
        ctrl.clone(),
        "NTW_CONTROLLER",
        NodeType::Controller,
    ));
    for x in 1..=8 {
        graph.place_machine(NetworkMachineData::new(
            coord(x, 64, 0),
            "NTW_BRIDGE",
            NodeType::Bridge,
        ));
    }

    // PowerNode attached to Controller
    let mut pnode = NetworkMachineData::new(coord(0, 65, 0), "NTW_POWER_NODE_1", NodeType::PowerNode);
    pnode.power_stored = 25_000;
    pnode.power_capacity = 50_000;
    graph.place_machine(pnode);

    // 1) NetworkGrid
    let grid_coord = coord(1, 65, 0);
    let grid_machine = NetworkMachineData::new(grid_coord.clone(), "NTW_GRID", NodeType::Grid);
    graph.place_machine(grid_machine.clone());

    // 2) NetworkCraftingGrid
    let craft_grid_coord = coord(2, 65, 0);
    let craft_grid_machine =
        NetworkMachineData::new(craft_grid_coord.clone(), "NTW_CRAFTING_GRID", NodeType::Grid);
    graph.place_machine(craft_grid_machine.clone());

    // 3) QuantumStorage + StorageMonitor facing North (-Z)
    let q_mon_coord = coord(3, 64, -1);
    let mut q_mon =
        NetworkMachineData::new(q_mon_coord.clone(), "NTW_STORAGE_MONITOR", NodeType::StorageMonitor);
    q_mon.facing = Facing::North;
    graph.place_machine(q_mon);

    let quantum_coord = coord(3, 64, -2);
    let quantum_machine = NetworkMachineData::new(
        quantum_coord.clone(),
        "NTW_QUANTUM_STORAGE_1",
        NodeType::QuantumStorage,
    );
    graph.place_machine(quantum_machine.clone());
    let mut q_state = QuantumStorageState::new(4_096, true);
    q_state.deposit(
        &ItemKey::vanilla("minecraft:oak_log"),
        128,
        MatchOption::Exact,
        true,
    );
    storage.quantum_storages.insert(quantum_coord.clone(), q_state);

    // 4) NetworksDrawer + StorageMonitor facing North (-Z)
    let d_mon_coord = coord(4, 64, -1);
    let mut d_mon =
        NetworkMachineData::new(d_mon_coord.clone(), "NTW_STORAGE_MONITOR", NodeType::StorageMonitor);
    d_mon.facing = Facing::North;
    graph.place_machine(d_mon);

    let drawer_coord = coord(4, 64, -2);
    let drawer_machine = NetworkMachineData::new(
        drawer_coord.clone(),
        "NTW_EXPANSION_DRAWER",
        NodeType::NetworksDrawer,
    );
    graph.place_machine(drawer_machine.clone());
    let mut d_state = DrawerState::new(StorageUnitType::Medium);
    d_state.deposit(&ItemKey::vanilla("minecraft:diamond"), 32, MatchOption::Exact);
    d_state.deposit(&ItemKey::vanilla("minecraft:emerald"), 16, MatchOption::Exact);
    storage.drawers.insert(drawer_coord.clone(), d_state);

    // 5) CellDrive + CellState (and 7) CellBrowser)
    let cell_drive_coord = coord(5, 65, 0);
    let cell_drive_machine = NetworkMachineData::new(
        cell_drive_coord.clone(),
        "NTW_CELL_DRIVE",
        NodeType::CellDrive,
    );
    graph.place_machine(cell_drive_machine.clone());
    let mut cell = CellState::new("cell-rt-001", CellTier::T3);
    cell.deposit(&ItemKey::vanilla("minecraft:iron_ingot"), 64, MatchOption::Exact);
    storage.cells.insert("cell-rt-001".to_string(), cell);
    let mut cd_state = CellDriveState::new(Some("owner-1".to_string()));
    assert!(cd_state.insert_cell("cell-rt-001"));
    storage.cell_drives.insert(cell_drive_coord.clone(), cd_state);

    // 6) EnderDrive
    let ender_drive_coord = coord(6, 65, 0);
    let ender_drive_machine = NetworkMachineData::new(
        ender_drive_coord.clone(),
        "NTW_ENDER_DRIVE",
        NodeType::EnderDrive,
    );
    graph.place_machine(ender_drive_machine.clone());
    storage.ender_drives.insert(
        ender_drive_coord.clone(),
        EnderDriveState::new(Some("alpha".to_string()), Some("owner-1".to_string())),
    );
    storage
        .ender_channels
        .insert("alpha".to_string(), EnderChannelState::new("alpha"));

    // 8) CargoMachine (Pusher + verify other interactive cargo NodeTypes map to CargoMachine)
    let cargo_coord = coord(7, 65, 0);
    let mut cargo_machine = NetworkMachineData::new(cargo_coord.clone(), "NTW_PUSHER", NodeType::Pusher);
    cargo_machine.facing = Facing::North;
    cargo_machine.filter_mode = FilterMode::Whitelist;
    cargo_machine.match_option = MatchOption::Exact;
    cargo_machine.transport_mode = TransferDirection::Both;
    graph.place_machine(cargo_machine.clone());

    for extra_cargo_nt in [
        NodeType::Import,
        NodeType::Export,
        NodeType::Grabber,
        NodeType::SmartGrabber,
        NodeType::Purger,
        NodeType::GreedyBlock,
        NodeType::Transfer,
        NodeType::LineTransfer,
        NodeType::ChainGrabber,
        NodeType::ChainPusher,
        NodeType::Vacuum,
    ] {
        let probe = NetworkMachineData::new(coord(99, 64, 99), "NTW_CARGO", extra_cargo_nt);
        assert!(matches!(
            gui_kind_for_machine(&graph, &probe),
            Some(GuiKind::CargoMachine { .. })
        ));
    }

    // 9) BlueprintEncoder
    let encoder_coord = coord(8, 65, 0);
    let mut encoder_machine = NetworkMachineData::new(
        encoder_coord.clone(),
        "NTW_BLUEPRINT_ENCODER",
        NodeType::Encoder,
    );
    encoder_machine.template_items = vec![Some(ItemKey::vanilla("minecraft:oak_log"))];
    graph.place_machine(encoder_machine.clone());

    // 10) AutoCrafter
    let crafter_coord = coord(1, 64, 1);
    let crafter_machine = NetworkMachineData::new(
        crafter_coord.clone(),
        "NTW_AUTO_CRAFTER",
        NodeType::Crafter,
    );
    graph.place_machine(crafter_machine.clone());

    // 11) AssemblyDrive
    let assembly_coord = coord(2, 64, 1);
    let mut assembly_machine = NetworkMachineData::new(
        assembly_coord.clone(),
        "NTW_ASSEMBLY_DRIVE",
        NodeType::AssemblyDrive,
    );
    let mut asm_drive = AssemblyDriveState::new("asm-1");
    let mut card = AssemblyCardData::new("card-1", CraftLimit::StockTarget(64));
    let mut bp_inputs: [Option<ItemKey>; 9] = Default::default();
    bp_inputs[0] = Some(ItemKey::vanilla("minecraft:oak_log"));
    card.blueprints.push(CraftingBlueprint {
        blueprint_id: "bp:oak_planks".to_string(),
        craft_type: CraftType::CraftingTable,
        inputs: bp_inputs,
        output: StoredItemStack::new(ItemKey::vanilla("minecraft:oak_planks"), 4),
    });
    asm_drive.cards.push(card);
    assembly_machine.extra = serde_json::json!({ "assembly_drive": asm_drive });
    graph.place_machine(assembly_machine.clone());

    // 12) FlowViewer
    let flow_coord = coord(3, 64, 1);
    let flow_machine = NetworkMachineData::new(
        flow_coord.clone(),
        "NTW_FLOW_VIEWER",
        NodeType::FlowViewer,
    );
    graph.place_machine(flow_machine.clone());
    graph
        .flow_tracker
        .record_in(&ctrl, ItemKey::vanilla("minecraft:oak_log"), 128, 1_000);

    // 13) ExpansionGuide (fallback for Controller / Bridge)
    let ctrl_machine = graph.get_machine(&ctrl).unwrap().clone();

    // Workbenches must return None (handled by workbench_gui)
    for wb in [
        NodeType::ExpansionWorkbench,
        NodeType::QuantumWorkbench,
        NodeType::StorageUnitUpgradeTable,
    ] {
        let m = NetworkMachineData::new(coord(50, 64, 50), "NTW_WORKBENCH", wb);
        assert!(gui_kind_for_machine(&graph, &m).is_none());
    }

    // Discover topology so controller_for_node works for every machine
    assert!(graph.get_or_discover_root(&ctrl).is_some());

    // --- GUI 1: NetworkGrid render + withdraw + deposit ---
    let grid_kind = gui_kind_for_machine(&graph, &grid_machine).expect("Grid GUI");
    assert!(matches!(grid_kind, GuiKind::NetworkGrid { .. }));
    gui_mgr.open_session(player, grid_kind.clone());
    let grid_view = render_gui_kind(&grid_kind, &mut graph, &storage, &recipes, &cfg, false, true);
    assert_vanilla_chest_view(&grid_view, "NetworkGrid");
    gui_mgr.set_rendered_view(player, grid_view.clone());

    let item_slot = find_slot_by_tag(&grid_view, |t| matches!(t, SlotTag::GridItem { .. }));
    let withdraw_act = gui_mgr.handle_click(player, item_slot, ClickType::Left, true);
    assert!(matches!(withdraw_act, GuiAction::WithdrawItem { amount: 1, .. }));
    let withdraw_fx = apply_gui_action(
        player,
        withdraw_act,
        &mut graph,
        &mut storage,
        &recipes,
        &mut gui_mgr,
        true,
    );
    assert_eq!(withdraw_fx.give_items.len(), 1);
    assert_eq!(withdraw_fx.give_items[0].1, 1);

    let deposit_slot = find_slot_by_tag(&grid_view, |t| matches!(t, SlotTag::DepositAll));
    let deposit_act = gui_mgr.handle_click(player, deposit_slot, ClickType::Left, true);
    let deposit_fx = apply_gui_action(
        player,
        deposit_act,
        &mut graph,
        &mut storage,
        &recipes,
        &mut gui_mgr,
        true,
    );
    assert_eq!(deposit_fx.deposit_all_to_controller, Some(ctrl.clone()));

    // --- GUI 2: NetworkCraftingGrid render + craft ---
    let mut craft_kind = gui_kind_for_machine(&graph, &craft_grid_machine).expect("CraftingGrid");
    if let GuiKind::NetworkCraftingGrid { grid_slots, .. } = &mut craft_kind {
        grid_slots[0] = Some(ItemKey::vanilla("minecraft:oak_log"));
    } else {
        panic!("expected NetworkCraftingGrid");
    }
    gui_mgr.open_session(player, craft_kind.clone());
    let craft_view = render_gui_kind(&craft_kind, &mut graph, &storage, &recipes, &cfg, false, true);
    assert_vanilla_chest_view(&craft_view, "NetworkCraftingGrid");
    gui_mgr.set_rendered_view(player, craft_view.clone());

    let craft_slot = find_slot_by_tag(&craft_view, |t| matches!(t, SlotTag::CraftOutput | SlotTag::CraftX1));
    let craft_act = gui_mgr.handle_click(player, craft_slot, ClickType::Left, true);
    assert!(matches!(craft_act, GuiAction::CraftItem { .. }));
    let logs_before = storage.quantum_storages[&quantum_coord].amount;
    let craft_fx = apply_gui_action(
        player,
        craft_act,
        &mut graph,
        &mut storage,
        &recipes,
        &mut gui_mgr,
        true,
    );
    assert_eq!(
        craft_fx.give_items,
        vec![(ItemKey::vanilla("minecraft:oak_planks"), 4)]
    );
    assert_eq!(storage.quantum_storages[&quantum_coord].amount, logs_before - 1);

    // --- GUI 3: QuantumStorage render + lock / void / deposit / withdraw ---
    let q_kind = gui_kind_for_machine(&graph, &quantum_machine).expect("QuantumStorage GUI");
    assert!(matches!(q_kind, GuiKind::QuantumStorage { .. }));
    gui_mgr.open_session(player, q_kind.clone());
    let q_view = render_gui_kind(&q_kind, &mut graph, &storage, &recipes, &cfg, false, true);
    assert_vanilla_chest_view(&q_view, "QuantumStorage");
    gui_mgr.set_rendered_view(player, q_view.clone());

    let q_lock_slot = find_slot_by_tag(&q_view, |t| matches!(t, SlotTag::QuantumLock));
    let q_lock_act = gui_mgr.handle_click(player, q_lock_slot, ClickType::Left, true);
    let q_lock_fx = apply_gui_action(player, q_lock_act, &mut graph, &mut storage, &recipes, &mut gui_mgr, true);
    assert!(storage.quantum_storages[&quantum_coord].locked);
    assert!(q_lock_fx.dirty_quantums.contains(&quantum_coord));

    let q_void_slot = find_slot_by_tag(&q_view, |t| matches!(t, SlotTag::QuantumVoid));
    let q_void_act = gui_mgr.handle_click(player, q_void_slot, ClickType::Left, true);
    let _ = apply_gui_action(player, q_void_act, &mut graph, &mut storage, &recipes, &mut gui_mgr, true);
    assert!(storage.quantum_storages[&quantum_coord].void_excess);

    let q_dep_slot = find_slot_by_tag(&q_view, |t| matches!(t, SlotTag::QuantumDeposit));
    let q_dep_act = gui_mgr.handle_click(player, q_dep_slot, ClickType::Left, true);
    let q_dep_fx = apply_gui_action(player, q_dep_act, &mut graph, &mut storage, &recipes, &mut gui_mgr, true);
    assert_eq!(
        q_dep_fx.consume_items,
        vec![(ItemKey::vanilla("minecraft:oak_log"), 64)]
    );

    let q_wd_slot = find_slot_by_tag(&q_view, |t| matches!(t, SlotTag::QuantumWithdraw));
    let q_before = storage.quantum_storages[&quantum_coord].amount;
    let q_wd_act = gui_mgr.handle_click(player, q_wd_slot, ClickType::ShiftLeft, true);
    let q_wd_fx = apply_gui_action(player, q_wd_act, &mut graph, &mut storage, &recipes, &mut gui_mgr, true);
    assert_eq!(
        q_wd_fx.give_items,
        vec![(ItemKey::vanilla("minecraft:oak_log"), 64)]
    );
    assert_eq!(storage.quantum_storages[&quantum_coord].amount, q_before - 64);

    // --- GUI 4: NetworksDrawer render + lock / void / withdraw ---
    let d_kind = gui_kind_for_machine(&graph, &drawer_machine).expect("Drawer GUI");
    assert!(matches!(d_kind, GuiKind::NetworksDrawer { .. }));
    gui_mgr.open_session(player, d_kind.clone());
    let d_view = render_gui_kind(&d_kind, &mut graph, &storage, &recipes, &cfg, false, true);
    assert_vanilla_chest_view(&d_view, "NetworksDrawer");
    gui_mgr.set_rendered_view(player, d_view.clone());

    let d_lock_slot = find_slot_by_tag(&d_view, |t| matches!(t, SlotTag::DrawerLock));
    let d_lock_act = gui_mgr.handle_click(player, d_lock_slot, ClickType::Left, true);
    let _ = apply_gui_action(player, d_lock_act, &mut graph, &mut storage, &recipes, &mut gui_mgr, true);
    assert!(storage.drawers[&drawer_coord].locked);

    let d_void_slot = find_slot_by_tag(&d_view, |t| matches!(t, SlotTag::DrawerVoid));
    let d_void_act = gui_mgr.handle_click(player, d_void_slot, ClickType::Left, true);
    let _ = apply_gui_action(player, d_void_act, &mut graph, &mut storage, &recipes, &mut gui_mgr, true);
    assert!(storage.drawers[&drawer_coord].void_excess);

    let d_item_slot = find_slot_by_tag(&d_view, |t| matches!(t, SlotTag::DrawerSlot { slot_index: 0 }));
    let d_wd_act = gui_mgr.handle_click(player, d_item_slot, ClickType::Left, true);
    let d_wd_fx = apply_gui_action(player, d_wd_act, &mut graph, &mut storage, &recipes, &mut gui_mgr, true);
    assert_eq!(d_wd_fx.give_items.len(), 1);
    assert_eq!(d_wd_fx.give_items[0].1, 1);
    assert!(d_wd_fx.dirty_drawers.contains(&drawer_coord));

    // --- GUI 5 & 7: CellDrive -> click CellSlot -> OpenCellBrowser -> CellBrowser ---
    let cd_kind = gui_kind_for_machine(&graph, &cell_drive_machine).expect("CellDrive GUI");
    assert!(matches!(cd_kind, GuiKind::CellDrive { .. }));
    gui_mgr.open_session(player, cd_kind.clone());
    let cd_view = render_gui_kind(&cd_kind, &mut graph, &storage, &recipes, &cfg, false, true);
    assert_vanilla_chest_view(&cd_view, "CellDrive");
    gui_mgr.set_rendered_view(player, cd_view.clone());

    let cell_slot = find_slot_by_tag(&cd_view, |t| {
        matches!(t, SlotTag::CellSlot { cell_uuid: Some(u), .. } if u == "cell-rt-001")
    });
    let open_browser_act = gui_mgr.handle_click(player, cell_slot, ClickType::Left, true);
    assert!(matches!(
        open_browser_act,
        GuiAction::OpenCellBrowser { ref cell_uuid } if cell_uuid == "cell-rt-001"
    ));
    let browser_fx = apply_gui_action(
        player,
        open_browser_act,
        &mut graph,
        &mut storage,
        &recipes,
        &mut gui_mgr,
        true,
    );
    let browser_kind = browser_fx
        .reopen_kind
        .expect("OpenCellBrowser must reopen CellBrowser");
    assert!(matches!(browser_kind, GuiKind::CellBrowser { .. }));
    let browser_view =
        render_gui_kind(&browser_kind, &mut graph, &storage, &recipes, &cfg, false, true);
    assert_vanilla_chest_view(&browser_view, "CellBrowser");

    // --- GUI 6: EnderDrive ---
    let ed_kind = gui_kind_for_machine(&graph, &ender_drive_machine).expect("EnderDrive GUI");
    assert!(matches!(ed_kind, GuiKind::EnderDrive { .. }));
    gui_mgr.open_session(player, ed_kind.clone());
    let ed_view = render_gui_kind(&ed_kind, &mut graph, &storage, &recipes, &cfg, false, true);
    assert_vanilla_chest_view(&ed_view, "EnderDrive");
    let _ = find_slot_by_tag(&ed_view, |t| matches!(t, SlotTag::EnderChannel));

    // --- GUI 8: CargoMachine render + facing / filter / match / direction ---
    let cargo_kind = gui_kind_for_machine(&graph, &cargo_machine).expect("CargoMachine GUI");
    assert!(matches!(cargo_kind, GuiKind::CargoMachine { .. }));
    gui_mgr.open_session(player, cargo_kind.clone());
    let cargo_view = render_gui_kind(&cargo_kind, &mut graph, &storage, &recipes, &cfg, false, true);
    assert_vanilla_chest_view(&cargo_view, "CargoMachine");
    gui_mgr.set_rendered_view(player, cargo_view.clone());

    let old_facing = graph.get_machine(&cargo_coord).unwrap().facing;
    let facing_slot = find_slot_by_tag(&cargo_view, |t| matches!(t, SlotTag::CargoFacing));
    let act = gui_mgr.handle_click(player, facing_slot, ClickType::Left, true);
    let fx = apply_gui_action(player, act, &mut graph, &mut storage, &recipes, &mut gui_mgr, true);
    assert_ne!(graph.get_machine(&cargo_coord).unwrap().facing, old_facing);
    assert!(fx.dirty_blocks.contains(&cargo_coord));

    let old_filter = graph.get_machine(&cargo_coord).unwrap().filter_mode;
    let filter_slot = find_slot_by_tag(&cargo_view, |t| matches!(t, SlotTag::CargoFilterMode));
    let act = gui_mgr.handle_click(player, filter_slot, ClickType::Left, true);
    let _ = apply_gui_action(player, act, &mut graph, &mut storage, &recipes, &mut gui_mgr, true);
    assert_ne!(graph.get_machine(&cargo_coord).unwrap().filter_mode, old_filter);

    let old_match = graph.get_machine(&cargo_coord).unwrap().match_option;
    let match_slot = find_slot_by_tag(&cargo_view, |t| matches!(t, SlotTag::CargoMatchOption));
    let act = gui_mgr.handle_click(player, match_slot, ClickType::Left, true);
    let _ = apply_gui_action(player, act, &mut graph, &mut storage, &recipes, &mut gui_mgr, true);
    assert_ne!(graph.get_machine(&cargo_coord).unwrap().match_option, old_match);

    let old_dir = graph.get_machine(&cargo_coord).unwrap().transport_mode;
    let dir_slot = find_slot_by_tag(&cargo_view, |t| matches!(t, SlotTag::CargoDirection));
    let act = gui_mgr.handle_click(player, dir_slot, ClickType::Left, true);
    let _ = apply_gui_action(player, act, &mut graph, &mut storage, &recipes, &mut gui_mgr, true);
    assert_ne!(graph.get_machine(&cargo_coord).unwrap().transport_mode, old_dir);

    // --- GUI 9: BlueprintEncoder render + encode ---
    let enc_kind = gui_kind_for_machine(&graph, &encoder_machine).expect("BlueprintEncoder GUI");
    assert!(matches!(enc_kind, GuiKind::BlueprintEncoder { .. }));
    gui_mgr.open_session(player, enc_kind.clone());
    let enc_view = render_gui_kind(&enc_kind, &mut graph, &storage, &recipes, &cfg, false, true);
    assert_vanilla_chest_view(&enc_view, "BlueprintEncoder");
    gui_mgr.set_rendered_view(player, enc_view.clone());

    let enc_slot = find_slot_by_tag(&enc_view, |t| matches!(t, SlotTag::EncodeBlueprint));
    let enc_act = gui_mgr.handle_click(player, enc_slot, ClickType::Left, true);
    let enc_fx = apply_gui_action(player, enc_act, &mut graph, &mut storage, &recipes, &mut gui_mgr, true);
    assert_eq!(enc_fx.give_items.len(), 1);
    assert_eq!(
        enc_fx.give_items[0].0.custom_item_id.as_deref(),
        Some("NTW_CRAFTING_BLUEPRINT")
    );
    assert!(
        graph
            .get_machine(&encoder_coord)
            .unwrap()
            .extra
            .get("encoded_blueprint")
            .is_some()
    );

    // --- GUI 10: AutoCrafter ---
    let ac_kind = gui_kind_for_machine(&graph, &crafter_machine).expect("AutoCrafter GUI");
    assert!(matches!(ac_kind, GuiKind::AutoCrafter { .. }));
    gui_mgr.open_session(player, ac_kind.clone());
    let ac_view = render_gui_kind(&ac_kind, &mut graph, &storage, &recipes, &cfg, false, true);
    assert_vanilla_chest_view(&ac_view, "AutoCrafter");
    gui_mgr.set_rendered_view(player, ac_view.clone());
    let ac_fx = apply_gui_action(
        player,
        GuiAction::RefreshView,
        &mut graph,
        &mut storage,
        &recipes,
        &mut gui_mgr,
        true,
    );
    assert_eq!(ac_fx.reopen_kind, Some(ac_kind));

    // --- GUI 11: AssemblyDrive ---
    let asm_kind = gui_kind_for_machine(&graph, &assembly_machine).expect("AssemblyDrive GUI");
    assert!(matches!(asm_kind, GuiKind::AssemblyDrive { .. }));
    gui_mgr.open_session(player, asm_kind.clone());
    let asm_view = render_gui_kind(&asm_kind, &mut graph, &storage, &recipes, &cfg, false, true);
    assert_vanilla_chest_view(&asm_view, "AssemblyDrive");
    let asm_fx = apply_gui_action(
        player,
        GuiAction::RefreshView,
        &mut graph,
        &mut storage,
        &recipes,
        &mut gui_mgr,
        true,
    );
    assert_eq!(asm_fx.reopen_kind, Some(asm_kind));

    // --- GUI 12: ItemFlowViewer ---
    let flow_kind = gui_kind_for_machine(&graph, &flow_machine).expect("ItemFlowViewer GUI");
    assert!(matches!(flow_kind, GuiKind::ItemFlowViewer { .. }));
    gui_mgr.open_session(player, flow_kind.clone());
    let flow_view = render_gui_kind(&flow_kind, &mut graph, &storage, &recipes, &cfg, false, true);
    assert_vanilla_chest_view(&flow_view, "ItemFlowViewer");
    let flow_fx = apply_gui_action(
        player,
        GuiAction::RefreshView,
        &mut graph,
        &mut storage,
        &recipes,
        &mut gui_mgr,
        true,
    );
    assert_eq!(flow_fx.reopen_kind, Some(flow_kind));

    // --- GUI 13: ExpansionGuide ---
    let guide_kind = gui_kind_for_machine(&graph, &ctrl_machine).expect("ExpansionGuide GUI");
    assert!(matches!(guide_kind, GuiKind::ExpansionGuide { .. }));
    gui_mgr.open_session(player, guide_kind.clone());
    let guide_view = render_gui_kind(&guide_kind, &mut graph, &storage, &recipes, &cfg, true, true);
    assert_vanilla_chest_view(&guide_view, "ExpansionGuide");

    // OP GiveGuideItem grants the item; non-OP gets nothing
    let op_give = apply_gui_action(
        player,
        GuiAction::GiveGuideItem {
            item_id: "NTW_CONTROLLER".to_string(),
            amount: 2,
        },
        &mut graph,
        &mut storage,
        &recipes,
        &mut gui_mgr,
        true,
    );
    assert_eq!(op_give.give_items.len(), 1);
    assert_eq!(op_give.give_items[0].1, 2);

    let non_op_give = apply_gui_action(
        player,
        GuiAction::GiveGuideItem {
            item_id: "NTW_CONTROLLER".to_string(),
            amount: 2,
        },
        &mut graph,
        &mut storage,
        &recipes,
        &mut gui_mgr,
        false,
    );
    assert!(non_op_give.give_items.is_empty());

    let close_fx = apply_gui_action(
        player,
        GuiAction::CloseMenu,
        &mut graph,
        &mut storage,
        &recipes,
        &mut gui_mgr,
        true,
    );
    assert!(close_fx.close_menu);
    assert!(gui_mgr.get_session(player).is_none());
}

// ============================================================================
// 2. Chat Input Interception: English & Pinyin Search, Custom Amount, Quantum Limit, Ender Channel
// ============================================================================

#[test]
fn test_chat_input_interception_search_pinyin_amount_limit_channel() {
    let mut graph = NetworkGraph::new();
    let mut storage = StorageRegistry::new();
    let recipes = build_test_recipes();
    let mut gui_mgr = GuiSessionManager::new();
    let mut cfg = NetworksConfig::default();
    cfg.enable_pinyin_search = true;
    let player: u128 = 0xBB02;

    let ctrl = coord(0, 64, 0);
    graph.place_machine(NetworkMachineData::new(
        ctrl.clone(),
        "NTW_CONTROLLER",
        NodeType::Controller,
    ));

    // Monitor + Drawer with Chinese-named Diamond ("钻石") and Iron Ingot ("铁锭")
    let mon_coord = coord(1, 64, 0);
    let mut mon = NetworkMachineData::new(
        mon_coord.clone(),
        "NTW_STORAGE_MONITOR",
        NodeType::StorageMonitor,
    );
    mon.facing = Facing::East;
    graph.place_machine(mon);

    let drawer_coord = coord(2, 64, 0);
    graph.place_machine(NetworkMachineData::new(
        drawer_coord.clone(),
        "NTW_EXPANSION_DRAWER",
        NodeType::NetworksDrawer,
    ));
    let mut drawer = DrawerState::new(StorageUnitType::Medium);
    let diamond_zh = ItemKey::custom("minecraft:diamond", "CUSTOM_DIAMOND", Some("钻石".to_string()));
    let iron_en = ItemKey::custom("minecraft:iron_ingot", "CUSTOM_IRON", Some("Iron Ingot".to_string()));
    drawer.deposit(&diamond_zh, 64, MatchOption::Exact);
    drawer.deposit(&iron_en, 48, MatchOption::Exact);
    storage.drawers.insert(drawer_coord, drawer);

    // Advanced QuantumStorage with custom max limit support
    let quantum_coord = coord(0, 64, 2);
    graph.place_machine(NetworkMachineData::new(
        quantum_coord.clone(),
        "NTW_QUANTUM_STORAGE_ADVANCED",
        NodeType::QuantumStorage,
    ));
    let mut q_state = QuantumStorageState::new(64_000, true);
    q_state.deposit(&ItemKey::vanilla("minecraft:stone"), 100, MatchOption::Exact, true);
    storage.quantum_storages.insert(quantum_coord.clone(), q_state);

    // EnderDrive
    let ender_coord = coord(0, 65, 0);
    graph.place_machine(NetworkMachineData::new(
        ender_coord.clone(),
        "NTW_ENDER_DRIVE",
        NodeType::EnderDrive,
    ));
    storage.ender_drives.insert(
        ender_coord.clone(),
        EnderDriveState::new(Some("default".to_string()), Some("owner-2".to_string())),
    );

    assert!(graph.get_or_discover_root(&ctrl).is_some());

    // Without pending input, chat is NOT intercepted
    assert!(handle_player_chat_input(player, "hello", &mut graph, &mut storage, &mut gui_mgr).is_none());

    // (A) English search filter in NetworkGrid
    let grid_kind = GuiKind::NetworkGrid {
        controller: ctrl.clone(),
        page: 0,
        sort: SortOrder::AmountDesc,
        filter: None,
        custom_amount: 64,
        is_new_style: true,
    };
    gui_mgr.open_session(player, grid_kind.clone());
    let view = render_gui_kind(&grid_kind, &mut graph, &storage, &recipes, &cfg, true, false);
    gui_mgr.set_rendered_view(player, view.clone());

    let search_slot = find_slot_by_tag(&view, |t| matches!(t, SlotTag::SearchFilter));
    let prompt_act = gui_mgr.handle_click(player, search_slot, ClickType::Left, false);
    assert!(matches!(
        prompt_act,
        GuiAction::PromptChatInput {
            input: PendingChatInput::GridSearch { .. },
            ..
        }
    ));
    let prompt_fx = apply_gui_action(player, prompt_act, &mut graph, &mut storage, &recipes, &mut gui_mgr, false);
    assert!(prompt_fx.close_menu);
    assert!(prompt_fx.chat_prompt_key.is_some());
    assert!(gui_mgr.has_pending_input(player));

    let (reopened_en, _, _) =
        handle_player_chat_input(player, "iron", &mut graph, &mut storage, &mut gui_mgr)
            .expect("English search must be intercepted");
    assert!(matches!(
        &reopened_en,
        GuiKind::NetworkGrid { filter: Some(f), .. } if f == "iron"
    ));
    let en_view = render_gui_kind(&reopened_en, &mut graph, &storage, &recipes, &cfg, true, false);
    let en_items: Vec<&ItemKey> = en_view
        .slots
        .iter()
        .filter_map(|s| s.as_ref())
        .filter(|i| matches!(i.tag, Some(SlotTag::GridItem { .. })))
        .filter_map(|i| i.item_key.as_ref())
        .collect();
    assert_eq!(en_items.len(), 1);
    assert_eq!(en_items[0].item_id.as_ref(), "minecraft:iron_ingot");

    // (B) Pinyin initials search filter ("zs" -> "钻石")
    gui_mgr.open_session(player, reopened_en.clone());
    gui_mgr.set_rendered_view(player, en_view.clone());
    let search_slot2 = find_slot_by_tag(&en_view, |t| matches!(t, SlotTag::SearchFilter));
    let _ = gui_mgr.handle_click(player, search_slot2, ClickType::Left, false);

    let (reopened_py, _, _) =
        handle_player_chat_input(player, "zs", &mut graph, &mut storage, &mut gui_mgr)
            .expect("Pinyin search must be intercepted");
    let py_view = render_gui_kind(&reopened_py, &mut graph, &storage, &recipes, &cfg, true, false);
    let py_items: Vec<&ItemKey> = py_view
        .slots
        .iter()
        .filter_map(|s| s.as_ref())
        .filter(|i| matches!(i.tag, Some(SlotTag::GridItem { .. })))
        .filter_map(|i| i.item_key.as_ref())
        .collect();
    assert_eq!(py_items.len(), 1);
    assert_eq!(py_items[0].item_id.as_ref(), "minecraft:diamond");

    // (C) Custom withdraw amount in NetworkGrid
    gui_mgr.open_session(player, reopened_py.clone());
    gui_mgr.set_rendered_view(player, py_view.clone());
    let amt_slot = find_slot_by_tag(&py_view, |t| matches!(t, SlotTag::CustomAmount));
    let amt_act = gui_mgr.handle_click(player, amt_slot, ClickType::Left, false);
    assert!(matches!(
        amt_act,
        GuiAction::PromptChatInput {
            input: PendingChatInput::CustomAmount { .. },
            ..
        }
    ));
    let (reopened_amt, _, _) =
        handle_player_chat_input(player, "32", &mut graph, &mut storage, &mut gui_mgr)
            .expect("Custom amount must be intercepted");
    assert!(matches!(
        reopened_amt,
        GuiKind::NetworkGrid { custom_amount: 32, .. }
    ));

    // (D) Quantum Storage custom limit via chat
    let q_kind = GuiKind::QuantumStorage {
        coord: quantum_coord.clone(),
    };
    gui_mgr.open_session(player, q_kind.clone());
    let q_view = render_gui_kind(&q_kind, &mut graph, &storage, &recipes, &cfg, false, false);
    gui_mgr.set_rendered_view(player, q_view.clone());
    let q_lim_slot = find_slot_by_tag(&q_view, |t| matches!(t, SlotTag::QuantumCustomLimit));
    let q_lim_act = gui_mgr.handle_click(player, q_lim_slot, ClickType::Left, false);
    assert!(matches!(
        q_lim_act,
        GuiAction::PromptChatInput {
            input: PendingChatInput::CustomAmount { .. },
            ..
        }
    ));
    let (reopened_q, _, dirty_q) =
        handle_player_chat_input(player, "5000", &mut graph, &mut storage, &mut gui_mgr)
            .expect("Quantum custom limit must be intercepted");
    assert!(matches!(reopened_q, GuiKind::QuantumStorage { .. }));
    assert_eq!(storage.quantum_storages[&quantum_coord].limit, 5000);
    assert!(dirty_q.contains(&quantum_coord));

    // (E) EnderDrive channel rename via chat
    let ed_kind = GuiKind::EnderDrive {
        coord: ender_coord.clone(),
    };
    gui_mgr.open_session(player, ed_kind.clone());
    let ed_view = render_gui_kind(&ed_kind, &mut graph, &storage, &recipes, &cfg, false, false);
    gui_mgr.set_rendered_view(player, ed_view.clone());
    let ch_slot = find_slot_by_tag(&ed_view, |t| matches!(t, SlotTag::EnderChannel));
    let ch_act = gui_mgr.handle_click(player, ch_slot, ClickType::Left, false);
    assert!(matches!(
        ch_act,
        GuiAction::PromptChatInput {
            input: PendingChatInput::ChannelName { .. },
            ..
        }
    ));
    let (reopened_ed, _, dirty_ed) =
        handle_player_chat_input(player, "vault-7", &mut graph, &mut storage, &mut gui_mgr)
            .expect("EnderDrive channel rename must be intercepted");
    assert!(matches!(reopened_ed, GuiKind::EnderDrive { .. }));
    assert!(dirty_ed.contains(&ender_coord));
    assert_eq!(
        storage.ender_drives[&ender_coord].channel_id.as_deref(),
        Some("vault-7")
    );
    assert!(storage.ender_channels.contains_key("vault-7"));
    assert_eq!(
        graph
            .get_machine(&ender_coord)
            .unwrap()
            .extra
            .get("channel_id")
            .and_then(|v| v.as_str()),
        Some("vault-7")
    );
}

// ============================================================================
// 3. Live Tick Engine: Cargo, Chain, AutoCrafter, Power, and Flow + GC
// ============================================================================

#[test]
fn test_live_tick_engine_cargo_chain_autocraft_power_and_flow() {
    let mut graph = NetworkGraph::new();
    let mut storage = StorageRegistry::new();
    let mut world_invs = VirtualWorldInventories::new();
    let recipes = build_test_recipes();
    let mut cfg = NetworksConfig::default();
    cfg.record_gc_deadline_ms = 5_000;
    cfg.record_gc_threshold = 1_000;

    // Backbone: Controller at (0,64,0) + Bridges at (1..=6, 64, 0)
    let ctrl = coord(0, 64, 0);
    graph.place_machine(NetworkMachineData::new(
        ctrl.clone(),
        "NTW_CONTROLLER",
        NodeType::Controller,
    ));
    for x in 1..=6 {
        graph.place_machine(NetworkMachineData::new(
            coord(x, 64, 0),
            "NTW_BRIDGE",
            NodeType::Bridge,
        ));
    }

    // PowerNode (50_000 / 100_000) + PowerOutlet facing Up into a non-network machine buffer
    let mut pnode = NetworkMachineData::new(coord(0, 65, 0), "NTW_POWER_NODE_1", NodeType::PowerNode);
    pnode.power_stored = 50_000;
    pnode.power_capacity = 100_000;
    graph.place_machine(pnode);

    let mut outlet = NetworkMachineData::new(coord(1, 65, 0), "NTW_POWER_OUTLET_1", NodeType::PowerOutlet);
    outlet.facing = Facing::Up;
    outlet.power_rate = 500;
    graph.place_machine(outlet);

    let mut power_sink = NetworkMachineData::new(
        coord(1, 66, 0),
        "NTW_EXPANSION_WORKBENCH",
        NodeType::ExpansionWorkbench,
    );
    power_sink.power_stored = 0;
    power_sink.power_capacity = 10_000;
    graph.place_machine(power_sink);

    // Storage 1: QuantumStorage holding oak_log x 64 (for AutoCrafter)
    let mut mon1 = NetworkMachineData::new(coord(2, 64, -1), "NTW_STORAGE_MONITOR", NodeType::StorageMonitor);
    mon1.facing = Facing::North;
    graph.place_machine(mon1);
    let q_logs = coord(2, 64, -2);
    graph.place_machine(NetworkMachineData::new(
        q_logs.clone(),
        "NTW_QUANTUM_STORAGE_1",
        NodeType::QuantumStorage,
    ));
    let mut qs_logs = QuantumStorageState::new(4_096, false);
    qs_logs.deposit(&ItemKey::vanilla("minecraft:oak_log"), 64, MatchOption::Exact, true);
    storage.quantum_storages.insert(q_logs.clone(), qs_logs);

    // Storage 2: Drawer (multi-item ReadWrite storage for planks, iron, gold, cobble)
    let mut mon2 = NetworkMachineData::new(coord(3, 64, -1), "NTW_STORAGE_MONITOR", NodeType::StorageMonitor);
    mon2.facing = Facing::North;
    graph.place_machine(mon2);
    let drawer_coord = coord(3, 64, -2);
    graph.place_machine(NetworkMachineData::new(
        drawer_coord.clone(),
        "NTW_EXPANSION_DRAWER",
        NodeType::NetworksDrawer,
    ));
    let mut drawer = DrawerState::new(StorageUnitType::Large);
    drawer.deposit(&ItemKey::vanilla("minecraft:cobblestone"), 1024, MatchOption::Exact);
    storage.drawers.insert(drawer_coord.clone(), drawer);

    // Import machine at (2, 65, 0) with iron_ingot x 16 in its internal buffer
    let import_coord = coord(2, 65, 0);
    graph.place_machine(NetworkMachineData::new(
        import_coord.clone(),
        "NTW_IMPORT",
        NodeType::Import,
    ));
    world_invs.machine_buffers.insert(
        import_coord.clone(),
        vec![Some(StoredItemStack::new(
            ItemKey::vanilla("minecraft:iron_ingot"),
            16,
        ))],
    );

    // Export machine at (3, 65, 0) exporting cobblestone into its internal output buffer
    let export_coord = coord(3, 65, 0);
    let mut export_m = NetworkMachineData::new(export_coord.clone(), "NTW_EXPORT", NodeType::Export);
    export_m.template_items = vec![Some(ItemKey::vanilla("minecraft:cobblestone"))];
    graph.place_machine(export_m);
    world_invs.machine_buffers.insert(export_coord.clone(), vec![None]);

    // LineTransfer at (6, 65, 0) facing East (+X) pushing cobblestone to container at (8, 65, 0)
    let line_coord = coord(6, 65, 0);
    let mut line_m =
        NetworkMachineData::new(line_coord.clone(), "NTW_LINE_TRANSFER", NodeType::LineTransfer);
    line_m.facing = Facing::East;
    line_m.max_distance = 4;
    line_m.transport_mode = TransferDirection::Push;
    line_m.template_items = vec![Some(ItemKey::vanilla("minecraft:cobblestone"))];
    graph.place_machine(line_m);
    world_invs.insert_container(coord(7, 65, 0), Vec::new());
    let line_chest = coord(8, 65, 0);
    world_invs.insert_container(line_chest.clone(), Vec::new());

    // ChainGrabber at (4, 65, 0) bound to container at (4, 65, 3) holding gold_ingot x 32
    let chain_src = coord(4, 65, 3);
    world_invs.insert_container(
        chain_src.clone(),
        vec![StoredItemStack::new(
            ItemKey::vanilla("minecraft:gold_ingot"),
            32,
        )],
    );
    let mut cg =
        NetworkMachineData::new(coord(4, 65, 0), "NTW_CHAIN_GRABBER", NodeType::ChainGrabber);
    cg.facing = Facing::South;
    cg.extra = serde_json::json!({ "bound_targets": [chain_src] });
    graph.place_machine(cg);

    // ChainPusher at (5, 65, 0) bound to empty container at (5, 65, 3) pushing cobblestone
    let chain_dst = coord(5, 65, 3);
    world_invs.insert_container(chain_dst.clone(), Vec::new());
    let mut cp =
        NetworkMachineData::new(coord(5, 65, 0), "NTW_CHAIN_PUSHER", NodeType::ChainPusher);
    cp.facing = Facing::South;
    cp.template_items = vec![Some(ItemKey::vanilla("minecraft:cobblestone"))];
    cp.extra = serde_json::json!({ "bound_targets": [chain_dst] });
    graph.place_machine(cp);

    // AutoCrafter at (4, 64, 1) crafting test:oak_planks
    let mut crafter =
        NetworkMachineData::new(coord(4, 64, 1), "NTW_AUTO_CRAFTER", NodeType::Crafter);
    crafter.power_rate = 100;
    crafter.extra = serde_json::json!({ "recipe_id": "test:oak_planks" });
    graph.place_machine(crafter);

    // Run 4 live ticks
    let mut total_cargo = 0usize;
    let mut total_chain = 0usize;
    let mut total_crafts = 0usize;
    let mut total_power = 0i64;

    for tick_idx in 1..=4 {
        let report = tick_all_networks(
            &mut graph,
            &mut storage,
            &mut world_invs,
            &recipes,
            &cfg,
            tick_idx * 1_000,
        );
        assert_eq!(report.controllers_ticked, 1);
        total_cargo += report.cargo_moves;
        total_chain += report.chain_moves;
        total_crafts += report.crafts_completed;
        total_power += report.power_transferred;
    }

    assert!(total_power > 0, "expected PowerOutlet to distribute power");
    assert!(
        graph.get_machine(&coord(1, 66, 0)).unwrap().power_stored > 0,
        "expected power sink to receive power"
    );
    assert!(total_cargo > 0, "expected Import/Export/LineTransfer cargo moves");
    assert!(total_chain > 0, "expected ChainGrabber/ChainPusher moves");
    assert!(total_crafts > 0, "expected AutoCrafter to complete crafts");

    // Verify concrete item results
    let drawer_after = &storage.drawers[&drawer_coord];
    assert!(
        drawer_after.count_of(&ItemKey::vanilla("minecraft:iron_ingot"), MatchOption::Exact) > 0,
        "Import should have deposited iron_ingot into drawer"
    );
    assert!(
        drawer_after.count_of(&ItemKey::vanilla("minecraft:gold_ingot"), MatchOption::Exact) > 0,
        "ChainGrabber should have grabbed gold_ingot into drawer"
    );
    assert!(
        drawer_after.count_of(&ItemKey::vanilla("minecraft:oak_planks"), MatchOption::Exact) > 0,
        "AutoCrafter should have produced oak_planks into drawer"
    );
    assert!(
        storage.quantum_storages[&q_logs].amount < 64,
        "AutoCrafter should have consumed oak_log from QuantumStorage"
    );
    assert!(
        world_invs.container_count(&chain_dst, &ItemKey::vanilla("minecraft:cobblestone"), MatchOption::Exact) > 0,
        "ChainPusher should have pushed cobblestone into chain_dst"
    );
    assert!(
        world_invs.container_count(&line_chest, &ItemKey::vanilla("minecraft:cobblestone"), MatchOption::Exact) > 0,
        "LineTransfer should have pushed cobblestone into line_chest"
    );

    // Verify ItemFlowTracker recorded live traffic
    let flows = graph.flow_tracker.get_flows(&ctrl);
    assert!(!flows.is_empty(), "ItemFlowTracker must record network flows");

    // Advance time well past deadline (and remove machines so no fresh flow is written during GC tick)
    let mut gc_graph = NetworkGraph::new();
    gc_graph.flow_tracker = graph.flow_tracker.clone();
    let gc_report = tick_all_networks(
        &mut gc_graph,
        &mut storage,
        &mut world_invs,
        &recipes,
        &cfg,
        100_000,
    );
    assert!(
        gc_report.flow_records_pruned > 0,
        "ItemFlowTracker GC should prune expired flow records"
    );
    assert!(gc_graph.flow_tracker.get_flows(&ctrl).is_empty());
}

// ============================================================================
// 4. Full SQLite Flush & Hydrate Across Restart (100% Lossless Recovery)
// ============================================================================

#[test]
fn test_full_sqlite_hydrate_and_flush_across_restart() {
    let db = NetworksDatabase::open_in_memory().expect("in-memory SQLite DB");
    let mut graph = NetworkGraph::new();
    let mut storage = StorageRegistry::new();

    // Blocks (Controller, Wireless TX/RX, Quantum, Drawer, CellDrive, EnderDrive, Cargo Pusher)
    let ctrl = coord(0, 64, 0);
    let tx = coord(1, 64, 0);
    let rx = coord(50, 70, 50);
    let q_coord = coord(2, 64, 0);
    let d_coord = coord(3, 64, 0);
    let cd_coord = coord(4, 64, 0);
    let ed_coord = coord(5, 64, 0);
    let pusher_coord = coord(6, 64, 0);

    graph.place_machine(NetworkMachineData::new(ctrl.clone(), "NTW_CONTROLLER", NodeType::Controller));
    graph.place_machine(NetworkMachineData::new(tx.clone(), "NTW_WIRELESS_TRANSMITTER", NodeType::WirelessTransmitter));
    graph.place_machine(NetworkMachineData::new(rx.clone(), "NTW_WIRELESS_RECEIVER", NodeType::WirelessReceiver));
    graph.place_machine(NetworkMachineData::new(q_coord.clone(), "NTW_QUANTUM_STORAGE_ADVANCED", NodeType::QuantumStorage));
    graph.place_machine(NetworkMachineData::new(d_coord.clone(), "NTW_EXPANSION_DRAWER", NodeType::NetworksDrawer));
    graph.place_machine(NetworkMachineData::new(cd_coord.clone(), "NTW_CELL_DRIVE", NodeType::CellDrive));
    graph.place_machine(NetworkMachineData::new(ed_coord.clone(), "NTW_ENDER_DRIVE", NodeType::EnderDrive));

    let mut pusher = NetworkMachineData::new(pusher_coord.clone(), "NTW_PUSHER", NodeType::Pusher);
    pusher.facing = Facing::South;
    pusher.filter_mode = FilterMode::Blacklist;
    pusher.match_option = MatchOption::IgnoreLore;
    pusher.custom_amount = 16;
    pusher.template_items = vec![Some(ItemKey::vanilla("minecraft:diamond"))];
    pusher.extra = serde_json::json!({ "custom_note": "persist-ok" });
    graph.place_machine(pusher);

    // Wireless link
    graph.set_wireless_link(tx.clone(), rx.clone());

    // Quantum storage
    let mut qs = QuantumStorageState::new(12_345, true);
    qs.deposit(&ItemKey::vanilla("minecraft:netherite_ingot"), 777, MatchOption::Exact, true);
    qs.set_locked(true);
    qs.toggle_void_excess();
    storage.quantum_storages.insert(q_coord.clone(), qs);

    // Drawer
    let mut drawer = DrawerState::new(StorageUnitType::Advanced);
    drawer.deposit(&ItemKey::vanilla("minecraft:emerald"), 256, MatchOption::Exact);
    drawer.deposit(&ItemKey::vanilla("minecraft:gold_ingot"), 512, MatchOption::Exact);
    drawer.set_locked(true);
    drawer.void_excess = true;
    storage.drawers.insert(d_coord.clone(), drawer);

    // Cells
    let mut cell1 = CellState::new("cell-persist-1", CellTier::T4);
    cell1.upgrade_max_types(2, 64);
    cell1.void_excess = true;
    cell1.deposit(&ItemKey::vanilla("minecraft:redstone"), 1024, MatchOption::Exact);
    cell1.deposit(&ItemKey::vanilla("minecraft:lapis_lazuli"), 2048, MatchOption::Exact);
    storage.cells.insert("cell-persist-1".to_string(), cell1);

    let mut cell2 = CellState::new("cell-ender-2", CellTier::T2);
    cell2.deposit(&ItemKey::vanilla("minecraft:ender_pearl"), 64, MatchOption::Exact);
    storage.cells.insert("cell-ender-2".to_string(), cell2);

    // CellDrive
    let mut cd = CellDriveState::new(Some("uuid-owner-cd".to_string()));
    cd.whitelist.push("uuid-friend-1".to_string());
    assert!(cd.insert_cell("cell-persist-1"));
    storage.cell_drives.insert(cd_coord.clone(), cd);

    // EnderDrive + EnderChannel
    let mut ed = EnderDriveState::new(Some("shared-vault".to_string()), Some("uuid-owner-ed".to_string()));
    ed.whitelist.push("uuid-friend-2".to_string());
    storage.ender_drives.insert(ed_coord.clone(), ed);

    let mut ech = EnderChannelState::new("shared-vault");
    assert!(ech.insert_cell("cell-ender-2"));
    storage.ender_channels.insert("shared-vault".to_string(), ech);

    // Flush to SQLite
    let written = flush_runtime_to_db(&db, &graph, &storage).expect("flush_runtime_to_db");
    assert!(written >= 14, "expected all runtime entities flushed, wrote {written}");

    // Simulate server restart: fresh empty graph & storage
    let mut graph2 = NetworkGraph::new();
    let mut storage2 = StorageRegistry::new();
    let stats = hydrate_runtime_from_db(&db, &mut graph2, &mut storage2).expect("hydrate_runtime_from_db");

    assert_eq!(stats.blocks, 8);
    assert_eq!(stats.wireless_links, 1);
    assert_eq!(stats.quantums, 1);
    assert_eq!(stats.drawers, 1);
    assert_eq!(stats.cells, 2);
    assert_eq!(stats.cell_drives, 1);
    assert_eq!(stats.ender_drives, 1);

    // Verify lossless recovery across every entity
    let p2 = graph2.get_machine(&pusher_coord).expect("recovered pusher");
    assert_eq!(p2.facing, Facing::South);
    assert_eq!(p2.filter_mode, FilterMode::Blacklist);
    assert_eq!(p2.match_option, MatchOption::IgnoreLore);
    assert_eq!(p2.custom_amount, 16);
    assert_eq!(p2.template_items, vec![Some(ItemKey::vanilla("minecraft:diamond"))]);
    assert_eq!(p2.extra.get("custom_note").and_then(|v| v.as_str()), Some("persist-ok"));

    assert_eq!(graph2.wireless_links.get(&tx), Some(&rx));

    let qs2 = &storage2.quantum_storages[&q_coord];
    assert_eq!(qs2.item, Some(ItemKey::vanilla("minecraft:netherite_ingot")));
    assert_eq!(qs2.amount, 777);
    assert_eq!(qs2.limit, 12_345);
    assert!(qs2.supports_custom_max);
    assert!(qs2.locked);
    assert!(qs2.void_excess);

    let d2 = &storage2.drawers[&d_coord];
    assert_eq!(d2.unit_type, StorageUnitType::Advanced);
    assert!(d2.locked);
    assert!(d2.void_excess);
    assert_eq!(d2.count_of(&ItemKey::vanilla("minecraft:emerald"), MatchOption::Exact), 256);
    assert_eq!(d2.count_of(&ItemKey::vanilla("minecraft:gold_ingot"), MatchOption::Exact), 512);

    let c1_2 = &storage2.cells["cell-persist-1"];
    assert_eq!(c1_2.tier, CellTier::T4);
    assert!(c1_2.void_excess);
    assert_eq!(c1_2.count_of(&ItemKey::vanilla("minecraft:redstone"), MatchOption::Exact), 1024);
    assert_eq!(c1_2.count_of(&ItemKey::vanilla("minecraft:lapis_lazuli"), MatchOption::Exact), 2048);

    let cd2 = &storage2.cell_drives[&cd_coord];
    assert_eq!(cd2.owner_uuid.as_deref(), Some("uuid-owner-cd"));
    assert_eq!(cd2.whitelist, vec!["uuid-friend-1".to_string()]);
    assert_eq!(cd2.cell_uuids, vec!["cell-persist-1".to_string()]);

    let ed2 = &storage2.ender_drives[&ed_coord];
    assert_eq!(ed2.channel_id.as_deref(), Some("shared-vault"));
    assert_eq!(ed2.owner_uuid.as_deref(), Some("uuid-owner-ed"));
    assert_eq!(ed2.whitelist, vec!["uuid-friend-2".to_string()]);

    let ech2 = &storage2.ender_channels["shared-vault"];
    assert_eq!(ech2.cell_uuids, vec!["cell-ender-2".to_string()]);
}

// ============================================================================
// 5. All Tool Effects & Storage Command Mutations
// ============================================================================

#[test]
fn test_all_tool_effects_and_storage_commands() {
    let mut graph = NetworkGraph::new();
    let mut storage = StorageRegistry::new();
    let mut crayon_controllers: HashSet<BlockCoord> = HashSet::new();
    let mut debug_mode = false;
    let cfg = NetworksConfig::default();
    let player: u128 = 0xCC03;

    // Network setup
    let ctrl = coord(0, 64, 0);
    graph.place_machine(NetworkMachineData::new(ctrl.clone(), "NTW_CONTROLLER", NodeType::Controller));

    let mut pnode = NetworkMachineData::new(coord(0, 65, 0), "NTW_POWER_NODE_1", NodeType::PowerNode);
    pnode.power_stored = 10_000;
    pnode.power_capacity = 20_000;
    graph.place_machine(pnode);

    let grid_coord = coord(1, 64, 0);
    graph.place_machine(NetworkMachineData::new(grid_coord.clone(), "NTW_GRID", NodeType::Grid));

    let mut mon1 = NetworkMachineData::new(coord(0, 64, 1), "NTW_STORAGE_MONITOR", NodeType::StorageMonitor);
    mon1.facing = Facing::South;
    graph.place_machine(mon1);
    let q1_coord = coord(0, 64, 2);
    graph.place_machine(NetworkMachineData::new(q1_coord.clone(), "NTW_QUANTUM_STORAGE_1", NodeType::QuantumStorage));
    let mut qs1 = QuantumStorageState::new(1_000, false);
    qs1.deposit(&ItemKey::vanilla("minecraft:diamond"), 200, MatchOption::Exact, true);
    storage.quantum_storages.insert(q1_coord.clone(), qs1);

    let mut mon2 = NetworkMachineData::new(coord(-1, 64, 0), "NTW_STORAGE_MONITOR", NodeType::StorageMonitor);
    mon2.facing = Facing::West;
    graph.place_machine(mon2);
    let d_coord = coord(-2, 64, 0);
    graph.place_machine(NetworkMachineData::new(d_coord.clone(), "NTW_EXPANSION_DRAWER", NodeType::NetworksDrawer));
    let mut drawer = DrawerState::new(StorageUnitType::Small);
    drawer.deposit(&ItemKey::vanilla("minecraft:emerald"), 50, MatchOption::Exact);
    storage.drawers.insert(d_coord.clone(), drawer);

    let tx_coord = coord(2, 64, 0);
    let rx_coord = coord(20, 64, 20);
    graph.place_machine(NetworkMachineData::new(tx_coord.clone(), "NTW_WIRELESS_TRANSMITTER", NodeType::WirelessTransmitter));
    graph.place_machine(NetworkMachineData::new(rx_coord.clone(), "NTW_WIRELESS_RECEIVER", NodeType::WirelessReceiver));

    let pusher_coord = coord(0, 64, -1);
    let mut pusher = NetworkMachineData::new(pusher_coord.clone(), "NTW_PUSHER", NodeType::Pusher);
    pusher.facing = Facing::North;
    graph.place_machine(pusher);

    let ender_coord = coord(1, 65, 0);
    graph.place_machine(NetworkMachineData::new(ender_coord.clone(), "NTW_ENDER_DRIVE", NodeType::EnderDrive));

    // Target empty quantum storage for FillContainerFromNetwork & PasteItemFrameTemplate
    let q2_coord = coord(10, 64, 10);
    storage.quantum_storages.insert(q2_coord.clone(), QuantumStorageState::new(500, false));

    // (1) NetworkCrayon via handle_tool_use -> ToggleParticleHighlight
    let stats_before = build_inspected_network_stats(&grid_coord, &mut graph, &storage, &crayon_controllers, &cfg)
        .expect("inspected network stats");
    assert!(!stats_before.highlight_enabled);
    assert_eq!(stats_before.power_stored, 10_000);
    assert_eq!(stats_before.quantum_count, 1);
    assert_eq!(stats_before.drawer_count, 1);
    assert_eq!(stats_before.drive_count, 1);

    let mut crayon_ctx = ToolInteractionContext::new(player, ctrl.clone());
    crayon_ctx.target_coord = Some(ctrl.clone());
    crayon_ctx.target_machine = graph.get_machine(&ctrl).cloned();
    crayon_ctx.network_stats = Some(stats_before);
    let crayon_res = handle_tool_use(ToolKind::NetworkCrayon, &ToolData::None, &crayon_ctx);
    let _ = apply_all_tool_effects(
        crayon_res,
        &mut graph,
        &mut storage,
        &mut crayon_controllers,
        &mut debug_mode,
        &cfg,
    );
    assert!(crayon_controllers.contains(&ctrl));

    // (2) NetworkWirelessConfigurator -> BindWireless
    let mut tx_ctx = ToolInteractionContext::new(player, tx_coord.clone());
    tx_ctx.sneaking = true;
    tx_ctx.target_coord = Some(tx_coord.clone());
    tx_ctx.target_machine = graph.get_machine(&tx_coord).cloned();
    let step1 = handle_tool_use(ToolKind::NetworkWirelessConfigurator, &ToolData::None, &tx_ctx);
    let pending_data = step1.updated_tool_data.expect("WirelessPending data");

    let mut rx_ctx = ToolInteractionContext::new(player, rx_coord.clone());
    rx_ctx.target_coord = Some(rx_coord.clone());
    rx_ctx.target_machine = graph.get_machine(&rx_coord).cloned();
    let step2 = handle_tool_use(ToolKind::NetworkWirelessConfigurator, &pending_data, &rx_ctx);
    let bind_out = apply_all_tool_effects(
        step2,
        &mut graph,
        &mut storage,
        &mut crayon_controllers,
        &mut debug_mode,
        &cfg,
    );
    assert_eq!(graph.wireless_links.get(&tx_coord), Some(&rx_coord));
    assert!(bind_out.dirty_blocks.contains(&tx_coord));
    assert!(bind_out.dirty_blocks.contains(&rx_coord));

    // (3) NetworkRemote (tier 4) -> OpenRemoteGrid
    let mut bind_remote_ctx = ToolInteractionContext::new(player, grid_coord.clone());
    bind_remote_ctx.sneaking = true;
    bind_remote_ctx.target_coord = Some(grid_coord.clone());
    bind_remote_ctx.target_machine = graph.get_machine(&grid_coord).cloned();
    let r_bind = handle_tool_use(ToolKind::NetworkRemote { tier: 4 }, &ToolData::None, &bind_remote_ctx);
    let r_data = r_bind.updated_tool_data.expect("RemoteBinding data");

    let open_remote_ctx = ToolInteractionContext::new(player, coord(100, 64, 100));
    let r_open = handle_tool_use(ToolKind::NetworkRemote { tier: 4 }, &r_data, &open_remote_ctx);
    let r_out = apply_all_tool_effects(
        r_open,
        &mut graph,
        &mut storage,
        &mut crayon_controllers,
        &mut debug_mode,
        &cfg,
    );
    assert!(matches!(r_out.open_gui, Some(GuiKind::NetworkGrid { .. })));

    // (4) Direct batch of ToolEffects covering remaining variants:
    // UpdateMachine, PasteItemFrameTemplate, BindChainTargets, SetEnderDriveChannel,
    // BindCollectRune, DepositToStorage, ExtractFromStorage, FillContainerFromNetwork
    let mut updated_pusher = graph.get_machine(&pusher_coord).unwrap().clone();
    updated_pusher.facing = Facing::East;
    let effect_batch = ToolResult {
        success: true,
        messages: vec![ToolMessage::new("networks.tool.batch_ok")],
        updated_tool_data: None,
        effects: vec![
            ToolEffect::UpdateMachine {
                coord: pusher_coord.clone(),
                updated: Box::new(updated_pusher),
            },
            ToolEffect::PasteItemFrameTemplate {
                target_coord: pusher_coord.clone(),
                template: ItemKey::vanilla("minecraft:gold_ingot"),
            },
            ToolEffect::BindChainTargets {
                machine_coord: pusher_coord.clone(),
                targets: vec![coord(5, 64, 5)],
            },
            ToolEffect::SetEnderDriveChannel {
                coord: ender_coord.clone(),
                channel_id: "tool-ch".to_string(),
            },
            ToolEffect::BindCollectRune {
                player_uuid: player,
                controller: ctrl.clone(),
                enabled: true,
            },
            ToolEffect::DepositToStorage {
                coord: q1_coord.clone(),
                stack: StoredItemStack::new(ItemKey::vanilla("minecraft:diamond"), 100),
            },
            ToolEffect::ExtractFromStorage {
                coord: q1_coord.clone(),
                stack: StoredItemStack::new(ItemKey::vanilla("minecraft:diamond"), 40),
            },
            ToolEffect::FillContainerFromNetwork {
                controller: ctrl.clone(),
                container_coord: q2_coord.clone(),
                template: ItemKey::vanilla("minecraft:diamond"),
                amount: 60,
            },
        ],
    };
    let batch_out = apply_all_tool_effects(
        effect_batch,
        &mut graph,
        &mut storage,
        &mut crayon_controllers,
        &mut debug_mode,
        &cfg,
    );
    assert_eq!(graph.get_machine(&pusher_coord).unwrap().facing, Facing::East);
    assert_eq!(
        graph.get_machine(&pusher_coord).unwrap().template_items,
        vec![Some(ItemKey::vanilla("minecraft:gold_ingot"))]
    );
    assert!(graph.get_machine(&pusher_coord).unwrap().extra.get("bound_targets").is_some());
    assert_eq!(
        storage.ender_drives[&ender_coord].channel_id.as_deref(),
        Some("tool-ch")
    );
    assert!(storage.ender_channels.contains_key("tool-ch"));
    assert_eq!(
        graph
            .get_machine(&ctrl)
            .unwrap()
            .extra
            .get("collect_rune_players")
            .and_then(|v| v.get(player.to_string()))
            .and_then(|v| v.as_bool()),
        Some(true)
    );
    // q1 started at 200 -> +100 = 300 -> -40 = 260 -> FillContainerFromNetwork(-60) = 200
    assert_eq!(storage.quantum_storages[&q1_coord].amount, 200);
    assert_eq!(storage.quantum_storages[&q2_coord].amount, 60);
    assert!(batch_out.dirty_quantums.contains(&q1_coord));
    assert!(batch_out.dirty_quantums.contains(&q2_coord));

    // (5) Storage command snapshots & mutations: add / reduce on QuantumStorage & Drawer
    let q_snap = build_targeted_storage_snapshot(&q1_coord, &storage).expect("quantum snapshot");
    assert_eq!(q_snap.amount, 200);
    assert_eq!(apply_storage_command_mutation(&q1_coord, 150, &mut storage), Some((200, 350)));
    assert_eq!(apply_storage_command_mutation(&q1_coord, -100, &mut storage), Some((350, 250)));

    let d_snap = build_targeted_storage_snapshot(&d_coord, &storage).expect("drawer snapshot");
    assert_eq!(d_snap.amount, 50);
    assert_eq!(apply_storage_command_mutation(&d_coord, 25, &mut storage), Some((50, 75)));
    assert_eq!(apply_storage_command_mutation(&d_coord, -75, &mut storage), Some((75, 0)));
    assert!(storage.drawers[&d_coord].slots.is_empty());

    assert_eq!(apply_storage_command_mutation(&ctrl, 10, &mut storage), None);

    // (6) NetworkRake -> HarvestNetworkBlock
    let mut rake_ctx = ToolInteractionContext::new(player, q1_coord.clone());
    rake_ctx.target_coord = Some(q1_coord.clone());
    rake_ctx.target_machine = graph.get_machine(&q1_coord).cloned();
    let rake_res = handle_tool_use(ToolKind::NetworkRake, &ToolData::None, &rake_ctx);
    let rake_out = apply_all_tool_effects(
        rake_res,
        &mut graph,
        &mut storage,
        &mut crayon_controllers,
        &mut debug_mode,
        &cfg,
    );
    assert!(graph.get_machine(&q1_coord).is_none());
    assert!(!storage.quantum_storages.contains_key(&q1_coord));
    assert!(rake_out.clear_world_blocks.contains(&q1_coord));
    assert!(rake_out.dirty_blocks.contains(&q1_coord));
    assert!(rake_out.dirty_quantums.contains(&q1_coord));
    assert_eq!(rake_out.give_items.len(), 1);
}
