pub mod cargo;
pub mod commands;
pub mod config;
pub mod crafting;
pub mod gui;
pub mod gui_runtime;
pub mod items;
pub mod persistence;
pub mod storage;
pub mod tick_engine;
pub mod tool_runtime;
pub mod tools;
pub mod topology;
pub mod types;
pub mod workbench_gui;
pub mod world_bridge;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use mod_api::{
    BreakBlockEvent, CommandSource, DataPackFilesEvent, Flow, Hand, InteractionResult,
    MenuClickedEvent, MenuClosedEvent, MenuReplace, PlayerRef, RightClickBlockEvent,
    RightClickItemEvent, ServerChatEvent, ServerHost, SoundSource, Text,
};

use crate::config::AkaiConfig;
use crate::util::{i18n, text};

use commands::{CatalogItemInfo, CommandAction, CommandContext, RuntimeStatusSnapshot};
use config::NetworksConfig;
use crafting::RecipeRegistry;
use gui::{ClickType, GuiKind, GuiSessionManager, GuiView};
use items::{all_items, find_item, vanilla_block_for_item};
use persistence::NetworksDatabase;
use storage::{
    CellDriveState, DrawerState, EnderDriveState, NetworkCellState, QuantumStorageState,
    SimpleStorageChestState, StorageRegistry, StorageUnitType,
};
use tick_engine::VirtualWorldInventories;
use tools::{ToolData, ToolInteractionContext, ToolKind};
use topology::NetworkGraph;
use types::{BlockCoord, CraftType, Facing, NetworkMachineData, NodeType};
use workbench_gui::{
    WorkbenchClickOutcome, WorkbenchSession, build_full_recipe_registry,
    handle_workbench_click, render_storage_upgrade_table_gui, render_workbench_gui,
    render_workbench_gui_for_node,
};
use world_bridge::{
    HorizonPlayerInventory, build_horizon_item, clear_world_block, consume_player_items,
    decrement_held_item, deposit_all_from_player, extract_custom_item_id,
    give_player_item_key, gui_slot_to_horizon_stack, place_world_block, player_dim_id,
};

struct NetworksRuntime {
    db: Option<Arc<NetworksDatabase>>,
    db_path: Option<PathBuf>,
    graph: NetworkGraph,
    storage: StorageRegistry,
    world_invs: VirtualWorldInventories,
    recipes: RecipeRegistry,
    gui_mgr: GuiSessionManager,
    workbench_sessions: HashMap<u128, WorkbenchSession>,
    tool_data: HashMap<u128, ToolData>,
    crayon_controllers: HashSet<BlockCoord>,
    debug_mode: bool,
    tick_counter: u64,
}

impl Default for NetworksRuntime {
    fn default() -> Self {
        Self {
            db: None,
            db_path: None,
            graph: NetworkGraph::new(),
            storage: StorageRegistry::new(),
            world_invs: VirtualWorldInventories::new(),
            recipes: build_full_recipe_registry(false),
            gui_mgr: GuiSessionManager::new(),
            workbench_sessions: HashMap::new(),
            tool_data: HashMap::new(),
            crayon_controllers: HashSet::new(),
            debug_mode: false,
            tick_counter: 0,
        }
    }
}

/// Top-level pure-Rust NetworksExpansion module integrated into Akai.
pub struct NetworksModule {
    runtime: Mutex<NetworksRuntime>,
}

impl Default for NetworksModule {
    fn default() -> Self {
        Self::new()
    }
}

impl NetworksModule {
    pub fn new() -> Self {
        Self {
            runtime: Mutex::new(NetworksRuntime::default()),
        }
    }

    pub fn on_server_started(
        &self,
        world_dir: Option<&Path>,
        instance_dir: &Path,
        cfg: &NetworksConfig,
    ) {
        let base_dir = world_dir.unwrap_or(instance_dir);
        let db_path = base_dir.join("networks.db");
        {
            let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
            rt.db_path = Some(db_path.clone());
            rt.debug_mode = cfg.debug;
            rt.graph.max_nodes = cfg.max_nodes_per_network;
        }
        if !cfg.enabled {
            log::info!("[akai/networks] module disabled in akai.toml ([networks].enabled = false)");
            return;
        }
        match NetworksDatabase::open(&db_path) {
            Ok(db) => {
                let db = Arc::new(db);
                let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
                rt.debug_mode = cfg.debug;
                rt.db_path = Some(db_path.clone());
                rt.graph.max_nodes = cfg.max_nodes_per_network;
                let NetworksRuntime {
                    graph, storage, ..
                } = &mut *rt;
                match tick_engine::hydrate_runtime_from_db(&db, graph, storage) {
                    Ok(stats) => {
                        log::info!(
                            "[akai/networks] hydrated NetworksExpansion SQLite at {} (blocks={}, quantums={}, drawers={}, cells={}, cell_drives={}, ender_drives={}, wireless={})",
                            db_path.display(),
                            stats.blocks,
                            stats.quantums,
                            stats.drawers,
                            stats.cells,
                            stats.cell_drives,
                            stats.ender_drives,
                            stats.wireless_links,
                        );
                    }
                    Err(err) => {
                        log::error!("[akai/networks] hydrate failed: {err}");
                    }
                }
                rt.db = Some(db);
            }
            Err(err) => {
                log::error!(
                    "[akai/networks] failed to open networks.db at {}: {err}",
                    db_path.display()
                );
            }
        }
    }

    pub fn on_server_stopping(&self) {
        let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(db) = rt.db.take() {
            let _ = tick_engine::flush_runtime_to_db(&db, &rt.graph, &rt.storage);
            let _ = db.checkpoint_wal();
        }
        rt.gui_mgr = GuiSessionManager::new();
        rt.workbench_sessions.clear();
    }

    /// Handles live `[networks]` config hot-reload (via `/akai reload` or `/reload`),
    /// cleanly toggling the module ON <-> OFF without server restart.
    pub fn on_config_reloaded(&self, cfg: &NetworksConfig) {
        let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
        rt.debug_mode = cfg.debug;
        rt.graph.max_nodes = cfg.max_nodes_per_network;

        if !cfg.enabled {
            if let Some(db) = rt.db.take() {
                let _ = tick_engine::flush_runtime_to_db(&db, &rt.graph, &rt.storage);
                let _ = db.checkpoint_wal();
            }
            rt.gui_mgr = GuiSessionManager::new();
            rt.workbench_sessions.clear();
            log::info!("[akai/networks] module disabled via config reload; DB flushed and sessions closed");
            return;
        }

        if rt.db.is_none()
            && let Some(db_path) = rt.db_path.clone()
        {
            match NetworksDatabase::open(&db_path) {
                Ok(db) => {
                    let db = Arc::new(db);
                    let NetworksRuntime {
                        graph, storage, ..
                    } = &mut *rt;
                    match tick_engine::hydrate_runtime_from_db(&db, graph, storage) {
                        Ok(stats) => {
                            log::info!(
                                "[akai/networks] enabled via config reload; hydrated SQLite at {} (blocks={}, quantums={}, drawers={}, cells={})",
                                db_path.display(),
                                stats.blocks,
                                stats.quantums,
                                stats.drawers,
                                stats.cells,
                            );
                        }
                        Err(err) => {
                            log::error!("[akai/networks] hydrate on reload failed: {err}");
                        }
                    }
                    rt.db = Some(db);
                }
                Err(err) => {
                    log::error!(
                        "[akai/networks] failed to open networks.db on reload at {}: {err}",
                        db_path.display()
                    );
                }
            }
        }
    }

    pub fn is_db_open(&self) -> bool {
        let rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
        rt.db.is_some()
    }

    pub fn on_player_logged_out(&self, player_uuid: u128) {
        let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
        rt.gui_mgr.close_session(player_uuid);
        rt.gui_mgr.clear_pending_input(player_uuid);
        rt.workbench_sessions.remove(&player_uuid);
        rt.tool_data.remove(&player_uuid);
    }

    pub fn on_data_pack_files(
        &self,
        event: &mut DataPackFilesEvent<'_>,
        cfg: &NetworksConfig,
    ) {
        if !cfg.enabled {
            return;
        }
        let recipe = serde_json::json!({
            "type": "minecraft:crafting_shaped",
            "category": "misc",
            "pattern": [
                "EPE",
                "PEP",
                "EPE"
            ],
            "key": {
                "E": "minecraft:emerald",
                "P": "#minecraft:planks"
            },
            "result": {
                "id": "minecraft:crafting_table",
                "count": 1,
                "components": {
                    "minecraft:custom_data": {
                        "akai_network_item": "NTW_CRAFTING_TABLE"
                    },
                    "minecraft:custom_name": {
                        "text": "网络工作台 / Network Crafting Table",
                        "color": "gold",
                        "italic": false
                    },
                    "minecraft:lore": [
                        {
                            "text": "放置后右键打开增强型网络工作台",
                            "color": "gray",
                            "italic": false
                        },
                        {
                            "text": "Place & right-click to craft NetworksExpansion items",
                            "color": "gray",
                            "italic": false
                        }
                    ],
                    "minecraft:enchantment_glint_override": true
                }
            }
        });
        if let Ok(bytes) = serde_json::to_vec(&recipe) {
            event
                .files
                .push(("recipe/akai:network_crafting_table".to_string(), bytes));
        }
    }

    pub fn on_tick_end(&self, host: &mut dyn ServerHost, cfg: &NetworksConfig) {
        if !cfg.enabled {
            return;
        }
        let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
        rt.graph.max_nodes = cfg.max_nodes_per_network;
        rt.tick_counter = rt.tick_counter.wrapping_add(1);
        let interval = cfg.tick_interval_ticks.max(1);
        if rt.tick_counter % interval != 0 {
            return;
        }

        // Collect candidate world container/furnace coords adjacent to cargo/line machines
        let mut candidate_coords: Vec<BlockCoord> = Vec::new();
        for (coord, m) in &rt.graph.machines {
            if matches!(
                m.node_type,
                NodeType::Grabber
                    | NodeType::SmartGrabber
                    | NodeType::Pusher
                    | NodeType::Transfer
                    | NodeType::TransferPusher
                    | NodeType::TransferGrabber
                    | NodeType::Import
                    | NodeType::AdvancedImport
                    | NodeType::Export
                    | NodeType::AdvancedExport
                    | NodeType::ChainGrabber
                    | NodeType::ChainPusher
                    | NodeType::ChainTransceiver
                    | NodeType::Offsetter
                    | NodeType::DueMachine
            ) {
                candidate_coords.push(coord.offset(m.facing, 1));
                candidate_coords.push(coord.offset(m.facing.opposite(), 1));
            } else if matches!(
                m.node_type,
                NodeType::LineTransfer
                    | NodeType::LineTransferPusher
                    | NodeType::LineTransferGrabber
                    | NodeType::LineTransferVanillaPusher
                    | NodeType::LineTransferVanillaGrabber
            ) {
                let raw_dist = if m.max_distance <= 0 {
                    8
                } else {
                    m.max_distance
                };
                let dist = raw_dist.clamp(1, 32);
                for step in 1..=dist {
                    candidate_coords.push(coord.offset(m.facing, step));
                }
            }
        }

        let now_ms = crate::db::now_epoch_millis();
        let NetworksRuntime {
            graph,
            storage,
            world_invs,
            recipes,
            ..
        } = &mut *rt;
        let snapshots = world_bridge::sync_world_containers_with_virtual(host, &candidate_coords, world_invs);
        let _report = tick_engine::tick_all_networks(graph, storage, world_invs, recipes, cfg, now_ms);
        world_bridge::flush_virtual_deltas_to_world(host, &snapshots, world_invs);

        // Periodic persistence checkpoint every 600 ticks (~30s)
        if rt.tick_counter % 600 == 0
            && let Some(db) = rt.db.clone()
        {
            let _ = tick_engine::flush_runtime_to_db(&db, &rt.graph, &rt.storage);
        }
    }

    pub fn has_open_session(&self, player_uuid: u128) -> bool {
        let rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
        rt.workbench_sessions.contains_key(&player_uuid)
            || rt.gui_mgr.get_session(player_uuid).is_some()
    }

    pub fn on_server_chat(
        &self,
        host: &mut dyn ServerHost,
        event: &mut ServerChatEvent<'_>,
        cfg: &NetworksConfig,
    ) -> Flow {
        if !cfg.enabled {
            return Flow::Continue;
        }
        let player_uuid = event.player;
        let has_pending = {
            let rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
            rt.gui_mgr.has_pending_chat_input(player_uuid)
        };
        if !has_pending {
            return Flow::Continue;
        }

        let outcome = {
            let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
            let NetworksRuntime {
                graph,
                storage,
                gui_mgr,
                ..
            } = &mut *rt;
            let res = gui_runtime::handle_player_chat_input(
                player_uuid,
                event.raw_text,
                graph,
                storage,
                gui_mgr,
            );
            if let Some((_, _, ref dirty)) = res
                && !dirty.is_empty()
                && let Some(db) = rt.db.clone()
            {
                let _ = tick_engine::flush_runtime_to_db(&db, &rt.graph, &rt.storage);
            }
            res
        };

        if let Some((reopen_kind, msg_key, _dirty)) = outcome {
            if let Some(player) = host.player(player_uuid) {
                let rendered = i18n::fmt_for_player(player_uuid, msg_key, &[]);
                let _ = player.tell(host, text::info("[Networks] ", &rendered));
                self.render_and_open_kind(host, player, reopen_kind, cfg);
            }
            return Flow::Cancel;
        }
        Flow::Continue
    }

    pub fn on_right_click_item(
        &self,
        host: &mut dyn ServerHost,
        event: &mut RightClickItemEvent<'_>,
        cfg: &NetworksConfig,
    ) -> Flow {
        if !cfg.enabled {
            return Flow::Continue;
        }
        let Some(player) = host.player(event.click.player) else {
            return Flow::Continue;
        };
        let held = event.click.stack;
        let Some(custom_id) = extract_custom_item_id(held) else {
            return Flow::Continue;
        };

        if custom_id == "NTW_EXPANSION_GUIDE" || custom_id == "NTW_GUIDE" {
            self.render_and_open_kind(
                host,
                player,
                GuiKind::ExpansionGuide {
                    category_index: 0,
                    page: 0,
                    viewing_recipe_for: None,
                },
                cfg,
            );
            event.cancelled = true;
            *event.cancellation_result = InteractionResult::SuccessServer;
            return Flow::Cancel;
        }

        if let Some(tool_kind) = ToolKind::from_item_id(&custom_id) {
            let player_uuid = player.uuid();
            let dim = player_dim_id(host, player);
            let pos = player.entity().position(host).unwrap_or([0.0, 64.0, 0.0]);
            let player_pos = BlockCoord::new(
                dim,
                pos[0].floor() as i32,
                pos[1].floor() as i32,
                pos[2].floor() as i32,
            );
            let is_op = crate::permissions::is_op(host, player, 2);

            let result = {
                let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
                let current_data = rt.tool_data.entry(player_uuid).or_default().clone();
                let ctx = ToolInteractionContext {
                    player_uuid,
                    player_pos,
                    sneaking: player.is_secondary_use_active(host).unwrap_or(false),
                    is_op,
                    target_coord: None,
                    target_machine: None,
                    network_stats: None,
                    secondary_item: None,
                    machine_status: None,
                };
                let res = tools::handle_tool_use(tool_kind, &current_data, &ctx);
                if let Some(updated) = &res.updated_tool_data {
                    rt.tool_data.insert(player_uuid, updated.clone());
                }
                res
            };

            self.apply_tool_result(host, player, result, cfg);
            event.cancelled = true;
            *event.cancellation_result = InteractionResult::SuccessServer;
            return Flow::Cancel;
        }

        Flow::Continue
    }

    pub fn on_right_click_block(
        &self,
        host: &mut dyn ServerHost,
        event: &mut RightClickBlockEvent<'_>,
        cfg: &NetworksConfig,
    ) -> Flow {
        if !cfg.enabled {
            return Flow::Continue;
        }
        let Some(player) = host.player(event.click.player) else {
            return Flow::Continue;
        };
        let player_uuid = player.uuid();
        let dim = player_dim_id(host, player);
        let clicked = BlockCoord::from_array(dim.clone(), event.click.pos);
        let held_custom_id = event.click.stack.and_then(extract_custom_item_id);
        let sneaking = player.is_secondary_use_active(host).unwrap_or(false);

        // 1. Networks tool interaction
        if let Some(ref cid) = held_custom_id
            && let Some(tool_kind) = ToolKind::from_item_id(cid)
        {
            let is_op = crate::permissions::is_op(host, player, 2);
            let pos = player.entity().position(host).unwrap_or([0.0, 64.0, 0.0]);
            let player_pos = BlockCoord::new(
                dim,
                pos[0].floor() as i32,
                pos[1].floor() as i32,
                pos[2].floor() as i32,
            );

            let result = {
                let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
                let target_machine = rt.graph.get_machine(&clicked).cloned();
                let NetworksRuntime {
                    graph,
                    storage,
                    crayon_controllers,
                    ..
                } = &mut *rt;
                let network_stats = tool_runtime::build_inspected_network_stats(
                    &clicked,
                    graph,
                    storage,
                    crayon_controllers,
                    cfg,
                );
                let current_data = rt.tool_data.entry(player_uuid).or_default().clone();
                let ctx = ToolInteractionContext {
                    player_uuid,
                    player_pos,
                    sneaking,
                    is_op,
                    target_coord: Some(clicked.clone()),
                    target_machine,
                    network_stats,
                    secondary_item: None,
                    machine_status: None,
                };
                let res = tools::handle_tool_use(tool_kind, &current_data, &ctx);
                if let Some(updated) = &res.updated_tool_data {
                    rt.tool_data.insert(player_uuid, updated.clone());
                }
                res
            };

            self.apply_tool_result(host, player, result, cfg);
            event.cancelled = true;
            *event.cancellation_result = InteractionResult::SuccessServer;
            return Flow::Cancel;
        }

        // 2. Open GUI on existing NetworksExpansion block
        if !sneaking {
            let existing = {
                let rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
                rt.graph.get_machine(&clicked).cloned()
            };
            if let Some(machine) = existing {
                self.open_machine_gui(host, player, &machine, cfg);
                event.cancelled = true;
                *event.cancellation_result = InteractionResult::SuccessServer;
                return Flow::Cancel;
            }
        }

        // 3. Place NetworksExpansion block item into the real Minecraft world
        //    (and prevent non-placeable custom materials from being placed as vanilla blocks)
        if let Some(ref cid) = held_custom_id
            && let Some(def) = find_item(cid)
        {
            if def.node_type.is_none() && !def.is_tool {
                event.cancelled = true;
                *event.cancellation_result = InteractionResult::Fail;
                return Flow::Cancel;
            }
            if let Some(node_type) = def.node_type {
                let face = event.click.hit.face;
                let place_pos = BlockCoord::new(
                    dim,
                    event.click.pos[0] + face[0],
                    event.click.pos[1] + face[1],
                    event.click.pos[2] + face[2],
                );

                {
                    let rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
                    if rt.graph.get_machine(&place_pos).is_some() {
                        event.cancelled = true;
                        *event.cancellation_result = InteractionResult::Fail;
                        return Flow::Cancel;
                    }
                }

                if let Some(vanilla_block) = vanilla_block_for_item(def) {
                    if !place_world_block(host, &place_pos, vanilla_block) {
                        event.cancelled = true;
                        *event.cancellation_result = InteractionResult::Fail;
                        return Flow::Cancel;
                    }
                }

                let is_main_hand = matches!(event.click.hand, Hand::Main);
                let _ = decrement_held_item(host, player, is_main_hand);

                let mut machine = NetworkMachineData::new(place_pos.clone(), def.id, node_type);
                machine.facing = face_delta_to_facing(face);
                machine.owner_uuid = Some(crate::util::crypto::format_uuid(player_uuid));
                machine.max_distance = def.max_distance.max(1);
                machine.power_capacity = def.power_capacity;
                machine.power_rate = def.power_rate;

                {
                    let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
                    rt.graph.place_machine(machine.clone());
                    match node_type {
                        NodeType::QuantumStorage => {
                            let supports_custom = def.id.contains("ADVANCED");
                            let state =
                                QuantumStorageState::new(def.capacity.max(64), supports_custom);
                            rt.storage.quantum_storages.insert(place_pos.clone(), state);
                        }
                        NodeType::NetworksDrawer => {
                            let drawer = DrawerState::from_tier(def.tier.max(1))
                                .unwrap_or_else(|| DrawerState::new(StorageUnitType::Mini));
                            rt.storage.drawers.insert(place_pos.clone(), drawer);
                        }
                        NodeType::SimpleStorageChest => {
                            rt.storage
                                .simple_chests
                                .insert(place_pos.clone(), SimpleStorageChestState::default());
                        }
                        NodeType::Cell => {
                            rt.storage
                                .network_cells
                                .insert(place_pos.clone(), NetworkCellState::default());
                        }
                        NodeType::CellDrive => {
                            let owner = crate::util::crypto::format_uuid(player_uuid);
                            rt.storage
                                .cell_drives
                                .insert(place_pos.clone(), CellDriveState::new(Some(owner)));
                        }
                        NodeType::EnderDrive => {
                            let owner = crate::util::crypto::format_uuid(player_uuid);
                            rt.storage.ender_drives.insert(
                                place_pos.clone(),
                                EnderDriveState::new(Some("default".to_string()), Some(owner)),
                            );
                        }
                        _ => {}
                    }
                    if let Some(db) = rt.db.clone() {
                        let _ = tick_engine::flush_runtime_to_db(&db, &rt.graph, &rt.storage);
                    }
                }

                let zh = i18n::is_player_zh(player_uuid);
                let name = if zh { def.name_zh } else { def.name_en };
                let msg = i18n::fmt_for_player(
                    player_uuid,
                    "networks.placed",
                    &[
                        ("name", name),
                        ("x", &place_pos.x.to_string()),
                        ("y", &place_pos.y.to_string()),
                        ("z", &place_pos.z.to_string()),
                    ],
                );
                let _ = player.tell(host, text::success("[Networks] ", &msg));
                let _ = player.play_sound(
                    host,
                    "minecraft:block.stone.place",
                    SoundSource::Blocks,
                    0.8,
                    1.0,
                );
                event.cancelled = true;
                *event.cancellation_result = InteractionResult::SuccessServer;
                return Flow::Cancel;
            }
        }

        Flow::Continue
    }

    pub fn on_break_block(
        &self,
        host: &mut dyn ServerHost,
        event: &mut BreakBlockEvent<'_>,
        cfg: &NetworksConfig,
    ) -> Flow {
        if !cfg.enabled {
            return Flow::Continue;
        }
        let acting_player = host.players().acting_player();
        let world_dim = acting_player.map(|p| player_dim_id(host, p));

        let removed = {
            let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
            let matched_coord = rt
                .graph
                .machines
                .keys()
                .find(|c| {
                    c.x == event.pos[0]
                        && c.y == event.pos[1]
                        && c.z == event.pos[2]
                        && world_dim.as_ref().is_none_or(|d| c.dim == *d)
                })
                .cloned();
            if let Some(coord) = matched_coord {
                let m = rt.graph.remove_machine(&coord);
                if m.is_some() {
                    rt.storage.quantum_storages.remove(&coord);
                    rt.storage.drawers.remove(&coord);
                    rt.storage.cell_drives.remove(&coord);
                    rt.storage.ender_drives.remove(&coord);
                    rt.storage.network_cells.remove(&coord);
                    rt.storage.simple_chests.remove(&coord);
                    if let Some(db) = &rt.db {
                        let _ = db.delete_block(&coord);
                        let _ = db.delete_quantum(&coord);
                        let _ = db.delete_drawer_at(&coord);
                        let _ = db.delete_drive(&coord);
                        let _ = db.delete_wireless_link(&coord);
                        let _ = db.delete_chain_bindings(&coord);
                    }
                }
                m.map(|machine| (coord, machine))
            } else {
                None
            }
        };

        if let Some((coord, machine)) = removed {
            if let Some(player) = acting_player
                && !player.is_creative(host).unwrap_or(false)
            {
                let zh = i18n::is_player_zh(player.uuid());
                if let Some(def) = find_item(&machine.item_id)
                    && let Some(stack) = build_horizon_item(host, def, 1, zh)
                {
                    let _ = player.give_stack(host, stack);
                }
            }
            let _ = clear_world_block(host, &coord);
            event.cancelled = true;
            return Flow::Cancel;
        }
        Flow::Continue
    }

    pub fn on_menu_clicked(
        &self,
        host: &mut dyn ServerHost,
        event: &mut MenuClickedEvent,
        cfg: &NetworksConfig,
    ) -> bool {
        if !cfg.enabled {
            return false;
        }
        let player_uuid = event.uuid;
        if !self.has_open_session(player_uuid) {
            return false;
        }
        if event.slot < 0 {
            return true;
        }
        let Some(player) = host.player(player_uuid) else {
            return true;
        };

        let click = match (event.mode, event.button) {
            (1, 0) => ClickType::ShiftLeft,
            (1, 1) => ClickType::ShiftRight,
            (_, 1) => ClickType::Right,
            (_, 2) => ClickType::Middle,
            _ => ClickType::Left,
        };

        // 1. Check if player is inside a survival Workbench session
        let active_wb = {
            let rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
            rt.workbench_sessions.get(&player_uuid).cloned()
        };
        if let Some(mut session) = active_wb {
            if session.window != Some(event.window) {
                return true;
            }
            let recipes = {
                let rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
                rt.recipes.clone()
            };
            let outcome = {
                let mut inv = HorizonPlayerInventory::new(host, player);
                handle_workbench_click(&mut session, event.slot as usize, click, &recipes, &mut inv)
            };
            match outcome {
                WorkbenchClickOutcome::Close => {
                    {
                        let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
                        rt.workbench_sessions.remove(&player_uuid);
                    }
                    host.close_menu(player_uuid);
                }
                WorkbenchClickOutcome::Crafted { output, .. } => {
                    let msg = i18n::fmt_for_player(
                        player_uuid,
                        "networks.workbench.crafted",
                        &[
                            (
                                "item",
                                output
                                    .key
                                    .custom_item_id
                                    .as_deref()
                                    .unwrap_or(&output.key.item_id),
                            ),
                            ("amount", &output.amount.to_string()),
                        ],
                    );
                    let _ = player.tell(host, text::success("[Networks] ", &msg));
                    let _ = player.play_sound(
                        host,
                        "minecraft:entity.experience_orb.pickup",
                        SoundSource::Players,
                        0.7,
                        1.2,
                    );
                    self.render_and_open_workbench(host, player, session);
                }
                WorkbenchClickOutcome::MissingIngredients { .. } => {
                    let msg =
                        i18n::fmt_for_player(player_uuid, "networks.workbench.missing_ingredients", &[]);
                    let _ = player.tell(host, text::error("[Networks] ", &msg));
                    self.render_and_open_workbench(host, player, session);
                }
                WorkbenchClickOutcome::NoMatchingRecipe => {
                    let msg = i18n::fmt_for_player(player_uuid, "networks.workbench.no_recipe", &[]);
                    let _ = player.tell(host, text::warn("[Networks] ", &msg));
                }
                WorkbenchClickOutcome::Redraw => {
                    self.render_and_open_workbench(host, player, session);
                }
                WorkbenchClickOutcome::NoOp => {}
            }
            return true;
        }

        // 2. Standard 13 machine GUIs via gui_runtime
        let expected_window = {
            let rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
            rt.gui_mgr.session_window(player_uuid)
        };
        if expected_window != Some(event.window) {
            return true;
        }
        let is_op = crate::permissions::is_op(host, player, 2);
        let zh = i18n::is_player_zh(player_uuid);
        let batch = {
            let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
            let action = rt
                .gui_mgr
                .handle_click(player_uuid, event.slot as usize, click, is_op);
            let NetworksRuntime {
                graph,
                storage,
                recipes,
                gui_mgr,
                ..
            } = &mut *rt;
            let eff = gui_runtime::apply_gui_action(
                player_uuid,
                action,
                graph,
                storage,
                recipes,
                gui_mgr,
                is_op,
            );
            if (!eff.dirty_blocks.is_empty()
                || !eff.dirty_quantums.is_empty()
                || !eff.dirty_drawers.is_empty()
                || !eff.dirty_cells.is_empty())
                && let Some(db) = rt.db.clone()
            {
                let _ = tick_engine::flush_runtime_to_db(&db, &rt.graph, &rt.storage);
            }
            eff
        };

        if !batch.consume_items.is_empty() && batch.quantum_deposits.is_empty() {
            let _ = consume_player_items(host, player, &batch.consume_items);
        }
        if !batch.quantum_deposits.is_empty() {
            for (q_coord, q_key, req_amt) in &batch.quantum_deposits {
                if *req_amt <= 0 {
                    continue;
                }
                if consume_player_items(host, player, &[(q_key.clone(), *req_amt)]) {
                    let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
                    let accepted = if let Some(q) = rt.storage.quantum_storages.get_mut(q_coord) {
                        q.deposit(
                            q_key,
                            *req_amt,
                            types::MatchOption::Exact,
                            cfg.ban_quantum_in_quantum,
                        )
                    } else {
                        0
                    };
                    let leftover = req_amt.saturating_sub(accepted);
                    if accepted > 0
                        && let Some(db) = rt.db.clone()
                    {
                        let _ = tick_engine::flush_runtime_to_db(&db, &rt.graph, &rt.storage);
                    }
                    drop(rt);
                    if leftover > 0 {
                        let _ = give_player_item_key(host, player, q_key, leftover, zh);
                    }
                }
            }
        }
        for (key, amount) in &batch.give_items {
            if *amount > 0 {
                let _ = give_player_item_key(host, player, key, *amount, zh);
            }
        }
        if let Some(ctrl) = batch.deposit_all_to_controller {
            let has_root = {
                let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
                rt.graph.get_or_discover_root(&ctrl).is_some()
            };
            if has_root {
                let deposited = deposit_all_from_player(host, player, |_| true);
                if !deposited.is_empty() {
                    let mut refunds: Vec<(types::ItemKey, i64)> = Vec::new();
                    {
                        let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
                        let root = rt.graph.get_or_discover_root(&ctrl).cloned();
                        if let Some(root) = root {
                            let coords = gui_runtime::collect_storage_access(&rt.graph, &root);
                            for (key, amt) in deposited {
                                let accepted = rt.storage.network_deposit(
                                    &coords,
                                    &key,
                                    amt,
                                    cfg.ban_quantum_in_quantum,
                                );
                                let leftover = amt.saturating_sub(accepted);
                                if leftover > 0 {
                                    refunds.push((key, leftover));
                                }
                            }
                            if let Some(db) = rt.db.clone() {
                                let _ =
                                    tick_engine::flush_runtime_to_db(&db, &rt.graph, &rt.storage);
                            }
                        } else {
                            refunds = deposited;
                        }
                    }
                    for (key, leftover) in refunds {
                        let _ = give_player_item_key(host, player, &key, leftover, zh);
                    }
                }
            }
        }
        if let Some(prompt_key) = batch.chat_prompt_key {
            let rendered = i18n::fmt_for_player(player_uuid, prompt_key, &[]);
            let _ = player.tell(host, text::info("[Networks] ", &rendered));
        }
        if batch.close_menu {
            {
                let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
                rt.gui_mgr.close_session(player_uuid);
            }
            host.close_menu(player_uuid);
        } else if let Some(next_kind) = batch.reopen_kind {
            self.render_and_open_kind(host, player, next_kind, cfg);
        }

        true
    }

    pub fn on_menu_closed(&self, event: &MenuClosedEvent) -> bool {
        let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
        let a = rt
            .gui_mgr
            .close_session_if_window(event.uuid, event.window)
            .is_some();
        let b = if rt
            .workbench_sessions
            .get(&event.uuid)
            .and_then(|s| s.window)
            == Some(event.window)
        {
            rt.workbench_sessions.remove(&event.uuid).is_some()
        } else {
            false
        };
        a || b
    }

    pub fn handle_command(
        &self,
        host: &mut dyn ServerHost,
        source: &CommandSource,
        tokens: &[String],
        cfg: &AkaiConfig,
    ) {
        if !cfg.networks.enabled {
            let msg = i18n::get_for_source(source, "networks.error.disabled");
            let fallback = if msg == "networks.error.disabled" {
                "NetworksExpansion module is disabled in akai.toml ([networks].enabled = false)."
            } else {
                &msg
            };
            if let CommandSource::Player { player, .. } = source {
                let _ = player.tell(host, text::error("[Networks] ", fallback));
            } else {
                log::info!("[akai/networks] {fallback}");
            }
            return;
        }
        let (sender_uuid, sender_name, is_op, zh, player_pos_opt) = match source {
            CommandSource::Player { player, permission } => {
                let uuid = player.uuid();
                let op = *permission >= mod_api::PermissionLevel::Gamemasters
                    || crate::permissions::is_op(host, *player, 2);
                let name = player.name(host).unwrap_or_else(|| "Player".to_string());
                let dim = player_dim_id(host, *player);
                let pos = player.entity().position(host).unwrap_or([0.0, 64.0, 0.0]);
                let coord = BlockCoord::new(
                    dim,
                    pos[0].floor() as i32,
                    pos[1].floor() as i32,
                    pos[2].floor() as i32,
                );
                (Some(uuid), name, op, i18n::is_player_zh(uuid), Some(coord))
            }
            _ => (None, "Console".to_string(), true, true, None),
        };

        let token_refs: Vec<&str> = tokens.iter().map(String::as_str).collect();
        let parsed = match commands::parse_command_tokens(&token_refs) {
            Ok(cmd) => cmd,
            Err(err) => {
                let args: Vec<(&str, &str)> = err
                    .args
                    .iter()
                    .map(|(k, v)| (k.as_str(), v.as_str()))
                    .collect();
                let rendered = if let Some(uuid) = sender_uuid {
                    i18n::fmt_for_player(uuid, err.i18n_key, &args)
                } else {
                    i18n::fmt(err.i18n_key, &args)
                };
                let msg = text::error(&cfg.general.message_prefix, &rendered);
                send_feedback(host, source, msg);
                return;
            }
        };

        let registered_items: Vec<CatalogItemInfo> = all_items()
            .iter()
            .map(|d| CatalogItemInfo {
                item_id: d.id.to_string(),
                category: format!("{:?}", d.category),
            })
            .collect();

        let (status, inspected_network, targeted_storage, nearest_storage_coord) = {
            let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
            let status = RuntimeStatusSnapshot {
                network_count: rt.graph.controllers().len(),
                total_nodes: rt.graph.machines.len(),
                open_gui_sessions: rt.gui_mgr.active_session_count() + rt.workbench_sessions.len(),
                debug_enabled: rt.debug_mode,
                cached_entries: rt.storage.quantum_storages.len() + rt.storage.drawers.len(),
            };
            let nearest_node = player_pos_opt.as_ref().and_then(|p| {
                rt.graph
                    .machines
                    .keys()
                    .filter(|c| c.dim == p.dim)
                    .min_by_key(|c| c.manhattan_distance(p))
                    .cloned()
            });
            let nearest_storage = player_pos_opt.as_ref().and_then(|p| {
                rt.storage
                    .quantum_storages
                    .keys()
                    .chain(rt.storage.drawers.keys())
                    .filter(|c| c.dim == p.dim)
                    .min_by_key(|c| c.manhattan_distance(p))
                    .cloned()
            });
            let NetworksRuntime {
                graph,
                storage,
                crayon_controllers,
                ..
            } = &mut *rt;
            let inspected = nearest_node.as_ref().and_then(|c| {
                tool_runtime::build_inspected_network_stats(
                    c,
                    graph,
                    storage,
                    crayon_controllers,
                    &cfg.networks,
                )
            });
            let targeted = nearest_storage
                .as_ref()
                .and_then(|c| tool_runtime::build_targeted_storage_snapshot(c, storage));
            (status, inspected, targeted, nearest_storage)
        };

        let ctx = CommandContext {
            sender_uuid,
            sender_name,
            is_op,
            status,
            registered_items,
            inspected_network,
            targeted_storage,
        };

        let outcome = commands::execute_command(parsed, &ctx);
        for msg in outcome.messages {
            let args: Vec<(&str, &str)> = msg
                .args
                .iter()
                .map(|(k, v)| (k.as_str(), v.as_str()))
                .collect();
            let mut rendered = if let Some(uuid) = sender_uuid {
                i18n::fmt_for_player(uuid, msg.i18n_key, &args)
            } else {
                i18n::fmt(msg.i18n_key, &args)
            };
            if msg.i18n_key == "networks.cmd.craft_hint" && rendered == msg.i18n_key {
                rendered = if zh {
                    "请先在原版工作台使用 4个木板 + 5个绿宝石（四角与中心放绿宝石，四边放木板）合成【网络工作台】，放置后右键打开。".to_string()
                } else {
                    "Craft a Network Crafting Table on a vanilla crafting table using 4 Planks + 5 Emeralds (Emeralds in corners & center, Planks on edges), then place and right-click it.".to_string()
                };
            }
            let line = if msg.i18n_key.contains(".error.") {
                text::error(&cfg.general.message_prefix, &rendered)
            } else {
                text::info(&cfg.general.message_prefix, &rendered)
            };
            send_feedback(host, source, line);
        }

        for action in outcome.actions {
            match action {
                CommandAction::OpenGui { gui, .. } => {
                    if let CommandSource::Player { player, .. } = source {
                        self.render_and_open_kind(host, *player, gui, &cfg.networks);
                    }
                }
                CommandAction::OpenWorkbench { .. } => {}
                CommandAction::GiveItem {
                    item_id, amount, ..
                } => {
                    if let CommandSource::Player { player, .. } = source
                        && let Some(def) = find_item(&item_id)
                        && let Some(stack) =
                            build_horizon_item(host, def, amount.max(1) as u32, zh)
                    {
                        let _ = player.give_stack(host, stack);
                    }
                }
                CommandAction::ModifyStorage { delta, .. } => {
                    if let Some(coord) = nearest_storage_coord.as_ref() {
                        let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
                        let _ = tool_runtime::apply_storage_command_mutation(
                            coord,
                            delta,
                            &mut rt.storage,
                        );
                        if let Some(db) = rt.db.clone() {
                            let _ = tick_engine::flush_runtime_to_db(&db, &rt.graph, &rt.storage);
                        }
                    }
                }
                CommandAction::ClearAllCaches => {
                    let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
                    rt.graph.invalidate_all();
                }
                CommandAction::SetDebugMode { enabled } => {
                    let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
                    rt.debug_mode = enabled;
                }
                _ => {}
            }
        }
    }

    pub fn runtime_counts(&self) -> (usize, usize) {
        let rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
        (rt.graph.machines.len(), rt.graph.controllers().len())
    }

    fn open_machine_gui(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        machine: &NetworkMachineData,
        cfg: &NetworksConfig,
    ) {
        match machine.node_type {
            NodeType::NetworkCraftingTable => {
                self.open_workbench_gui(
                    host,
                    player,
                    Some(machine.coord.clone()),
                    CraftType::EnhancedCraftingTable,
                );
                return;
            }
            NodeType::ExpansionWorkbench => {
                self.open_workbench_gui(
                    host,
                    player,
                    Some(machine.coord.clone()),
                    CraftType::ExpansionWorkbench,
                );
                return;
            }
            NodeType::QuantumWorkbench => {
                self.open_workbench_gui(
                    host,
                    player,
                    Some(machine.coord.clone()),
                    CraftType::QuantumWorkbench,
                );
                return;
            }
            NodeType::StorageUnitUpgradeTable => {
                self.open_workbench_gui(
                    host,
                    player,
                    Some(machine.coord.clone()),
                    CraftType::ExpansionWorkbench,
                );
                return;
            }
            _ => {}
        }

        let kind_opt = {
            let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
            let controllers = rt.graph.controllers();
            for ctrl in controllers {
                let _ = rt.graph.get_or_discover_root(&ctrl);
            }
            gui_runtime::gui_kind_for_machine(&rt.graph, machine)
        };
        if let Some(kind) = kind_opt {
            self.render_and_open_kind(host, player, kind, cfg);
        }
    }

    fn open_workbench_gui(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        coord: Option<BlockCoord>,
        craft_type: CraftType,
    ) {
        let zh = i18n::is_player_zh(player.uuid());
        let session = WorkbenchSession::new(coord, craft_type, zh);
        {
            let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
            rt.gui_mgr.close_session(player.uuid());
        }
        self.render_and_open_workbench(host, player, session);
    }

    fn render_and_open_workbench(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        mut session: WorkbenchSession,
    ) {
        let (recipes, placed_node_type) = {
            let rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
            let node_type = session
                .coord
                .as_ref()
                .and_then(|c| rt.graph.get_machine(c))
                .map(|m| m.node_type);
            (rt.recipes.clone(), node_type)
        };
        let view = {
            let inv = HorizonPlayerInventory::new(host, player);
            match placed_node_type {
                Some(NodeType::StorageUnitUpgradeTable) => {
                    render_storage_upgrade_table_gui(&session, &recipes, &inv)
                }
                Some(NodeType::NetworkCraftingTable) => render_workbench_gui_for_node(
                    &session,
                    NodeType::NetworkCraftingTable,
                    &recipes,
                    &inv,
                ),
                _ => render_workbench_gui(&session, &recipes, &inv),
            }
        };
        let stacks: Vec<Option<mod_api::ItemStack>> = view
            .slots
            .iter()
            .map(|slot| slot.as_ref().and_then(|s| gui_slot_to_horizon_stack(host, s)))
            .collect();
        let title_str = view.title.clone();

        if let Some(cur_wid) = session.window
            && session.last_title == title_str
        {
            match host.menu_set_items(player.uuid(), cur_wid, stacks.clone()) {
                Ok(()) => {
                    let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
                    rt.workbench_sessions.insert(player.uuid(), session);
                    return;
                }
                Err(e) => {
                    log::debug!(
                        "[Networks] workbench menu_set_items failed, falling back to open_menu: {e:?}"
                    );
                }
            }
        }

        let title = Text::literal(&title_str);
        match host.open_menu(player.uuid(), view.rows, title, stacks, MenuReplace::CloseFirst) {
            Ok(Some(wid)) => {
                log::info!(
                    "[Networks] opened workbench menu window={wid} rows={}",
                    view.rows
                );
                session.window = Some(wid);
                session.last_title = title_str;
                let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
                rt.workbench_sessions.insert(player.uuid(), session);
            }
            Ok(None) => log::warn!("[Networks] workbench open_menu cancelled by another mod"),
            Err(e) => log::warn!("[Networks] workbench open_menu failed: {e:?}"),
        }
    }

    fn render_and_open_kind(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        kind: GuiKind,
        cfg: &NetworksConfig,
    ) {
        let zh = i18n::is_player_zh(player.uuid());
        let is_op = crate::permissions::is_op(host, player, 2);
        let view = {
            let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
            rt.workbench_sessions.remove(&player.uuid());
            let NetworksRuntime {
                graph,
                storage,
                recipes,
                ..
            } = &mut *rt;
            gui_runtime::render_gui_kind(&kind, graph, storage, recipes, cfg, zh, is_op)
        };
        self.open_gui_view(host, player, kind, view);
    }

    fn open_gui_view(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        kind: GuiKind,
        view: GuiView,
    ) {
        let uuid = player.uuid();
        let stacks: Vec<Option<mod_api::ItemStack>> = view
            .slots
            .iter()
            .map(|slot| slot.as_ref().and_then(|s| gui_slot_to_horizon_stack(host, s)))
            .collect();
        let title = Text::literal(&view.title);
        match host.open_menu(uuid, view.rows, title, stacks, MenuReplace::CloseFirst) {
            Ok(Some(wid)) => {
                log::info!("[Networks] opened gui menu window={wid} rows={}", view.rows);
                let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
                rt.gui_mgr.open_session(uuid, kind);
                rt.gui_mgr.set_session_window(uuid, wid);
                rt.gui_mgr.set_rendered_view(uuid, view);
            }
            Ok(None) => log::warn!("[Networks] gui open_menu cancelled by another mod"),
            Err(e) => log::warn!("[Networks] gui open_menu failed: {e:?}"),
        }
    }

    fn apply_tool_result(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        result: tools::ToolResult,
        cfg: &NetworksConfig,
    ) {
        let player_uuid = player.uuid();
        let zh = i18n::is_player_zh(player_uuid);
        let outcome = {
            let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
            let NetworksRuntime {
                graph,
                storage,
                crayon_controllers,
                debug_mode,
                ..
            } = &mut *rt;
            let out = tool_runtime::apply_all_tool_effects(
                result,
                graph,
                storage,
                crayon_controllers,
                debug_mode,
                cfg,
            );
            if (!out.dirty_blocks.is_empty()
                || !out.dirty_quantums.is_empty()
                || !out.dirty_drawers.is_empty()
                || !out.clear_world_blocks.is_empty())
                && let Some(db) = rt.db.clone()
            {
                let _ = tick_engine::flush_runtime_to_db(&db, &rt.graph, &rt.storage);
            }
            out
        };

        for msg in outcome.messages {
            let args: Vec<(&str, &str)> = msg
                .args
                .iter()
                .map(|(k, v)| (k.as_str(), v.as_str()))
                .collect();
            let rendered = i18n::fmt_for_player(player_uuid, msg.i18n_key, &args);
            let line = if msg.i18n_key.contains(".error.") {
                text::error("[Networks] ", &rendered)
            } else {
                text::info("[Networks] ", &rendered)
            };
            let _ = player.tell(host, line);
        }
        for coord in outcome.clear_world_blocks {
            let _ = clear_world_block(host, &coord);
        }
        for (key, amt) in outcome.give_items {
            if amt > 0 {
                let _ = give_player_item_key(host, player, &key, amt, zh);
            }
        }
        if let Some(gui) = outcome.open_gui {
            self.render_and_open_kind(host, player, gui, cfg);
        }
    }
}

fn face_delta_to_facing(face: [i32; 3]) -> Facing {
    match face {
        [0, 0, -1] => Facing::North,
        [0, 0, 1] => Facing::South,
        [1, 0, 0] => Facing::East,
        [-1, 0, 0] => Facing::West,
        [0, 1, 0] => Facing::Up,
        [0, -1, 0] => Facing::Down,
        _ => Facing::North,
    }
}

fn send_feedback(host: &mut dyn ServerHost, source: &CommandSource, line: Text) {
    match source {
        CommandSource::Player { player, .. } => {
            let _ = player.tell(host, line);
        }
        _ => {
            eprintln!("[Networks] {line:?}");
        }
    }
}
