//! Horizon-decoupled runtime GUI controller bridging all 13 NetworksExpansion GUI screens,
//! all 22 `GuiAction` variants, and interactive chat input handling against `NetworkGraph`,
//! `StorageRegistry`, `RecipeRegistry`, `GuiSessionManager`, and `NetworksConfig`.

use std::collections::HashSet;

use super::config::NetworksConfig;
use super::crafting::{
    AssemblyDriveState, AutoCrafterState, CraftLimit, CraftingBlueprint, CraftingNetworkAccess,
    RecipeRegistry, craft_from_grid_with_registry, encode_blueprint,
};
use super::gui::{
    AssemblyDriveSnapshot, AssemblyRecipeSummary, AutoCrafterSnapshot, BlueprintEncoderSnapshot,
    CargoMachineSnapshot, CellBrowserSnapshot, CellDriveSnapshot, CellSlotSummary,
    ChatInputResult, CraftingGridSnapshot, DrawerSnapshot, GridSearchEngine, GridSnapshot,
    GuiAction, GuiKind, GuiSessionManager, GuiView, GuideCatalog, GuideCategory, GuideRecipeEntry,
    ItemFlowSnapshot, MAX_CUSTOM_GRID_AMOUNT, QuantumStorageSnapshot, render_assembly_drive,
    render_auto_crafter, render_blueprint_encoder, render_cargo_machine, render_cell_browser,
    render_cell_drive, render_crafting_grid, render_expansion_guide, render_item_flow_viewer,
    render_network_grid, render_networks_drawer, render_quantum_storage,
};
use super::items::{ItemCategory, find_item, items_by_category, recipes_for_output, to_item_key};
use super::storage::{
    DrawerState, EnderChannelState, QUANTUM_TIER_LIMITS, QuantumStorageState, StorageRegistry,
    StorageUnitType,
};
use super::topology::{NetworkGraph, NetworkRoot};
use super::types::{
    AccessMode, BlockCoord, CraftType, ItemKey, ItemRequest, MatchOption, NetworkMachineData,
    NodeType, SortOrder, StoredItemStack, TransferDirection,
};

/// Batch of side effects produced by executing a [`GuiAction`] against the decoupled runtime.
/// The host/Horizon adapter applies inventory transfers, menu re-opens/closes, chat prompts,
/// and SQLite persistence for dirty coordinates/cells.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GuiEffectBatch {
    pub give_items: Vec<(ItemKey, i64)>,
    pub consume_items: Vec<(ItemKey, i64)>,
    pub quantum_deposits: Vec<(BlockCoord, ItemKey, i64)>,
    pub quantum_deposit_any: Vec<(BlockCoord, i64)>,
    pub deposit_all_to_controller: Option<BlockCoord>,
    pub reopen_kind: Option<GuiKind>,
    pub close_menu: bool,
    pub chat_prompt_key: Option<&'static str>,
    pub dirty_blocks: Vec<BlockCoord>,
    pub dirty_quantums: Vec<BlockCoord>,
    pub dirty_drawers: Vec<BlockCoord>,
    pub dirty_cells: Vec<String>,
}

/// Stateless Horizon-decoupled runtime GUI controller facade.
#[derive(Clone, Copy, Debug, Default)]
pub struct GuiRuntimeBridge;

impl GuiRuntimeBridge {
    pub fn gui_kind_for_machine(
        graph: &NetworkGraph,
        machine: &NetworkMachineData,
    ) -> Option<GuiKind> {
        gui_kind_for_machine(graph, machine)
    }

    pub fn render_gui_kind(
        kind: &GuiKind,
        graph: &mut NetworkGraph,
        storage: &StorageRegistry,
        recipes: &RecipeRegistry,
        cfg: &NetworksConfig,
        zh: bool,
        is_op: bool,
    ) -> GuiView {
        render_gui_kind(kind, graph, storage, recipes, cfg, zh, is_op)
    }

    pub fn apply_gui_action(
        player_uuid: u128,
        action: GuiAction,
        graph: &mut NetworkGraph,
        storage: &mut StorageRegistry,
        recipes: &RecipeRegistry,
        gui_mgr: &mut GuiSessionManager,
        is_op: bool,
    ) -> GuiEffectBatch {
        apply_gui_action(player_uuid, action, graph, storage, recipes, gui_mgr, is_op)
    }

    pub fn handle_player_chat_input(
        player_uuid: u128,
        raw_text: &str,
        graph: &mut NetworkGraph,
        storage: &mut StorageRegistry,
        gui_mgr: &mut GuiSessionManager,
    ) -> Option<(GuiKind, &'static str, Vec<BlockCoord>)> {
        handle_player_chat_input(player_uuid, raw_text, graph, storage, gui_mgr)
    }
}

/// Maps every interactive [`NodeType`] to its corresponding [`GuiKind`].
/// Returns `None` for workbenches handled by `workbench_gui`.
pub fn gui_kind_for_machine(
    graph: &NetworkGraph,
    machine: &NetworkMachineData,
) -> Option<GuiKind> {
    match machine.node_type {
        NodeType::Grid | NodeType::VisualGrid | NodeType::HangingGrid => {
            let controller = graph
                .controller_for_node(&machine.coord)
                .cloned()
                .unwrap_or_else(|| machine.coord.clone());
            let upper_id = machine.item_id.to_ascii_uppercase();
            if upper_id.contains("CRAFTING") {
                Some(GuiKind::NetworkCraftingGrid {
                    controller,
                    page: 0,
                    sort: SortOrder::AmountDesc,
                    filter: None,
                    grid_slots: Default::default(),
                    smart_mode: true,
                })
            } else {
                Some(GuiKind::NetworkGrid {
                    controller,
                    page: 0,
                    sort: SortOrder::AmountDesc,
                    filter: None,
                    custom_amount: machine.custom_amount.clamp(1, MAX_CUSTOM_GRID_AMOUNT),
                    is_new_style: upper_id.contains("NEW_STYLE") || upper_id.contains("ADVANCED"),
                })
            }
        }
        NodeType::QuantumStorage => Some(GuiKind::QuantumStorage {
            coord: machine.coord.clone(),
        }),
        NodeType::NetworksDrawer | NodeType::SimpleStorageChest => Some(GuiKind::NetworksDrawer {
            coord: machine.coord.clone(),
            page: 0,
        }),
        NodeType::CellDrive => Some(GuiKind::CellDrive {
            coord: machine.coord.clone(),
        }),
        NodeType::EnderDrive => Some(GuiKind::EnderDrive {
            coord: machine.coord.clone(),
        }),
        NodeType::Import
        | NodeType::AdvancedImport
        | NodeType::Export
        | NodeType::AdvancedExport
        | NodeType::Grabber
        | NodeType::SmartGrabber
        | NodeType::Pusher
        | NodeType::Purger
        | NodeType::AdvancedPurger
        | NodeType::GreedyBlock
        | NodeType::AdvancedGreedyBlock
        | NodeType::Transfer
        | NodeType::TransferPusher
        | NodeType::TransferGrabber
        | NodeType::LineTransfer
        | NodeType::LineTransferPusher
        | NodeType::LineTransferGrabber
        | NodeType::LineTransferVanillaPusher
        | NodeType::LineTransferVanillaGrabber
        | NodeType::ChainGrabber
        | NodeType::ChainPusher
        | NodeType::ChainTransceiver
        | NodeType::ItemDifferenter
        | NodeType::Vacuum
        | NodeType::AdvancedVacuum => Some(GuiKind::CargoMachine {
            coord: machine.coord.clone(),
        }),
        NodeType::Crafter | NodeType::Decoder => Some(GuiKind::AutoCrafter {
            coord: machine.coord.clone(),
        }),
        NodeType::Encoder => Some(GuiKind::BlueprintEncoder {
            coord: machine.coord.clone(),
        }),
        NodeType::AssemblyDrive | NodeType::AssemblyMonitor | NodeType::AssemblyWorkshop => {
            Some(GuiKind::AssemblyDrive {
                coord: machine.coord.clone(),
            })
        }
        NodeType::FlowViewer => {
            let controller = graph
                .controller_for_node(&machine.coord)
                .cloned()
                .unwrap_or_else(|| machine.coord.clone());
            Some(GuiKind::ItemFlowViewer {
                controller,
                page: 0,
            })
        }
        NodeType::ExpansionWorkbench
        | NodeType::QuantumWorkbench
        | NodeType::StorageUnitUpgradeTable
        | NodeType::NetworkCraftingTable => None,
        _ => Some(GuiKind::ExpansionGuide {
            category_index: 0,
            page: 0,
            viewing_recipe_for: Some(machine.item_id.clone()),
        }),
    }
}

/// Renders all 13 [`GuiKind`] variants using live snapshots from `graph`, `storage`, and `recipes`.
pub fn render_gui_kind(
    kind: &GuiKind,
    graph: &mut NetworkGraph,
    storage: &StorageRegistry,
    recipes: &RecipeRegistry,
    cfg: &NetworksConfig,
    zh: bool,
    is_op: bool,
) -> GuiView {
    let search = GridSearchEngine::new(cfg.enable_pinyin_search);

    match kind {
        GuiKind::NetworkGrid { controller, .. } => {
            let snap = build_grid_snapshot(graph, storage, controller);
            render_network_grid(kind, &snap, &search)
        }
        GuiKind::NetworkCraftingGrid {
            controller,
            grid_slots,
            ..
        } => {
            let grid = build_grid_snapshot(graph, storage, controller);
            let output = find_crafting_grid_recipe(recipes, grid_slots).map(|r| r.output.clone());
            let snap = CraftingGridSnapshot {
                grid,
                output,
                last_crafted: None,
            };
            render_crafting_grid(kind, &snap, &search)
        }
        GuiKind::QuantumStorage { coord } => {
            let machine = graph.get_machine(coord);
            let q = storage
                .quantum_storages
                .get(coord)
                .cloned()
                .unwrap_or_else(|| {
                    let cap = machine
                        .and_then(|m| find_item(&m.item_id))
                        .map(|d| d.capacity)
                        .filter(|&c| c > 0)
                        .unwrap_or(QUANTUM_TIER_LIMITS[1]);
                    let adv = machine
                        .map(|m| m.item_id.to_ascii_uppercase().contains("ADVANCED"))
                        .unwrap_or(false);
                    QuantumStorageState::new(cap, adv)
                });
            let tier = machine
                .and_then(|m| find_item(&m.item_id))
                .map(|d| d.tier)
                .unwrap_or_else(|| infer_quantum_tier(q.limit));
            let stored = q.item.map(|k| StoredItemStack::new(k, q.amount));
            let snap = QuantumStorageSnapshot {
                coord: coord.clone(),
                tier,
                stored,
                limit: q.limit,
                custom_limit: if q.supports_custom_max {
                    Some(q.limit)
                } else {
                    None
                },
                locked: q.locked,
                void_excess: q.void_excess,
            };
            render_quantum_storage(&snap)
        }
        GuiKind::NetworksDrawer { coord, page } => {
            let snap = if let Some(drawer) = storage.drawers.get(coord) {
                let max_types = drawer.max_types();
                let mut slots: Vec<Option<StoredItemStack>> = Vec::with_capacity(max_types);
                for stack in &drawer.slots {
                    slots.push(Some(stack.clone()));
                }
                while slots.len() < max_types {
                    slots.push(None);
                }
                DrawerSnapshot {
                    coord: coord.clone(),
                    tier: drawer.unit_type.tier(),
                    slots,
                    slot_capacity: drawer.max_each(),
                    locked: drawer.locked,
                    void_excess: drawer.void_excess,
                }
            } else if let Some(chest) = storage.simple_chests.get(coord) {
                DrawerSnapshot {
                    coord: coord.clone(),
                    tier: 1,
                    slots: chest.slots.clone(),
                    slot_capacity: 64,
                    locked: false,
                    void_excess: false,
                }
            } else {
                let tier = graph
                    .get_machine(coord)
                    .and_then(|m| find_item(&m.item_id))
                    .map(|d| d.tier.clamp(1, 13))
                    .unwrap_or(1);
                let unit = StorageUnitType::from_tier(tier).unwrap_or(StorageUnitType::Tiny);
                let default_drawer = DrawerState::new(unit);
                DrawerSnapshot {
                    coord: coord.clone(),
                    tier: default_drawer.unit_type.tier(),
                    slots: vec![None; default_drawer.max_types()],
                    slot_capacity: default_drawer.max_each(),
                    locked: false,
                    void_excess: false,
                }
            };
            render_networks_drawer(&snap, *page)
        }
        GuiKind::CellDrive { coord } => {
            let cell_uuids = storage.drive_cell_uuids(coord);
            let cells = build_cell_slot_summaries(storage, &cell_uuids, zh);
            let power_stored = node_network_power(graph, coord);
            let snap = CellDriveSnapshot {
                coord: coord.clone(),
                cells,
                power_stored,
                is_ender: false,
                channel_id: None,
            };
            render_cell_drive(&snap)
        }
        GuiKind::EnderDrive { coord } => {
            let channel_id = storage
                .ender_drives
                .get(coord)
                .and_then(|d| d.channel_id.clone())
                .or_else(|| {
                    graph
                        .get_machine(coord)
                        .and_then(|m| m.extra.get("channel_id"))
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string())
                });
            let cell_uuids = storage.drive_cell_uuids(coord);
            let cells = build_cell_slot_summaries(storage, &cell_uuids, zh);
            let power_stored = node_network_power(graph, coord);
            let snap = CellDriveSnapshot {
                coord: coord.clone(),
                cells,
                power_stored,
                is_ender: true,
                channel_id,
            };
            render_cell_drive(&snap)
        }
        GuiKind::CellBrowser {
            cell_uuid,
            page,
            filter,
            ..
        } => {
            let snap = if let Some(cell) = storage.cells.get(cell_uuid) {
                let short_id = &cell.cell_uuid[..cell.cell_uuid.len().min(8)];
                let cell_name = if zh {
                    format!("{} 存储元件 ({})", cell.tier.label(), short_id)
                } else {
                    format!("{} Cell ({})", cell.tier.label(), short_id)
                };
                CellBrowserSnapshot {
                    cell_uuid: cell.cell_uuid.clone(),
                    cell_name,
                    items: cell.all_items(),
                    used_types: cell.items.len(),
                    max_types: cell.max_types,
                    used_bytes: cell.total_stored(),
                    max_bytes: cell.max_total_amount,
                }
            } else {
                CellBrowserSnapshot {
                    cell_uuid: cell_uuid.clone(),
                    cell_name: cell_uuid.clone(),
                    items: Vec::new(),
                    used_types: 0,
                    max_types: 0,
                    used_bytes: 0,
                    max_bytes: 0,
                }
            };
            render_cell_browser(&snap, *page, filter.as_deref(), &search)
        }
        GuiKind::CargoMachine { coord } => {
            let machine = graph
                .get_machine(coord)
                .cloned()
                .unwrap_or_else(|| NetworkMachineData::new(coord.clone(), "NTW_PUSHER", NodeType::Pusher));
            let target_coord = coord.offset(machine.facing, 1);
            let target_block_name = if let Some(tm) = graph.get_machine(&target_coord) {
                Some(tm.item_id.clone())
            } else if storage.quantum_storages.contains_key(&target_coord) {
                Some("NTW_QUANTUM_STORAGE".to_string())
            } else if storage.drawers.contains_key(&target_coord) {
                Some("NTW_EXPANSION_DRAWER".to_string())
            } else if storage.vanilla_containers.contains_key(&target_coord) {
                Some("minecraft:chest".to_string())
            } else {
                None
            };
            let connected = graph.controller_for_node(coord).is_some();
            let status_message = match (connected, zh) {
                (true, true) => "已连接网络".to_string(),
                (true, false) => "Connected".to_string(),
                (false, true) => "未连接网络".to_string(),
                (false, false) => "Disconnected".to_string(),
            };
            let snap = CargoMachineSnapshot {
                machine,
                target_block_name,
                status_message,
            };
            render_cargo_machine(&snap)
        }
        GuiKind::AutoCrafter { coord } => {
            let machine = graph.get_machine(coord).cloned();
            let is_advanced = machine
                .as_ref()
                .map(|m| m.item_id.to_ascii_uppercase().contains("ADVANCED"))
                .unwrap_or(false);
            let crafter_state: Option<AutoCrafterState> = machine
                .as_ref()
                .and_then(|m| m.extra.get("auto_crafter"))
                .and_then(|v| serde_json::from_value(v.clone()).ok());
            let blueprint: Option<CraftingBlueprint> = crafter_state
                .as_ref()
                .and_then(|s| s.blueprint.clone())
                .or_else(|| {
                    machine
                        .as_ref()
                        .and_then(|m| m.extra.get("blueprint"))
                        .and_then(|v| serde_json::from_value(v.clone()).ok())
                });
            let craft_type = blueprint
                .as_ref()
                .map(|bp| bp.craft_type)
                .or_else(|| {
                    machine
                        .as_ref()
                        .and_then(|m| m.extra.get("craft_type"))
                        .and_then(|v| serde_json::from_value(v.clone()).ok())
                })
                .unwrap_or(CraftType::CraftingTable);
            let blueprint_name = blueprint.as_ref().map(|bp| bp.blueprint_id.clone());
            let blueprint_output = blueprint.as_ref().map(|bp| bp.output.key.clone());
            let buffer_items = machine
                .as_ref()
                .map(|m| m.template_items.clone())
                .unwrap_or_default();
            let connected = graph.controller_for_node(coord).is_some();
            let status_message = if blueprint.is_none() {
                if zh { "等待蓝图" } else { "No Blueprint" }.to_string()
            } else if connected {
                if zh { "就绪 / 运行中" } else { "Ready / Active" }.to_string()
            } else {
                if zh { "未连接网络" } else { "Disconnected" }.to_string()
            };
            let snap = AutoCrafterSnapshot {
                coord: coord.clone(),
                craft_type,
                blueprint_name,
                blueprint_output,
                is_advanced,
                status_message,
                buffer_items,
            };
            render_auto_crafter(&snap)
        }
        GuiKind::BlueprintEncoder { coord } => {
            let machine = graph.get_machine(coord);
            let mut recipe_slots: [Option<ItemKey>; 9] = Default::default();
            if let Some(m) = machine {
                for (i, slot) in m.template_items.iter().take(9).enumerate() {
                    recipe_slots[i] = slot.clone();
                }
            }
            let craft_type = machine
                .and_then(|m| m.extra.get("craft_type"))
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or(CraftType::CraftingTable);
            let has_blank_blueprint = machine
                .and_then(|m| m.extra.get("has_blank_blueprint"))
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            let output = recipes
                .find_match(craft_type, &recipe_slots)
                .map(|r| r.output.key.clone());
            let snap = BlueprintEncoderSnapshot {
                coord: coord.clone(),
                craft_type,
                recipe_slots,
                output,
                has_blank_blueprint,
            };
            render_blueprint_encoder(&snap)
        }
        GuiKind::AssemblyDrive { coord } => {
            let controller = graph.controller_for_node(coord).cloned();
            let power_stored = node_network_power(graph, coord);
            let storage_coords = controller
                .as_ref()
                .map(|c| collect_storage_access_for_controller(graph, c))
                .unwrap_or_default();
            let drive_state: Option<AssemblyDriveState> = graph
                .get_machine(coord)
                .and_then(|m| m.extra.get("assembly_drive"))
                .and_then(|v| serde_json::from_value(v.clone()).ok());

            let mut assembly_recipes = Vec::new();
            let mut active_tasks = 0usize;
            if let Some(drive) = drive_state {
                for card in &drive.cards {
                    let target_stock = match card.craft_limit {
                        CraftLimit::Unlimited => 0,
                        CraftLimit::StockTarget(target) => target,
                        CraftLimit::ExactBatch(rem) => rem,
                    };
                    let active = drive.enabled && card.enabled;
                    for bp in &card.blueprints {
                        if active {
                            active_tasks += 1;
                        }
                        let current_stock = storage.network_count(
                            &storage_coords,
                            &bp.output.key,
                            MatchOption::Exact,
                        );
                        assembly_recipes.push(AssemblyRecipeSummary {
                            blueprint_name: bp.blueprint_id.clone(),
                            output: bp.output.key.clone(),
                            target_stock,
                            current_stock,
                            active,
                        });
                    }
                }
            }
            let snap = AssemblyDriveSnapshot {
                coord: coord.clone(),
                recipes: assembly_recipes,
                active_tasks,
                power_stored,
            };
            render_assembly_drive(&snap)
        }
        GuiKind::ItemFlowViewer { controller, page } => {
            let mut records = graph.flow_tracker.get_flows(controller);
            records.sort_by(|a, b| {
                let a_vol = a.total_in.saturating_add(a.total_out);
                let b_vol = b.total_in.saturating_add(b.total_out);
                b_vol
                    .cmp(&a_vol)
                    .then_with(|| a.key.item_id.cmp(&b.key.item_id))
            });
            let snap = ItemFlowSnapshot {
                controller: controller.clone(),
                records,
            };
            render_item_flow_viewer(&snap, *page)
        }
        GuiKind::ExpansionGuide { .. } => {
            let catalog = build_guide_catalog(zh);
            render_expansion_guide(kind, &catalog, is_op)
        }
    }
}

/// Executes any of the 22 [`GuiAction`] variants against `graph`, `storage`, `recipes`, and `gui_mgr`,
/// returning a [`GuiEffectBatch`] describing item transfers, UI updates, and dirty persistence records.
pub fn apply_gui_action(
    player_uuid: u128,
    action: GuiAction,
    graph: &mut NetworkGraph,
    storage: &mut StorageRegistry,
    recipes: &RecipeRegistry,
    gui_mgr: &mut GuiSessionManager,
    is_op: bool,
) -> GuiEffectBatch {
    let mut batch = GuiEffectBatch::default();

    match action {
        GuiAction::WithdrawItem {
            controller,
            key,
            amount,
            match_option,
        } => {
            let coords = collect_storage_access_for_controller(graph, &controller);
            let candidate_quantums: Vec<BlockCoord> = coords
                .iter()
                .filter(|(c, m)| {
                    m.allows_output()
                        && storage
                            .quantum_storages
                            .get(c)
                            .is_some_and(|q| q.amount > 0 && q.matches_item(&key, match_option))
                })
                .map(|(c, _)| c.clone())
                .collect();
            let candidate_drawers: Vec<BlockCoord> = coords
                .iter()
                .filter(|(c, m)| {
                    m.allows_output()
                        && storage
                            .drawers
                            .get(c)
                            .is_some_and(|d| d.count_of(&key, match_option) > 0)
                })
                .map(|(c, _)| c.clone())
                .collect();
            let mut candidate_cells = Vec::new();
            for (c, m) in &coords {
                if !m.allows_output() {
                    continue;
                }
                for cell_uuid in storage.drive_cell_uuids(c) {
                    if storage
                        .cells
                        .get(&cell_uuid)
                        .is_some_and(|cell| cell.count_of(&key, match_option) > 0)
                    {
                        candidate_cells.push(cell_uuid);
                    }
                }
            }

            let req = ItemRequest {
                key: key.clone(),
                amount: amount.max(0),
                match_option,
            };
            let withdrawn = storage.network_withdraw(&coords, &req);
            if withdrawn > 0 {
                graph
                    .flow_tracker
                    .record_out(&controller, key.clone(), withdrawn, 0);
                batch.give_items.push((key, withdrawn));
                batch.dirty_quantums.extend(candidate_quantums);
                batch.dirty_drawers.extend(candidate_drawers);
                batch.dirty_cells.extend(candidate_cells);
            }
            batch.reopen_kind = gui_mgr.get_session(player_uuid).map(|s| s.kind.clone());
        }
        GuiAction::DepositAll { controller } => {
            batch.deposit_all_to_controller = Some(controller);
            batch.reopen_kind = gui_mgr.get_session(player_uuid).map(|s| s.kind.clone());
        }
        GuiAction::CraftItem {
            controller,
            grid_slots,
            times,
        } => {
            let coords = collect_storage_access_for_controller(graph, &controller);
            let mut adapter = RuntimeCraftingAccess {
                controller: &controller,
                storage_coords: coords,
                graph,
                storage,
                dirty_quantums: HashSet::new(),
                dirty_drawers: HashSet::new(),
                dirty_cells: HashSet::new(),
            };
            let craft_times = i64::from(times.max(1));
            let crafted = craft_from_grid_with_registry(
                CraftType::CraftingTable,
                &grid_slots,
                &mut adapter,
                recipes,
                craft_times,
            )
            .or_else(|| {
                craft_from_grid_with_registry(
                    CraftType::EnhancedCraftingTable,
                    &grid_slots,
                    &mut adapter,
                    recipes,
                    craft_times,
                )
            })
            .or_else(|| {
                craft_from_grid_with_registry(
                    CraftType::ExpansionWorkbench,
                    &grid_slots,
                    &mut adapter,
                    recipes,
                    craft_times,
                )
            });

            if let Some(produced) = crafted {
                if produced.amount > 0 {
                    batch.give_items.push((produced.key, produced.amount));
                }
                batch.dirty_quantums.extend(adapter.dirty_quantums);
                batch.dirty_drawers.extend(adapter.dirty_drawers);
                batch.dirty_cells.extend(adapter.dirty_cells);
            }
            batch.reopen_kind = gui_mgr.get_session(player_uuid).map(|s| s.kind.clone());
        }
        GuiAction::ClearCraftingGrid => {
            if let Some(session) = gui_mgr.get_session_mut(player_uuid)
                && let GuiKind::NetworkCraftingGrid { grid_slots, .. } = &mut session.kind
            {
                *grid_slots = Default::default();
            }
            batch.reopen_kind = gui_mgr.get_session(player_uuid).map(|s| s.kind.clone());
        }
        GuiAction::ToggleQuantumLock { coord } => {
            if let Some(q) = storage.quantum_storages.get_mut(&coord) {
                q.set_locked(!q.locked);
                batch.dirty_quantums.push(coord.clone());
            }
            batch.reopen_kind = Some(GuiKind::QuantumStorage { coord });
        }
        GuiAction::ToggleQuantumVoid { coord } => {
            if let Some(q) = storage.quantum_storages.get_mut(&coord) {
                q.toggle_void_excess();
                batch.dirty_quantums.push(coord.clone());
            }
            batch.reopen_kind = Some(GuiKind::QuantumStorage { coord });
        }
        GuiAction::QuantumDeposit { coord, amount } => {
            if let Some(q) = storage.quantum_storages.get(&coord) {
                let req = if q.void_excess {
                    amount.max(0)
                } else {
                    amount.max(0).min(q.available_space())
                };
                if req > 0 {
                    if let Some(key) = q.item.clone() {
                        batch.consume_items.push((key.clone(), req));
                        batch.quantum_deposits.push((coord, key, req));
                        batch.dirty_quantums.push(coord);
                    } else if !q.locked {
                        batch.quantum_deposit_any.push((coord, req));
                        batch.dirty_quantums.push(coord);
                    }
                }
            }
            batch.reopen_kind = Some(GuiKind::QuantumStorage { coord });
        }
        GuiAction::QuantumWithdraw { coord, amount } => {
            if let Some(q) = storage.quantum_storages.get_mut(&coord)
                && let Some(key) = q.item.clone()
            {
                let taken = q.withdraw(&ItemRequest::new(key.clone(), amount.max(0)));
                if taken > 0 {
                    batch.give_items.push((key, taken));
                    batch.dirty_quantums.push(coord.clone());
                }
            }
            batch.reopen_kind = Some(GuiKind::QuantumStorage { coord });
        }
        GuiAction::ToggleDrawerLock { coord } => {
            if let Some(d) = storage.drawers.get_mut(&coord) {
                d.set_locked(!d.locked);
                batch.dirty_drawers.push(coord.clone());
            }
            let page = current_drawer_page(gui_mgr, player_uuid, &coord);
            batch.reopen_kind = Some(GuiKind::NetworksDrawer { coord, page });
        }
        GuiAction::ToggleDrawerVoid { coord } => {
            if let Some(d) = storage.drawers.get_mut(&coord) {
                d.void_excess = !d.void_excess;
                batch.dirty_drawers.push(coord.clone());
            }
            let page = current_drawer_page(gui_mgr, player_uuid, &coord);
            batch.reopen_kind = Some(GuiKind::NetworksDrawer { coord, page });
        }
        GuiAction::DrawerWithdraw {
            coord,
            slot_index,
            amount,
        } => {
            if let Some(d) = storage.drawers.get_mut(&coord) {
                if let Some(slot) = d.slots.get(slot_index) {
                    let key = slot.key.clone();
                    let taken = d.withdraw(&ItemRequest::new(key.clone(), amount.max(0)));
                    if taken > 0 {
                        batch.give_items.push((key, taken));
                        batch.dirty_drawers.push(coord.clone());
                    }
                }
            } else if let Some(sc) = storage.simple_chests.get_mut(&coord)
                && let Some(Some(slot)) = sc.slots.get(slot_index)
            {
                let key = slot.key.clone();
                let taken = sc.withdraw(&ItemRequest::new(key.clone(), amount.max(0)));
                if taken > 0 {
                    batch.give_items.push((key, taken));
                    batch.dirty_drawers.push(coord.clone());
                }
            }
            let page = current_drawer_page(gui_mgr, player_uuid, &coord);
            batch.reopen_kind = Some(GuiKind::NetworksDrawer { coord, page });
        }
        GuiAction::OpenCellBrowser { cell_uuid } => {
            let drive_coord = gui_mgr.get_session(player_uuid).and_then(|s| match &s.kind {
                GuiKind::CellBrowser { drive_coord, .. } => *drive_coord,
                GuiKind::CellDrive { coord } | GuiKind::EnderDrive { coord } => Some(*coord),
                _ => None,
            });
            let kind = GuiKind::CellBrowser {
                cell_uuid,
                drive_coord,
                page: 0,
                filter: None,
            };
            gui_mgr.open_session(player_uuid, kind.clone());
            batch.reopen_kind = Some(kind);
        }
        GuiAction::CellWithdraw {
            cell_uuid,
            key,
            amount,
        } => {
            if let Some(cell) = storage.cells.get_mut(&cell_uuid) {
                let taken = cell.withdraw(&ItemRequest::new(key.clone(), amount.max(0)));
                if taken > 0 {
                    storage.mark_cell_dirty(&cell_uuid);
                    batch.give_items.push((key, taken));
                    batch.dirty_cells.push(cell_uuid);
                }
            }
            batch.reopen_kind = gui_mgr.get_session(player_uuid).map(|s| s.kind.clone());
        }
        GuiAction::CycleCargoFacing { coord } => {
            if let Some(m) = graph.get_machine_mut(&coord) {
                m.facing = m.facing.cycle();
                batch.dirty_blocks.push(coord.clone());
            }
            batch.reopen_kind = Some(GuiKind::CargoMachine { coord });
        }
        GuiAction::ToggleCargoFilterMode { coord } => {
            if let Some(m) = graph.get_machine_mut(&coord) {
                m.filter_mode = m.filter_mode.toggle();
                batch.dirty_blocks.push(coord.clone());
            }
            batch.reopen_kind = Some(GuiKind::CargoMachine { coord });
        }
        GuiAction::CycleCargoMatchOption { coord } => {
            if let Some(m) = graph.get_machine_mut(&coord) {
                m.match_option = m.match_option.cycle();
                batch.dirty_blocks.push(coord.clone());
            }
            batch.reopen_kind = Some(GuiKind::CargoMachine { coord });
        }
        GuiAction::CycleCargoDirection { coord } => {
            if let Some(m) = graph.get_machine_mut(&coord) {
                m.transport_mode = cycle_transfer_direction(m.transport_mode);
                batch.dirty_blocks.push(coord.clone());
            }
            batch.reopen_kind = Some(GuiKind::CargoMachine { coord });
        }
        GuiAction::EncodeBlueprint { coord } => {
            if let Some(machine) = graph.get_machine(&coord).cloned() {
                let mut grid: [Option<ItemKey>; 9] = Default::default();
                for (i, slot) in machine.template_items.iter().take(9).enumerate() {
                    grid[i] = slot.clone();
                }
                let craft_type = machine
                    .extra
                    .get("craft_type")
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .unwrap_or(CraftType::CraftingTable);
                if let Ok(bp) = encode_blueprint(craft_type, &grid, recipes) {
                    if let Some(m_mut) = graph.get_machine_mut(&coord) {
                        if let Ok(val) = serde_json::to_value(&bp) {
                            if !m_mut.extra.is_object() {
                                m_mut.extra = serde_json::json!({});
                            }
                            if let Some(obj) = m_mut.extra.as_object_mut() {
                                obj.insert("encoded_blueprint".to_string(), val);
                            }
                        }
                        batch.dirty_blocks.push(coord.clone());
                    }
                    let bp_item = ItemKey::custom(
                        "minecraft:filled_map",
                        "NTW_CRAFTING_BLUEPRINT",
                        Some(format!("Blueprint: {}", bp.output.key.searchable_name())),
                    )
                    .with_lore(vec![
                        format!("Recipe: {}", bp.blueprint_id),
                        format!("Output: {} x{}", bp.output.key.searchable_name(), bp.output.amount),
                    ]);
                    batch.give_items.push((bp_item, 1));
                }
            }
            batch.reopen_kind = Some(GuiKind::BlueprintEncoder { coord });
        }
        GuiAction::PromptChatInput {
            input: _,
            prompt_key,
        } => {
            batch.close_menu = true;
            batch.chat_prompt_key = Some(prompt_key);
        }
        GuiAction::GiveGuideItem { item_id, amount } => {
            if is_op && let Some(def) = find_item(&item_id) {
                batch
                    .give_items
                    .push((to_item_key(def, false), i64::from(amount.max(1))));
            }
            batch.reopen_kind = gui_mgr.get_session(player_uuid).map(|s| s.kind.clone());
        }
        GuiAction::RefreshView => {
            batch.reopen_kind = gui_mgr.get_session(player_uuid).map(|s| s.kind.clone());
        }
        GuiAction::CloseMenu => {
            gui_mgr.close_session(player_uuid);
            batch.close_menu = true;
        }
        GuiAction::NoOp => {}
    }

    batch
}

/// Intercepts player chat when a [`PendingChatInput`] prompt is active in `gui_mgr`.
/// Applies filter updates, Quantum Storage custom limits, or EnderDrive channel rebindings,
/// returning `(gui_to_reopen, feedback_i18n_key, dirty_coords)`.
pub fn handle_player_chat_input(
    player_uuid: u128,
    raw_text: &str,
    graph: &mut NetworkGraph,
    storage: &mut StorageRegistry,
    gui_mgr: &mut GuiSessionManager,
) -> Option<(GuiKind, &'static str, Vec<BlockCoord>)> {
    if !gui_mgr.has_pending_input(player_uuid) {
        return None;
    }

    let result = gui_mgr.handle_chat_input(player_uuid, raw_text)?;
    let mut dirty = Vec::new();

    match result {
        ChatInputResult::UpdatedFilter { gui, i18n_key, .. } => Some((gui, i18n_key, dirty)),
        ChatInputResult::UpdatedCustomAmount {
            gui,
            amount,
            i18n_key,
        } => {
            if let GuiKind::QuantumStorage { ref coord } = gui {
                if let Some(q) = storage.quantum_storages.get_mut(coord) {
                    if q.set_custom_limit(amount) {
                        dirty.push(coord.clone());
                    } else {
                        return Some((gui, "networks.error.invalid_amount", dirty));
                    }
                }
            }
            Some((gui, i18n_key, dirty))
        }
        ChatInputResult::UpdatedChannelName {
            coord,
            gui,
            channel,
            i18n_key,
        } => {
            storage
                .ender_drives
                .entry(coord.clone())
                .or_default()
                .bind_channel(channel.clone());
            storage
                .ender_channels
                .entry(channel.clone())
                .or_insert_with(|| EnderChannelState::new(channel.clone()));
            if let Some(m) = graph.get_machine_mut(&coord) {
                if !m.extra.is_object() {
                    m.extra = serde_json::json!({});
                }
                if let Some(obj) = m.extra.as_object_mut() {
                    obj.insert(
                        "channel_id".to_string(),
                        serde_json::Value::String(channel),
                    );
                }
            }
            dirty.push(coord);
            Some((gui, i18n_key, dirty))
        }
        ChatInputResult::InvalidInput { gui, i18n_key } => Some((gui, i18n_key, dirty)),
    }
}

/// Picks the first non-empty, deposit-able item from `inventory_items` and binds/deposits
/// up to `max_amount` into an empty (or matching) `QuantumStorageState` at `coord`.
/// Returns `Some((key, accepted))` if an item was deposited.
pub fn deposit_first_inventory_item_to_quantum(
    coord: BlockCoord,
    max_amount: i64,
    inventory_items: &[(ItemKey, i64)],
    storage: &mut StorageRegistry,
    ban_quantum_in_quantum: bool,
) -> Option<(ItemKey, i64)> {
    if max_amount <= 0 {
        return None;
    }
    let q = storage.quantum_storages.get_mut(&coord)?;
    let chosen = inventory_items.iter().find(|(key, amt)| {
        *amt > 0
            && !(ban_quantum_in_quantum && super::storage::is_quantum_storage_item(key))
            && match &q.item {
                Some(existing) => existing.matches(key, MatchOption::Exact),
                None => !q.locked,
            }
    })?;
    let key = chosen.0.clone();
    let total_available: i64 = inventory_items
        .iter()
        .filter(|(k, amt)| *amt > 0 && k.matches(&key, MatchOption::Exact))
        .fold(0i64, |acc, (_, amt)| acc.saturating_add(*amt));
    let to_deposit = total_available.min(max_amount);
    if to_deposit <= 0 {
        return None;
    }
    let accepted = q.deposit(&key, to_deposit, MatchOption::Exact, ban_quantum_in_quantum);
    if accepted > 0 {
        storage.mark_quantum_dirty(coord);
        Some((key, accepted))
    } else {
        None
    }
}

/// Collects all connected storage coordinates and their [`AccessMode`] for a discovered [`NetworkRoot`],
/// including directly adjacent storage blocks and respecting each machine's `access_mode`.
pub fn collect_storage_access(
    graph: &NetworkGraph,
    root: &NetworkRoot,
) -> Vec<(BlockCoord, AccessMode)> {
    super::tick_engine::collect_storage_access(graph, root)
}

/// Builds a full localized [`GuideCatalog`] from the static `items` registry.
pub fn build_guide_catalog(zh: bool) -> GuideCatalog {
    let categories_meta: &[(ItemCategory, &str, &str)] = &[
        (ItemCategory::Materials, "materials", "minecraft:amethyst_shard"),
        (ItemCategory::CoreNetwork, "core", "minecraft:lodestone"),
        (ItemCategory::Bridges, "bridges", "minecraft:white_stained_glass"),
        (ItemCategory::Grids, "grids", "minecraft:crafting_table"),
        (ItemCategory::Storage, "storage", "minecraft:barrel"),
        (ItemCategory::Drawers, "drawers", "minecraft:chiseled_bookshelf"),
        (ItemCategory::CellNet, "cellnet", "minecraft:ender_chest"),
        (ItemCategory::Transport, "transport", "minecraft:hopper"),
        (ItemCategory::Chain, "chain", "minecraft:chain"),
        (ItemCategory::Power, "power", "minecraft:lightning_rod"),
        (ItemCategory::Wireless, "wireless", "minecraft:ender_eye"),
        (ItemCategory::Automation, "automation", "minecraft:dispenser"),
        (ItemCategory::Assembly, "assembly", "minecraft:crafter"),
        (ItemCategory::Management, "management", "minecraft:comparator"),
        (ItemCategory::Workbenches, "workbenches", "minecraft:smithing_table"),
        (ItemCategory::Tools, "tools", "minecraft:blaze_rod"),
    ];

    let mut categories = Vec::new();
    for &(cat, id, icon) in categories_meta {
        let entries: Vec<GuideRecipeEntry> = items_by_category(cat)
            .into_iter()
            .map(|def| {
                let recipe_opt = recipes_for_output(def.id).into_iter().next();
                let mut recipe = [None, None, None, None, None, None, None, None, None];
                let craft_type = recipe_opt
                    .map(|r| r.craft_type)
                    .unwrap_or(CraftType::ExpansionWorkbench);
                if let Some(r) = recipe_opt {
                    for (i, ing) in r.ingredients.iter().enumerate() {
                        if !ing.is_empty() {
                            recipe[i] = Some((*ing).to_string());
                        }
                    }
                }
                GuideRecipeEntry {
                    item_id: def.id.to_string(),
                    display_name: if zh { def.name_zh } else { def.name_en }.to_string(),
                    icon_material: def.vanilla_item.to_string(),
                    craft_type,
                    description: (if zh { def.lore_zh } else { def.lore_en })
                        .iter()
                        .map(|s| (*s).to_string())
                        .collect(),
                    recipe,
                }
            })
            .collect();
        if !entries.is_empty() {
            categories.push(GuideCategory {
                id: id.to_string(),
                display_name: if zh {
                    cat.display_name_zh()
                } else {
                    cat.display_name_en()
                }
                .to_string(),
                icon_material: icon.to_string(),
                entries,
            });
        }
    }

    if categories.is_empty() {
        GuideCatalog::default()
    } else {
        GuideCatalog { categories }
    }
}

// ---------------------------------------------------------------------------
// Internal Helpers
// ---------------------------------------------------------------------------

fn collect_storage_access_for_controller(
    graph: &mut NetworkGraph,
    controller: &BlockCoord,
) -> Vec<(BlockCoord, AccessMode)> {
    let root = graph.get_or_discover_root(controller).cloned();
    root.as_ref()
        .map(|r| collect_storage_access(graph, r))
        .unwrap_or_default()
}

fn build_grid_snapshot(
    graph: &mut NetworkGraph,
    storage: &StorageRegistry,
    controller: &BlockCoord,
) -> GridSnapshot {
    let (power_stored, power_capacity) = graph.aggregate_network_power(controller);
    let coords = collect_storage_access_for_controller(graph, controller);
    let items = storage.network_all_items(&coords);
    GridSnapshot {
        items,
        power_stored,
        power_capacity,
    }
}

fn node_network_power(graph: &mut NetworkGraph, coord: &BlockCoord) -> i64 {
    if let Some(ctrl) = graph.controller_for_node(coord).cloned() {
        graph.aggregate_network_power(&ctrl).0
    } else {
        graph
            .get_machine(coord)
            .map(|m| m.power_stored)
            .unwrap_or(0)
    }
}

fn build_cell_slot_summaries(
    storage: &StorageRegistry,
    cell_uuids: &[String],
    zh: bool,
) -> Vec<Option<CellSlotSummary>> {
    cell_uuids
        .iter()
        .map(|uuid| {
            storage.cells.get(uuid).map(|cell| {
                let short_id = &cell.cell_uuid[..cell.cell_uuid.len().min(8)];
                let display_name = if zh {
                    format!("{} 存储元件 ({})", cell.tier.label(), short_id)
                } else {
                    format!("{} Cell ({})", cell.tier.label(), short_id)
                };
                let material = find_item(cell.tier.item_id())
                    .map(|d| d.vanilla_item)
                    .unwrap_or("minecraft:quartz")
                    .to_string();
                CellSlotSummary {
                    cell_uuid: cell.cell_uuid.clone(),
                    display_name,
                    material,
                    used_types: cell.items.len(),
                    max_types: cell.max_types,
                    used_bytes: cell.total_stored(),
                    max_bytes: cell.max_total_amount,
                }
            })
        })
        .collect()
}

fn infer_quantum_tier(limit: i64) -> u8 {
    for (idx, &cap) in QUANTUM_TIER_LIMITS.iter().enumerate() {
        if limit <= cap {
            return idx as u8;
        }
    }
    (QUANTUM_TIER_LIMITS.len() - 1) as u8
}

fn find_crafting_grid_recipe<'a>(
    recipes: &'a RecipeRegistry,
    grid_slots: &[Option<ItemKey>; 9],
) -> Option<&'a super::crafting::CraftingRecipe> {
    recipes
        .find_match(CraftType::CraftingTable, grid_slots)
        .or_else(|| recipes.find_match(CraftType::EnhancedCraftingTable, grid_slots))
        .or_else(|| recipes.find_match(CraftType::ExpansionWorkbench, grid_slots))
}

fn current_drawer_page(
    gui_mgr: &GuiSessionManager,
    player_uuid: u128,
    coord: &BlockCoord,
) -> usize {
    match gui_mgr.get_session(player_uuid).map(|s| &s.kind) {
        Some(GuiKind::NetworksDrawer {
            coord: c,
            page,
        }) if c == coord => *page,
        _ => 0,
    }
}

fn cycle_transfer_direction(dir: TransferDirection) -> TransferDirection {
    match dir {
        TransferDirection::Push => TransferDirection::Grab,
        TransferDirection::Grab => TransferDirection::Both,
        TransferDirection::Both => TransferDirection::Push,
    }
}

struct RuntimeCraftingAccess<'a> {
    controller: &'a BlockCoord,
    storage_coords: Vec<(BlockCoord, AccessMode)>,
    graph: &'a mut NetworkGraph,
    storage: &'a mut StorageRegistry,
    dirty_quantums: HashSet<BlockCoord>,
    dirty_drawers: HashSet<BlockCoord>,
    dirty_cells: HashSet<String>,
}

impl<'a> CraftingNetworkAccess for RuntimeCraftingAccess<'a> {
    fn count_item(&self, key: &ItemKey) -> i64 {
        self.storage
            .network_count(&self.storage_coords, key, MatchOption::Exact)
    }

    fn withdraw_item(&mut self, key: &ItemKey, amount: i64) -> i64 {
        let req = ItemRequest::new(key.clone(), amount);
        for (coord, mode) in &self.storage_coords {
            if !mode.allows_output() {
                continue;
            }
            if self
                .storage
                .quantum_storages
                .get(coord)
                .is_some_and(|q| q.amount > 0 && q.matches_item(key, MatchOption::Exact))
            {
                self.dirty_quantums.insert(coord.clone());
            }
            if self
                .storage
                .drawers
                .get(coord)
                .is_some_and(|d| d.count_of(key, MatchOption::Exact) > 0)
            {
                self.dirty_drawers.insert(coord.clone());
            }
            for cell_uuid in self.storage.drive_cell_uuids(coord) {
                if self
                    .storage
                    .cells
                    .get(&cell_uuid)
                    .is_some_and(|c| c.count_of(key, MatchOption::Exact) > 0)
                {
                    self.dirty_cells.insert(cell_uuid);
                }
            }
        }
        let taken = self.storage.network_withdraw(&self.storage_coords, &req);
        if taken > 0 {
            self.graph
                .flow_tracker
                .record_out(self.controller, key.clone(), taken, 0);
        }
        taken
    }

    fn deposit_item(&mut self, stack: StoredItemStack) -> i64 {
        let deposited =
            self.storage
                .network_deposit(&self.storage_coords, &stack.key, stack.amount, false);
        if deposited > 0 {
            self.graph
                .flow_tracker
                .record_in(self.controller, stack.key, deposited, 0);
            for (coord, mode) in &self.storage_coords {
                if !mode.allows_input() {
                    continue;
                }
                if self.storage.quantum_storages.contains_key(coord) {
                    self.dirty_quantums.insert(coord.clone());
                }
                if self.storage.drawers.contains_key(coord) {
                    self.dirty_drawers.insert(coord.clone());
                }
                for cell_uuid in self.storage.drive_cell_uuids(coord) {
                    self.dirty_cells.insert(cell_uuid);
                }
            }
        }
        deposited
    }

    fn consume_power(&mut self, amount: i64) -> bool {
        self.graph.consume_network_power(self.controller, amount)
    }
}

// ---------------------------------------------------------------------------
// Unit Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::crafting::{AssemblyCardData, AssemblyDriveState, CraftLimit};
    use super::super::gui::{ClickType, PendingChatInput};
    use super::super::storage::{CellDriveState, CellState, CellTier, EnderDriveState};
    use super::super::types::{Facing, FilterMode};

    fn coord(x: i32, y: i32, z: i32) -> BlockCoord {
        BlockCoord::new("minecraft:overworld", x, y, z)
    }

    /// Sets up a connected network with controller, power node, monitor + quantum storage,
    /// drawer, cell drive + cell, ender drive + channel, cargo pusher, auto crafter,
    /// blueprint encoder, assembly drive, and flow viewer.
    fn build_fixture() -> (NetworkGraph, StorageRegistry, RecipeRegistry, NetworksConfig) {
        let mut graph = NetworkGraph::new();
        let mut storage = StorageRegistry::new();
        let recipes = RecipeRegistry::with_vanilla_defaults();
        let cfg = NetworksConfig::default();

        // Controller at (0, 64, 0)
        graph.place_machine(NetworkMachineData::new(
            coord(0, 64, 0),
            "NTW_CONTROLLER",
            NodeType::Controller,
        ));

        // PowerNode at (1, 64, 0)
        let mut power = NetworkMachineData::new(
            coord(1, 64, 0),
            "NTW_POWER_NODE_1",
            NodeType::PowerNode,
        );
        power.power_stored = 50_000;
        power.power_capacity = 100_000;
        graph.place_machine(power);

        // StorageMonitor at (0, 64, 1) facing South -> QuantumStorage at (0, 64, 2)
        let mut mon = NetworkMachineData::new(
            coord(0, 64, 1),
            "NTW_MONITOR",
            NodeType::StorageMonitor,
        );
        mon.facing = Facing::South;
        graph.place_machine(mon);

        graph.place_machine(NetworkMachineData::new(
            coord(0, 64, 2),
            "NTW_QUANTUM_STORAGE_ADVANCED",
            NodeType::QuantumStorage,
        ));
        let mut qs = QuantumStorageState::advanced(10_000);
        qs.deposit(&ItemKey::vanilla("minecraft:oak_log"), 64, MatchOption::Exact, false);
        storage.quantum_storages.insert(coord(0, 64, 2), qs);

        // Drawer at (2, 64, 0)
        graph.place_machine(NetworkMachineData::new(
            coord(2, 64, 0),
            "NTW_EXPANSION_DRAWER_2",
            NodeType::NetworksDrawer,
        ));
        let mut drawer = DrawerState::new(StorageUnitType::Mini);
        drawer.deposit(&ItemKey::vanilla("minecraft:diamond"), 128, MatchOption::Exact);
        storage.drawers.insert(coord(2, 64, 0), drawer);

        // CellDrive at (-1, 64, 0) with cell "cell-alpha"
        graph.place_machine(NetworkMachineData::new(
            coord(-1, 64, 0),
            "NTW_EXPANSION_CELL_DRIVE",
            NodeType::CellDrive,
        ));
        let mut cell = CellState::new("cell-alpha", CellTier::T4);
        cell.upgrade_max_types(8, 64);
        cell.deposit(&ItemKey::vanilla("minecraft:iron_ingot"), 256, MatchOption::Exact);
        storage.cells.insert("cell-alpha".to_string(), cell);
        let mut drive = CellDriveState::new(None);
        drive.insert_cell("cell-alpha");
        storage.cell_drives.insert(coord(-1, 64, 0), drive);

        // EnderDrive at (0, 64, -1) bound to channel "alpha"
        graph.place_machine(NetworkMachineData::new(
            coord(0, 64, -1),
            "NTW_EXPANSION_ENDER_DRIVE",
            NodeType::EnderDrive,
        ));
        let mut ch = EnderChannelState::new("alpha");
        ch.insert_cell("cell-alpha");
        storage.ender_channels.insert("alpha".to_string(), ch);
        storage.ender_drives.insert(
            coord(0, 64, -1),
            EnderDriveState::new(Some("alpha".to_string()), None),
        );

        // Cargo Pusher at (0, 65, 0)
        graph.place_machine(NetworkMachineData::new(
            coord(0, 65, 0),
            "NTW_PUSHER",
            NodeType::Pusher,
        ));

        // AutoCrafter at (1, 65, 0)
        graph.place_machine(NetworkMachineData::new(
            coord(1, 65, 0),
            "NTW_AUTO_CRAFTER",
            NodeType::Crafter,
        ));

        // BlueprintEncoder at (-1, 65, 0) with oak_log -> oak_planks recipe in template_items
        let mut enc = NetworkMachineData::new(
            coord(-1, 65, 0),
            "NTW_BLUEPRINT_ENCODER",
            NodeType::Encoder,
        );
        enc.template_items = vec![Some(ItemKey::vanilla("minecraft:oak_log"))];
        graph.place_machine(enc);

        // AssemblyDrive at (0, 66, 0)
        let mut asm_machine = NetworkMachineData::new(
            coord(0, 66, 0),
            "NTW_EXPANSION_ASSEMBLY_DRIVE",
            NodeType::AssemblyDrive,
        );
        let bp = encode_blueprint(
            CraftType::CraftingTable,
            &[
                Some(ItemKey::vanilla("minecraft:oak_log")),
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
            ],
            &recipes,
        )
        .unwrap();
        let mut card = AssemblyCardData::new("card-1", CraftLimit::StockTarget(500));
        card.add_blueprint(bp).unwrap();
        let mut asm_state = AssemblyDriveState::new("drive-1");
        asm_state.install_card(card);
        asm_machine.extra = serde_json::json!({
            "assembly_drive": asm_state,
        });
        graph.place_machine(asm_machine);

        // FlowViewer at (0, 63, 0)
        graph.place_machine(NetworkMachineData::new(
            coord(0, 63, 0),
            "NTW_EXPANSION_FLOW_VIEWER",
            NodeType::FlowViewer,
        ));
        graph.flow_tracker.record_in(
            &coord(0, 64, 0),
            ItemKey::vanilla("minecraft:diamond"),
            50,
            1000,
        );

        // Discover topology so reverse controller index is populated
        let _ = graph.get_or_discover_root(&coord(0, 64, 0));

        (graph, storage, recipes, cfg)
    }

    #[test]
    fn gui_kind_for_machine_maps_all_node_types() {
        let (graph, _, _, _) = build_fixture();
        let ctrl = coord(0, 64, 0);

        let grid_m = NetworkMachineData::new(coord(0, 65, 1), "NTW_GRID", NodeType::Grid);
        assert!(matches!(
            gui_kind_for_machine(&graph, &grid_m),
            Some(GuiKind::NetworkGrid { .. })
        ));

        let craft_grid_m =
            NetworkMachineData::new(coord(0, 65, 2), "NTW_CRAFTING_GRID", NodeType::Grid);
        assert!(matches!(
            gui_kind_for_machine(&graph, &craft_grid_m),
            Some(GuiKind::NetworkCraftingGrid { .. })
        ));

        let qs_m = graph.get_machine(&coord(0, 64, 2)).unwrap();
        assert_eq!(
            gui_kind_for_machine(&graph, qs_m),
            Some(GuiKind::QuantumStorage {
                coord: coord(0, 64, 2)
            })
        );

        let drawer_m = graph.get_machine(&coord(2, 64, 0)).unwrap();
        assert_eq!(
            gui_kind_for_machine(&graph, drawer_m),
            Some(GuiKind::NetworksDrawer {
                coord: coord(2, 64, 0),
                page: 0
            })
        );

        let cell_drive_m = graph.get_machine(&coord(-1, 64, 0)).unwrap();
        assert_eq!(
            gui_kind_for_machine(&graph, cell_drive_m),
            Some(GuiKind::CellDrive {
                coord: coord(-1, 64, 0)
            })
        );

        let ender_drive_m = graph.get_machine(&coord(0, 64, -1)).unwrap();
        assert_eq!(
            gui_kind_for_machine(&graph, ender_drive_m),
            Some(GuiKind::EnderDrive {
                coord: coord(0, 64, -1)
            })
        );

        let pusher_m = graph.get_machine(&coord(0, 65, 0)).unwrap();
        assert_eq!(
            gui_kind_for_machine(&graph, pusher_m),
            Some(GuiKind::CargoMachine {
                coord: coord(0, 65, 0)
            })
        );

        let crafter_m = graph.get_machine(&coord(1, 65, 0)).unwrap();
        assert_eq!(
            gui_kind_for_machine(&graph, crafter_m),
            Some(GuiKind::AutoCrafter {
                coord: coord(1, 65, 0)
            })
        );

        let enc_m = graph.get_machine(&coord(-1, 65, 0)).unwrap();
        assert_eq!(
            gui_kind_for_machine(&graph, enc_m),
            Some(GuiKind::BlueprintEncoder {
                coord: coord(-1, 65, 0)
            })
        );

        let asm_m = graph.get_machine(&coord(0, 66, 0)).unwrap();
        assert_eq!(
            gui_kind_for_machine(&graph, asm_m),
            Some(GuiKind::AssemblyDrive {
                coord: coord(0, 66, 0)
            })
        );

        let flow_m = graph.get_machine(&coord(0, 63, 0)).unwrap();
        assert_eq!(
            gui_kind_for_machine(&graph, flow_m),
            Some(GuiKind::ItemFlowViewer {
                controller: ctrl,
                page: 0
            })
        );

        // Workbenches return None (delegated to workbench_gui)
        for nt in [
            NodeType::ExpansionWorkbench,
            NodeType::QuantumWorkbench,
            NodeType::StorageUnitUpgradeTable,
        ] {
            let wb = NetworkMachineData::new(coord(9, 64, 9), "NTW_WORKBENCH", nt);
            assert_eq!(gui_kind_for_machine(&graph, &wb), None);
        }

        // Other nodes open ExpansionGuide focused on their recipe
        let bridge = NetworkMachineData::new(coord(5, 64, 5), "NTW_BRIDGE", NodeType::Bridge);
        assert_eq!(
            gui_kind_for_machine(&graph, &bridge),
            Some(GuiKind::ExpansionGuide {
                category_index: 0,
                page: 0,
                viewing_recipe_for: Some("NTW_BRIDGE".to_string()),
            })
        );
    }

    #[test]
    fn render_all_13_gui_kinds_with_live_snapshots() {
        let (mut graph, storage, recipes, cfg) = build_fixture();
        let ctrl = coord(0, 64, 0);

        let mut crafting_slots: [Option<ItemKey>; 9] = Default::default();
        crafting_slots[0] = Some(ItemKey::vanilla("minecraft:oak_log"));

        let all_kinds: Vec<(GuiKind, u8)> = vec![
            (
                GuiKind::NetworkGrid {
                    controller: ctrl.clone(),
                    page: 0,
                    sort: SortOrder::AmountDesc,
                    filter: None,
                    custom_amount: 64,
                    is_new_style: true,
                },
                6,
            ),
            (
                GuiKind::NetworkCraftingGrid {
                    controller: ctrl.clone(),
                    page: 0,
                    sort: SortOrder::AmountDesc,
                    filter: None,
                    grid_slots: crafting_slots,
                    smart_mode: true,
                },
                6,
            ),
            (
                GuiKind::QuantumStorage {
                    coord: coord(0, 64, 2),
                },
                3,
            ),
            (
                GuiKind::NetworksDrawer {
                    coord: coord(2, 64, 0),
                    page: 0,
                },
                6,
            ),
            (
                GuiKind::CellDrive {
                    coord: coord(-1, 64, 0),
                },
                3,
            ),
            (
                GuiKind::EnderDrive {
                    coord: coord(0, 64, -1),
                },
                3,
            ),
            (
                GuiKind::CellBrowser {
                    cell_uuid: "cell-alpha".to_string(),
                    drive_coord: None,
                    page: 0,
                    filter: None,
                },
                6,
            ),
            (
                GuiKind::CargoMachine {
                    coord: coord(0, 65, 0),
                },
                6,
            ),
            (
                GuiKind::AutoCrafter {
                    coord: coord(1, 65, 0),
                },
                3,
            ),
            (
                GuiKind::BlueprintEncoder {
                    coord: coord(-1, 65, 0),
                },
                6,
            ),
            (
                GuiKind::AssemblyDrive {
                    coord: coord(0, 66, 0),
                },
                6,
            ),
            (
                GuiKind::ItemFlowViewer {
                    controller: ctrl,
                    page: 0,
                },
                6,
            ),
            (
                GuiKind::ExpansionGuide {
                    category_index: 0,
                    page: 0,
                    viewing_recipe_for: Some("NTW_CONTROLLER".to_string()),
                },
                6,
            ),
        ];

        assert_eq!(all_kinds.len(), 13);
        for (kind, expected_rows) in &all_kinds {
            let view = GuiRuntimeBridge::render_gui_kind(
                kind, &mut graph, &storage, &recipes, &cfg, true, true,
            );
            assert_eq!(view.rows, *expected_rows, "row mismatch for {kind:?}");
            assert_eq!(view.slot_count(), usize::from(*expected_rows) * 9);
        }

        // Verify live data populated into CraftingGrid output (slot 26 = oak_planks)
        let craft_view = render_gui_kind(
            &all_kinds[1].0,
            &mut graph,
            &storage,
            &recipes,
            &cfg,
            true,
            false,
        );
        assert_eq!(
            craft_view.slots[26].as_ref().unwrap().material,
            "minecraft:oak_planks"
        );

        // Verify live data populated into BlueprintEncoder output (slot 25 = oak_planks)
        let enc_view = render_gui_kind(
            &all_kinds[9].0,
            &mut graph,
            &storage,
            &recipes,
            &cfg,
            true,
            false,
        );
        assert_eq!(
            enc_view.slots[25].as_ref().unwrap().material,
            "minecraft:oak_planks"
        );

        // Verify live data populated into AssemblyDrive (slot 0 = oak_planks recipe)
        let asm_view = render_gui_kind(
            &all_kinds[10].0,
            &mut graph,
            &storage,
            &recipes,
            &cfg,
            true,
            false,
        );
        assert_eq!(
            asm_view.slots[0].as_ref().unwrap().material,
            "minecraft:oak_planks"
        );
    }

    #[test]
    fn apply_gui_actions_mutates_state_and_emits_effects() {
        let (mut graph, mut storage, recipes, _cfg) = build_fixture();
        let mut gui_mgr = GuiSessionManager::new();
        let player = 0x1234_5678u128;
        let ctrl = coord(0, 64, 0);

        // 1. WithdrawItem from network (oak_log from quantum storage)
        gui_mgr.open_session(
            player,
            GuiKind::NetworkGrid {
                controller: ctrl.clone(),
                page: 0,
                sort: SortOrder::AmountDesc,
                filter: None,
                custom_amount: 16,
                is_new_style: true,
            },
        );
        let eff = apply_gui_action(
            player,
            GuiAction::WithdrawItem {
                controller: ctrl.clone(),
                key: ItemKey::vanilla("minecraft:oak_log"),
                amount: 10,
                match_option: MatchOption::Exact,
            },
            &mut graph,
            &mut storage,
            &recipes,
            &mut gui_mgr,
            false,
        );
        assert_eq!(eff.give_items, vec![(ItemKey::vanilla("minecraft:oak_log"), 10)]);
        assert!(eff.dirty_quantums.contains(&coord(0, 64, 2)));
        assert_eq!(storage.quantum_storages[&coord(0, 64, 2)].amount, 54);

        // 2. CraftItem (2x oak_log -> 8x oak_planks)
        let mut slots: [Option<ItemKey>; 9] = Default::default();
        slots[0] = Some(ItemKey::vanilla("minecraft:oak_log"));
        let craft_eff = apply_gui_action(
            player,
            GuiAction::CraftItem {
                controller: ctrl.clone(),
                grid_slots: slots,
                times: 2,
            },
            &mut graph,
            &mut storage,
            &recipes,
            &mut gui_mgr,
            false,
        );
        assert_eq!(
            craft_eff.give_items,
            vec![(ItemKey::vanilla("minecraft:oak_planks"), 8)]
        );
        assert_eq!(storage.quantum_storages[&coord(0, 64, 2)].amount, 52);

        // 3. QuantumStorage toggles & withdraw
        let qlock = apply_gui_action(
            player,
            GuiAction::ToggleQuantumLock {
                coord: coord(0, 64, 2),
            },
            &mut graph,
            &mut storage,
            &recipes,
            &mut gui_mgr,
            false,
        );
        assert!(storage.quantum_storages[&coord(0, 64, 2)].locked);
        assert!(qlock.dirty_quantums.contains(&coord(0, 64, 2)));

        let qvoid = apply_gui_action(
            player,
            GuiAction::ToggleQuantumVoid {
                coord: coord(0, 64, 2),
            },
            &mut graph,
            &mut storage,
            &recipes,
            &mut gui_mgr,
            false,
        );
        assert!(storage.quantum_storages[&coord(0, 64, 2)].void_excess);
        assert!(qvoid.dirty_quantums.contains(&coord(0, 64, 2)));

        let qw = apply_gui_action(
            player,
            GuiAction::QuantumWithdraw {
                coord: coord(0, 64, 2),
                amount: 12,
            },
            &mut graph,
            &mut storage,
            &recipes,
            &mut gui_mgr,
            false,
        );
        assert_eq!(qw.give_items, vec![(ItemKey::vanilla("minecraft:oak_log"), 12)]);
        assert_eq!(storage.quantum_storages[&coord(0, 64, 2)].amount, 40);

        // 4. Drawer toggles & withdraw
        let _ = apply_gui_action(
            player,
            GuiAction::ToggleDrawerLock {
                coord: coord(2, 64, 0),
            },
            &mut graph,
            &mut storage,
            &recipes,
            &mut gui_mgr,
            false,
        );
        assert!(storage.drawers[&coord(2, 64, 0)].locked);

        let dw = apply_gui_action(
            player,
            GuiAction::DrawerWithdraw {
                coord: coord(2, 64, 0),
                slot_index: 0,
                amount: 28,
            },
            &mut graph,
            &mut storage,
            &recipes,
            &mut gui_mgr,
            false,
        );
        assert_eq!(dw.give_items, vec![(ItemKey::vanilla("minecraft:diamond"), 28)]);
        assert_eq!(
            storage.drawers[&coord(2, 64, 0)].count_of(&ItemKey::vanilla("minecraft:diamond"), MatchOption::Exact),
            100
        );

        // 5. Cargo cycles
        let cargo_coord = coord(0, 65, 0);
        let _ = apply_gui_action(
            player,
            GuiAction::CycleCargoFacing {
                coord: cargo_coord.clone(),
            },
            &mut graph,
            &mut storage,
            &recipes,
            &mut gui_mgr,
            false,
        );
        assert_eq!(graph.get_machine(&cargo_coord).unwrap().facing, Facing::East);

        let _ = apply_gui_action(
            player,
            GuiAction::ToggleCargoFilterMode {
                coord: cargo_coord.clone(),
            },
            &mut graph,
            &mut storage,
            &recipes,
            &mut gui_mgr,
            false,
        );
        assert_eq!(
            graph.get_machine(&cargo_coord).unwrap().filter_mode,
            FilterMode::Blacklist
        );

        let _ = apply_gui_action(
            player,
            GuiAction::CycleCargoMatchOption {
                coord: cargo_coord.clone(),
            },
            &mut graph,
            &mut storage,
            &recipes,
            &mut gui_mgr,
            false,
        );
        assert_eq!(
            graph.get_machine(&cargo_coord).unwrap().match_option,
            MatchOption::CustomIdOrMaterial
        );

        let _ = apply_gui_action(
            player,
            GuiAction::CycleCargoDirection {
                coord: cargo_coord.clone(),
            },
            &mut graph,
            &mut storage,
            &recipes,
            &mut gui_mgr,
            false,
        );
        assert_eq!(
            graph.get_machine(&cargo_coord).unwrap().transport_mode,
            TransferDirection::Push
        );

        // 6. EncodeBlueprint
        let enc_eff = apply_gui_action(
            player,
            GuiAction::EncodeBlueprint {
                coord: coord(-1, 65, 0),
            },
            &mut graph,
            &mut storage,
            &recipes,
            &mut gui_mgr,
            false,
        );
        assert_eq!(enc_eff.give_items.len(), 1);
        assert_eq!(
            enc_eff.give_items[0].0.custom_item_id.as_deref(),
            Some("NTW_CRAFTING_BLUEPRINT")
        );
        assert!(enc_eff.dirty_blocks.contains(&coord(-1, 65, 0)));

        // 7. GiveGuideItem respects is_op
        let non_op = apply_gui_action(
            player,
            GuiAction::GiveGuideItem {
                item_id: "NTW_CONTROLLER".to_string(),
                amount: 1,
            },
            &mut graph,
            &mut storage,
            &recipes,
            &mut gui_mgr,
            false,
        );
        assert!(non_op.give_items.is_empty());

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

        // 8. OpenCellBrowser & CloseMenu
        let cb = apply_gui_action(
            player,
            GuiAction::OpenCellBrowser {
                cell_uuid: "cell-alpha".to_string(),
            },
            &mut graph,
            &mut storage,
            &recipes,
            &mut gui_mgr,
            false,
        );
        assert!(matches!(cb.reopen_kind, Some(GuiKind::CellBrowser { .. })));

        let close_eff = apply_gui_action(
            player,
            GuiAction::CloseMenu,
            &mut graph,
            &mut storage,
            &recipes,
            &mut gui_mgr,
            false,
        );
        assert!(close_eff.close_menu);
        assert!(gui_mgr.get_session(player).is_none());
    }

    #[test]
    fn chat_input_interception_updates_filter_quantum_limit_and_ender_channel() {
        let (mut graph, mut storage, recipes, cfg) = build_fixture();
        let mut gui_mgr = GuiSessionManager::new();
        let player = 0xDEAD_BEEFu128;

        // No pending input => returns None
        assert!(handle_player_chat_input(player, "hello", &mut graph, &mut storage, &mut gui_mgr).is_none());

        // 1. QuantumStorage custom limit via chat
        let qs_kind = GuiKind::QuantumStorage {
            coord: coord(0, 64, 2),
        };
        let qs_view = render_gui_kind(&qs_kind, &mut graph, &storage, &recipes, &cfg, true, false);
        gui_mgr.open_session(player, qs_kind.clone());
        gui_mgr.set_rendered_view(player, qs_view);
        let prompt_action = gui_mgr.handle_click(player, 23, ClickType::Left, false);
        assert!(matches!(
            prompt_action,
            GuiAction::PromptChatInput {
                input: PendingChatInput::CustomAmount { .. },
                ..
            }
        ));
        let eff = apply_gui_action(
            player,
            prompt_action,
            &mut graph,
            &mut storage,
            &recipes,
            &mut gui_mgr,
            false,
        );
        assert!(eff.close_menu);
        assert_eq!(eff.chat_prompt_key, Some("networks.gui.custom_amount_prompt"));

        let (reopen, key, dirty) =
            handle_player_chat_input(player, "50000", &mut graph, &mut storage, &mut gui_mgr)
                .expect("should intercept custom limit chat");
        assert_eq!(reopen, qs_kind);
        assert_eq!(key, "networks.gui.amount_updated");
        assert_eq!(dirty, vec![coord(0, 64, 2)]);
        assert_eq!(storage.quantum_storages[&coord(0, 64, 2)].limit, 50_000);

        // 2. EnderDrive channel name via chat
        let ender_kind = GuiKind::EnderDrive {
            coord: coord(0, 64, -1),
        };
        let ender_view =
            render_gui_kind(&ender_kind, &mut graph, &storage, &recipes, &cfg, true, false);
        gui_mgr.open_session(player, ender_kind.clone());
        gui_mgr.set_rendered_view(player, ender_view);
        let ch_action = gui_mgr.handle_click(player, 4, ClickType::Left, false);
        assert!(matches!(
            ch_action,
            GuiAction::PromptChatInput {
                input: PendingChatInput::ChannelName { .. },
                ..
            }
        ));

        let (reopen2, key2, dirty2) =
            handle_player_chat_input(player, "vault-beta", &mut graph, &mut storage, &mut gui_mgr)
                .expect("should intercept ender channel chat");
        assert_eq!(reopen2, ender_kind);
        assert_eq!(key2, "networks.gui.channel_updated");
        assert_eq!(dirty2, vec![coord(0, 64, -1)]);
        assert_eq!(
            storage.ender_drives[&coord(0, 64, -1)].channel_id.as_deref(),
            Some("vault-beta")
        );
        assert!(storage.ender_channels.contains_key("vault-beta"));
    }
}
