use std::collections::HashSet;

use super::commands::TargetedStorageSnapshot;
use super::config::NetworksConfig;
use super::gui::GuiKind;
use super::items::{find_item, to_item_key};
use super::storage::{EnderChannelState, EnderDriveState, StorageRegistry};
use super::tools::{NetworkStatsSummary, ToolEffect, ToolMessage, ToolResult};
use super::topology::{NetworkGraph, NetworkRoot};
use super::types::{
    AccessMode, BlockCoord, ItemKey, ItemRequest, MatchOption, NodeType, SortOrder,
};

/// Structured side-effect summary returned after applying a [`ToolResult`] to the in-memory
/// network graph and storage registry.
#[derive(Clone, Debug, Default)]
pub struct ToolRuntimeOutcome {
    pub messages: Vec<ToolMessage>,
    pub open_gui: Option<GuiKind>,
    pub give_items: Vec<(ItemKey, i64)>,
    pub clear_world_blocks: Vec<BlockCoord>,
    pub dirty_blocks: Vec<BlockCoord>,
    pub dirty_quantums: Vec<BlockCoord>,
    pub dirty_drawers: Vec<BlockCoord>,
    pub debug_toggled: Option<bool>,
}

/// Applies EVERY [`ToolEffect`] emitted by `networks/tools.rs` to the live `NetworkGraph`,
/// `StorageRegistry`, `crayon_controllers`, and `debug_mode`, returning all host-level follow-up
/// actions (messages, GUI opening, item grants, world block clearing, and persistence dirty sets).
pub fn apply_all_tool_effects(
    result: ToolResult,
    graph: &mut NetworkGraph,
    storage: &mut StorageRegistry,
    crayon_controllers: &mut HashSet<BlockCoord>,
    debug_mode: &mut bool,
    cfg: &NetworksConfig,
) -> ToolRuntimeOutcome {
    let _ = debug_mode;
    let mut outcome = ToolRuntimeOutcome {
        messages: result.messages,
        ..ToolRuntimeOutcome::default()
    };

    for effect in result.effects {
        match effect {
            ToolEffect::ToggleParticleHighlight {
                controller,
                enabled,
            } => {
                if enabled {
                    crayon_controllers.insert(controller);
                } else {
                    crayon_controllers.remove(&controller);
                }
            }

            ToolEffect::UpdateMachine { coord, updated } => {
                let mut data = *updated;
                data.coord = coord.clone();
                graph.place_machine(data);
                push_unique(&mut outcome.dirty_blocks, coord);
            }

            ToolEffect::BindWireless {
                transmitter,
                receiver,
            } => {
                graph.set_wireless_link(transmitter.clone(), receiver.clone());
                push_unique(&mut outcome.dirty_blocks, transmitter);
                push_unique(&mut outcome.dirty_blocks, receiver);
            }

            ToolEffect::OpenRemoteGrid {
                grid_coord,
                controller_coord,
            } => {
                let Some(grid_machine) = graph.get_machine(&grid_coord) else {
                    outcome
                        .messages
                        .push(ToolMessage::new("networks.tool.remote_grid_missing"));
                    continue;
                };
                if !matches!(
                    grid_machine.node_type,
                    NodeType::Grid | NodeType::VisualGrid | NodeType::HangingGrid
                ) {
                    outcome
                        .messages
                        .push(ToolMessage::new("networks.tool.remote_grid_missing"));
                    continue;
                }
                let upper_id = grid_machine.item_id.to_ascii_uppercase();
                let custom_amount = grid_machine.custom_amount.clamp(1, 3456);
                let controller = controller_coord
                    .or_else(|| graph.controller_for_node(&grid_coord).cloned())
                    .unwrap_or_else(|| grid_coord.clone());
                if upper_id.contains("CRAFTING") {
                    outcome.open_gui = Some(GuiKind::NetworkCraftingGrid {
                        controller,
                        page: 0,
                        sort: SortOrder::AmountDesc,
                        filter: None,
                        grid_slots: Default::default(),
                        smart_mode: true,
                    });
                } else {
                    let is_new_style =
                        upper_id.contains("NEW_STYLE") || upper_id.contains("ADVANCED");
                    outcome.open_gui = Some(GuiKind::NetworkGrid {
                        controller,
                        page: 0,
                        sort: SortOrder::AmountDesc,
                        filter: None,
                        custom_amount,
                        is_new_style,
                    });
                }
            }

            ToolEffect::HarvestNetworkBlock {
                coord,
                item_id,
                preserved_data,
            } => {
                graph.remove_machine(&coord);
                crayon_controllers.remove(&coord);

                if storage.quantum_storages.remove(&coord).is_some() {
                    push_unique(&mut outcome.dirty_quantums, coord.clone());
                }
                if storage.drawers.remove(&coord).is_some() {
                    push_unique(&mut outcome.dirty_drawers, coord.clone());
                }
                storage.cell_drives.remove(&coord);
                storage.ender_drives.remove(&coord);
                storage.network_cells.remove(&coord);
                storage.simple_chests.remove(&coord);

                push_unique(&mut outcome.clear_world_blocks, coord.clone());
                push_unique(&mut outcome.dirty_blocks, coord);

                let mut key = find_item(&item_id)
                    .map(|def| to_item_key(def, false))
                    .unwrap_or_else(|| ItemKey::custom("minecraft:paper", &item_id, None));
                if !preserved_data.is_null()
                    && let Ok(bytes) = serde_json::to_vec(&preserved_data)
                {
                    key = key.with_nbt(bytes);
                }
                outcome.give_items.push((key, 1));
            }

            ToolEffect::PasteItemFrameTemplate {
                target_coord,
                template,
            } => {
                if let Some(machine) = graph.get_machine_mut(&target_coord) {
                    if machine.template_items.is_empty() {
                        machine.template_items.push(Some(template.clone()));
                    } else {
                        machine.template_items[0] = Some(template.clone());
                    }
                    ensure_extra_object(&mut machine.extra).insert(
                        "item_frame_template".to_string(),
                        serde_json::to_value(&template).unwrap_or(serde_json::Value::Null),
                    );
                    push_unique(&mut outcome.dirty_blocks, target_coord.clone());
                } else if let Some(q) = storage.quantum_storages.get_mut(&target_coord)
                    && q.item.is_none()
                    && !q.locked
                {
                    q.item = Some(template);
                    push_unique(&mut outcome.dirty_quantums, target_coord);
                }
            }

            ToolEffect::ExtractFromStorage { coord, stack } => {
                let req = ItemRequest::new(stack.key.clone(), stack.amount);
                let _ = extract_from_single_storage(&coord, &req, storage, &mut outcome);
            }

            ToolEffect::DepositToStorage { coord, stack } => {
                let accepted = deposit_to_single_storage(
                    &coord,
                    &stack.key,
                    stack.amount,
                    cfg.ban_quantum_in_quantum,
                    storage,
                    &mut outcome,
                );
                let leftover = stack.amount.saturating_sub(accepted);
                if leftover > 0 {
                    outcome.give_items.push((stack.key, leftover));
                }
            }

            ToolEffect::BindChainTargets {
                machine_coord,
                targets,
            } => {
                if let Some(machine) = graph.get_machine_mut(&machine_coord) {
                    let serialized =
                        serde_json::to_value(&targets).unwrap_or_else(|_| serde_json::json!([]));
                    ensure_extra_object(&mut machine.extra)
                        .insert("bound_targets".to_string(), serialized);
                    push_unique(&mut outcome.dirty_blocks, machine_coord);
                }
            }

            ToolEffect::SetEnderDriveChannel { coord, channel_id } => {
                storage
                    .ender_channels
                    .entry(channel_id.clone())
                    .or_insert_with(|| EnderChannelState::new(channel_id.clone()));

                let owner = graph
                    .get_machine(&coord)
                    .and_then(|m| m.owner_uuid.clone());
                storage
                    .ender_drives
                    .entry(coord.clone())
                    .and_modify(|drive| drive.bind_channel(channel_id.clone()))
                    .or_insert_with(|| EnderDriveState::new(Some(channel_id.clone()), owner));

                if let Some(machine) = graph.get_machine_mut(&coord) {
                    ensure_extra_object(&mut machine.extra).insert(
                        "channel_id".to_string(),
                        serde_json::Value::String(channel_id),
                    );
                }
                push_unique(&mut outcome.dirty_blocks, coord);
            }

            ToolEffect::FillContainerFromNetwork {
                controller,
                container_coord,
                template,
                amount,
            } => {
                let requested = i64::from(amount.max(0));
                if requested == 0 {
                    continue;
                }
                let Some(root) = graph
                    .get_or_discover_root_with_limit(&controller, cfg.max_nodes_per_network)
                    .cloned()
                else {
                    continue;
                };
                let access = collect_network_storage_access(graph, &root);

                let before_quantums: Vec<(BlockCoord, i64)> = access
                    .iter()
                    .filter_map(|(c, _)| storage.quantum_storages.get(c).map(|q| (c.clone(), q.amount)))
                    .collect();
                let before_drawers: Vec<(BlockCoord, i64)> = access
                    .iter()
                    .filter_map(|(c, _)| storage.drawers.get(c).map(|d| (c.clone(), d.total_amount())))
                    .collect();

                let withdrawn = storage.network_withdraw(
                    &access,
                    &ItemRequest::new(template.clone(), requested),
                );
                if withdrawn <= 0 {
                    continue;
                }

                let deposited = deposit_to_single_storage(
                    &container_coord,
                    &template,
                    withdrawn,
                    cfg.ban_quantum_in_quantum,
                    storage,
                    &mut outcome,
                );
                let remainder = withdrawn.saturating_sub(deposited);
                if remainder > 0 {
                    let returned = storage.network_deposit(
                        &access,
                        &template,
                        remainder,
                        cfg.ban_quantum_in_quantum,
                    );
                    let unreturned = remainder.saturating_sub(returned);
                    if unreturned > 0 {
                        outcome.give_items.push((template, unreturned));
                    }
                }

                for (c, old_amt) in before_quantums {
                    if storage
                        .quantum_storages
                        .get(&c)
                        .map(|q| q.amount != old_amt)
                        .unwrap_or(false)
                    {
                        push_unique(&mut outcome.dirty_quantums, c);
                    }
                }
                for (c, old_amt) in before_drawers {
                    if storage
                        .drawers
                        .get(&c)
                        .map(|d| d.total_amount() != old_amt)
                        .unwrap_or(false)
                    {
                        push_unique(&mut outcome.dirty_drawers, c);
                    }
                }
            }

            ToolEffect::BindCollectRune {
                player_uuid,
                controller,
                enabled,
            } => {
                if let Some(machine) = graph.get_machine_mut(&controller) {
                    let extra_map = ensure_extra_object(&mut machine.extra);
                    let entry = extra_map
                        .entry("collect_rune_players".to_string())
                        .or_insert_with(|| serde_json::Value::Object(serde_json::Map::new()));
                    if !entry.is_object() {
                        *entry = serde_json::Value::Object(serde_json::Map::new());
                    }
                    if let Some(players) = entry.as_object_mut() {
                        let key = player_uuid.to_string();
                        if enabled {
                            players.insert(key, serde_json::Value::Bool(true));
                        } else {
                            players.remove(&key);
                        }
                    }
                    push_unique(&mut outcome.dirty_blocks, controller);
                }
            }
        }
    }

    outcome
}

/// Builds a [`TargetedStorageSnapshot`] for `/networks storage info|add|reduce` when the player
/// is targeting a Quantum Storage or Networks Drawer at `coord`.
pub fn build_targeted_storage_snapshot(
    coord: &BlockCoord,
    storage: &StorageRegistry,
) -> Option<TargetedStorageSnapshot> {
    if let Some(q) = storage.quantum_storages.get(coord) {
        let item_label = q
            .item
            .as_ref()
            .map(|k| k.searchable_name())
            .unwrap_or_else(|| "Empty".to_string());
        return Some(TargetedStorageSnapshot {
            coord: coord.clone(),
            item_label,
            amount: q.amount,
            limit: q.limit,
            locked: q.locked,
            void_excess: q.void_excess,
        });
    }

    if let Some(d) = storage.drawers.get(coord) {
        let total_amount = d.total_amount();
        let total_limit = d.max_each().saturating_mul(d.max_types() as i64);
        let item_label = match d.slots.len() {
            0 => "Empty".to_string(),
            1 => d.slots[0].key.searchable_name(),
            n => format!("{} (+{} more)", d.slots[0].key.searchable_name(), n - 1),
        };
        return Some(TargetedStorageSnapshot {
            coord: coord.clone(),
            item_label,
            amount: total_amount,
            limit: total_limit,
            locked: d.locked,
            void_excess: d.void_excess,
        });
    }

    None
}

/// Builds a live [`NetworkStatsSummary`] for `/networks inspect` (and probe/crayon tools) by
/// resolving the controller connected to `coord`, discovering its topology, aggregating power,
/// and counting per-network storage units and distinct stored item types.
pub fn build_inspected_network_stats(
    coord: &BlockCoord,
    graph: &mut NetworkGraph,
    storage: &StorageRegistry,
    crayon_controllers: &HashSet<BlockCoord>,
    cfg: &NetworksConfig,
) -> Option<NetworkStatsSummary> {
    let controller = resolve_controller_for_coord(coord, graph, cfg.max_nodes_per_network)?;
    let root = graph
        .get_or_discover_root_with_limit(&controller, cfg.max_nodes_per_network)?
        .clone();
    let (power_stored, power_capacity) = graph.aggregate_network_power(&controller);
    let access = collect_network_storage_access(graph, &root);

    let stored_item_types = storage.network_all_items(&access).len();

    let mut seen_storage: HashSet<BlockCoord> = HashSet::new();
    let mut quantum_count = 0usize;
    let mut drawer_count = 0usize;
    for (sc, _) in &access {
        if seen_storage.insert(sc.clone()) {
            if storage.quantum_storages.contains_key(sc) {
                quantum_count += 1;
            }
            if storage.drawers.contains_key(sc) {
                drawer_count += 1;
            }
        }
    }
    let drive_count = root.cell_drives.len() + root.ender_drives.len();
    let highlight_enabled = crayon_controllers.contains(&controller);

    Some(NetworkStatsSummary {
        controller,
        node_count: root.counted_nodes,
        max_nodes: cfg.max_nodes_per_network,
        power_stored,
        power_capacity,
        stored_item_types,
        quantum_count,
        drawer_count,
        drive_count,
        highlight_enabled,
    })
}

/// Applies `/networks storage add <amount>` (`delta > 0`) or `/networks storage reduce <amount>`
/// (`delta < 0`) to a targeted Quantum Storage or Networks Drawer at `coord`.
///
/// Returns `Some((previous_total, new_total))` if a Quantum Storage or Drawer exists at `coord`,
/// or `None` if `coord` is not a targeted Quantum Storage or Drawer.
pub fn apply_storage_command_mutation(
    coord: &BlockCoord,
    delta: i64,
    storage: &mut StorageRegistry,
) -> Option<(i64, i64)> {
    if let Some(q) = storage.quantum_storages.get_mut(coord) {
        let old_amount = q.amount;
        if delta > 0 {
            if q.item.is_some() {
                q.amount = q.amount.saturating_add(delta).min(q.limit);
            }
        } else if delta < 0 {
            let remove = delta.unsigned_abs().min(q.amount.max(0) as u64) as i64;
            q.amount = q.amount.saturating_sub(remove).max(0);
            if q.amount == 0 && !q.locked {
                q.item = None;
            }
        }
        return Some((old_amount, q.amount));
    }

    if let Some(d) = storage.drawers.get_mut(coord) {
        let old_total = d.total_amount();
        if delta > 0 {
            let max_each = d.max_each();
            let mut remaining = delta;
            for slot in &mut d.slots {
                if remaining <= 0 {
                    break;
                }
                let space = (max_each - slot.amount).max(0);
                let add = remaining.min(space);
                slot.amount += add;
                remaining -= add;
            }
        } else if delta < 0 {
            let mut to_remove: u64 = delta.unsigned_abs();
            for slot in &mut d.slots {
                if to_remove == 0 {
                    break;
                }
                let avail = slot.amount.max(0) as u64;
                let take = to_remove.min(avail) as i64;
                slot.amount -= take;
                to_remove -= take as u64;
            }
            if !d.locked {
                d.slots.retain(|s| s.amount > 0);
            }
        }
        return Some((old_total, d.total_amount()));
    }

    None
}

// ---------------------------------------------------------------------------
// Internal Helpers
// ---------------------------------------------------------------------------

fn push_unique(list: &mut Vec<BlockCoord>, coord: BlockCoord) {
    if !list.contains(&coord) {
        list.push(coord);
    }
}

fn ensure_extra_object(
    extra: &mut serde_json::Value,
) -> &mut serde_json::Map<String, serde_json::Value> {
    if !extra.is_object() {
        *extra = serde_json::Value::Object(serde_json::Map::new());
    }
    extra.as_object_mut().expect("extra ensured to be object")
}

fn collect_network_storage_access(
    graph: &NetworkGraph,
    root: &NetworkRoot,
) -> Vec<(BlockCoord, AccessMode)> {
    super::tick_engine::collect_storage_access(graph, root)
}

fn resolve_controller_for_coord(
    coord: &BlockCoord,
    graph: &mut NetworkGraph,
    max_nodes: usize,
) -> Option<BlockCoord> {
    if graph
        .get_machine(coord)
        .map(|m| m.node_type == NodeType::Controller)
        .unwrap_or(false)
    {
        return Some(coord.clone());
    }

    if let Some(ctrl) = graph.controller_for_node(coord).cloned() {
        return Some(ctrl);
    }

    let controllers = graph.controllers();
    for ctrl in controllers {
        if let Some(root) = graph.get_or_discover_root_with_limit(&ctrl, max_nodes).cloned() {
            if root.contains(coord) {
                return Some(ctrl);
            }
            let access = collect_network_storage_access(graph, &root);
            if access.iter().any(|(sc, _)| sc == coord) {
                return Some(ctrl);
            }
        }
    }

    None
}

fn extract_from_single_storage(
    coord: &BlockCoord,
    req: &ItemRequest,
    storage: &mut StorageRegistry,
    outcome: &mut ToolRuntimeOutcome,
) -> i64 {
    if req.amount <= 0 {
        return 0;
    }

    if let Some(q) = storage.quantum_storages.get_mut(coord) {
        let taken = q.withdraw(req);
        if taken > 0 {
            push_unique(&mut outcome.dirty_quantums, coord.clone());
        }
        return taken;
    }

    if let Some(d) = storage.drawers.get_mut(coord) {
        let taken = d.withdraw(req);
        if taken > 0 {
            push_unique(&mut outcome.dirty_drawers, coord.clone());
        }
        return taken;
    }

    let cell_uuids = storage.drive_cell_uuids(coord);
    if !cell_uuids.is_empty() {
        let mut remaining = req.amount;
        for uuid in cell_uuids {
            if remaining <= 0 {
                break;
            }
            if let Some(cell) = storage.cells.get_mut(&uuid) {
                let sub = ItemRequest::new(req.key.clone(), remaining).with_match(req.match_option);
                remaining -= cell.withdraw(&sub);
            }
        }
        return req.amount - remaining;
    }

    if let Some(nc) = storage.network_cells.get_mut(coord) {
        return nc.withdraw(req);
    }

    if let Some(sc) = storage.simple_chests.get_mut(coord) {
        return sc.withdraw(req);
    }

    if let Some(vc) = storage.vanilla_containers.get_mut(coord) {
        return vc.withdraw(req);
    }

    0
}

fn deposit_to_single_storage(
    coord: &BlockCoord,
    key: &ItemKey,
    amount: i64,
    ban_quantum_in_quantum: bool,
    storage: &mut StorageRegistry,
    outcome: &mut ToolRuntimeOutcome,
) -> i64 {
    if amount <= 0 {
        return 0;
    }

    if let Some(q) = storage.quantum_storages.get_mut(coord) {
        let accepted = q.deposit(key, amount, MatchOption::Exact, ban_quantum_in_quantum);
        if accepted > 0 {
            push_unique(&mut outcome.dirty_quantums, coord.clone());
        }
        return accepted;
    }

    if let Some(d) = storage.drawers.get_mut(coord) {
        let accepted = d.deposit(key, amount, MatchOption::Exact);
        if accepted > 0 {
            push_unique(&mut outcome.dirty_drawers, coord.clone());
        }
        return accepted;
    }

    let cell_uuids = storage.drive_cell_uuids(coord);
    if !cell_uuids.is_empty() {
        let mut remaining = amount;
        for uuid in cell_uuids {
            if remaining <= 0 {
                break;
            }
            if let Some(cell) = storage.cells.get_mut(&uuid) {
                remaining -= cell.deposit(key, remaining, MatchOption::Exact);
            }
        }
        return amount - remaining;
    }

    if let Some(nc) = storage.network_cells.get_mut(coord) {
        return nc.deposit(key, amount, MatchOption::Exact);
    }

    if let Some(sc) = storage.simple_chests.get_mut(coord) {
        return sc.deposit(key, amount, MatchOption::Exact);
    }

    if let Some(vc) = storage.vanilla_containers.get_mut(coord) {
        return vc.deposit(key, amount, MatchOption::Exact);
    }

    0
}

// ---------------------------------------------------------------------------
// Unit Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::storage::{
        CellDriveState, DrawerState, QuantumStorageState, StorageUnitType, VanillaContainerSnapshot,
    };
    use super::super::types::{Facing, NetworkMachineData, StoredItemStack};

    fn ow(x: i32, y: i32, z: i32) -> BlockCoord {
        BlockCoord::new("minecraft:overworld", x, y, z)
    }

    #[test]
    fn apply_all_tool_effects_handles_every_variant_exhaustively() {
        let cfg = NetworksConfig::default();
        let mut graph = NetworkGraph::new();
        let mut storage = StorageRegistry::new();
        let mut crayons = HashSet::new();
        let mut debug_mode = false;

        let ctrl_coord = ow(0, 64, 0);
        let mon_coord = ow(1, 64, 0);
        let q_coord = ow(2, 64, 0);
        let grid_coord = ow(0, 64, 1);
        let tx_coord = ow(0, 64, 2);
        let rx_coord = ow(10, 64, 2);
        let chain_coord = ow(0, 64, 3);
        let ender_coord = ow(0, 64, 4);
        let harvest_coord = ow(0, 64, 5);
        let container_coord = ow(5, 64, 5);

        graph.place_machine(NetworkMachineData::new(
            ctrl_coord.clone(),
            "NTW_CONTROLLER",
            NodeType::Controller,
        ));
        let mut monitor = NetworkMachineData::new(
            mon_coord.clone(),
            "NTW_STORAGE_MONITOR",
            NodeType::StorageMonitor,
        );
        monitor.facing = Facing::East; // points from (1,64,0) -> (2,64,0)
        graph.place_machine(monitor);
        graph.place_machine(NetworkMachineData::new(
            grid_coord.clone(),
            "NTW_GRID",
            NodeType::Grid,
        ));
        graph.place_machine(NetworkMachineData::new(
            tx_coord.clone(),
            "NTW_WIRELESS_TRANSMITTER",
            NodeType::WirelessTransmitter,
        ));
        graph.place_machine(NetworkMachineData::new(
            rx_coord.clone(),
            "NTW_WIRELESS_RECEIVER",
            NodeType::WirelessReceiver,
        ));
        graph.place_machine(NetworkMachineData::new(
            chain_coord.clone(),
            "NTW_EXPANSION_CHAIN_PUSHER",
            NodeType::ChainPusher,
        ));
        graph.place_machine(NetworkMachineData::new(
            ender_coord.clone(),
            "NTW_EXPANSION_ENDER_DRIVE",
            NodeType::EnderDrive,
        ));
        graph.place_machine(NetworkMachineData::new(
            harvest_coord.clone(),
            "NTW_QUANTUM_STORAGE_1",
            NodeType::QuantumStorage,
        ));

        let diamond = ItemKey::vanilla("minecraft:diamond");
        let iron = ItemKey::vanilla("minecraft:iron_ingot");

        let mut qs = QuantumStorageState::new(4096, false);
        qs.deposit(&diamond, 200, MatchOption::Exact, false);
        storage.quantum_storages.insert(q_coord.clone(), qs);
        storage
            .quantum_storages
            .insert(harvest_coord.clone(), QuantumStorageState::new(4096, false));
        storage
            .vanilla_containers
            .insert(container_coord.clone(), VanillaContainerSnapshot::new(27));

        let mut updated_monitor = graph.get_machine(&mon_coord).unwrap().clone();
        updated_monitor.max_distance = 48;

        let result = ToolResult {
            success: true,
            messages: vec![ToolMessage::new("networks.tool.crayon_enabled")],
            updated_tool_data: None,
            effects: vec![
                ToolEffect::ToggleParticleHighlight {
                    controller: ctrl_coord.clone(),
                    enabled: true,
                },
                ToolEffect::UpdateMachine {
                    coord: mon_coord.clone(),
                    updated: Box::new(updated_monitor),
                },
                ToolEffect::BindWireless {
                    transmitter: tx_coord.clone(),
                    receiver: rx_coord.clone(),
                },
                ToolEffect::OpenRemoteGrid {
                    grid_coord: grid_coord.clone(),
                    controller_coord: Some(ctrl_coord.clone()),
                },
                ToolEffect::HarvestNetworkBlock {
                    coord: harvest_coord.clone(),
                    item_id: "NTW_QUANTUM_STORAGE_1".to_string(),
                    preserved_data: serde_json::json!({ "amount": 0 }),
                },
                ToolEffect::PasteItemFrameTemplate {
                    target_coord: mon_coord.clone(),
                    template: iron.clone(),
                },
                ToolEffect::ExtractFromStorage {
                    coord: q_coord.clone(),
                    stack: StoredItemStack::new(diamond.clone(), 50),
                },
                ToolEffect::DepositToStorage {
                    coord: q_coord.clone(),
                    stack: StoredItemStack::new(diamond.clone(), 10),
                },
                ToolEffect::BindChainTargets {
                    machine_coord: chain_coord.clone(),
                    targets: vec![ow(1, 64, 3), ow(2, 64, 3)],
                },
                ToolEffect::SetEnderDriveChannel {
                    coord: ender_coord.clone(),
                    channel_id: "alpha".to_string(),
                },
                ToolEffect::FillContainerFromNetwork {
                    controller: ctrl_coord.clone(),
                    container_coord: container_coord.clone(),
                    template: diamond.clone(),
                    amount: 32,
                },
                ToolEffect::BindCollectRune {
                    player_uuid: 0xABCD,
                    controller: ctrl_coord.clone(),
                    enabled: true,
                },
            ],
        };

        let outcome = apply_all_tool_effects(
            result,
            &mut graph,
            &mut storage,
            &mut crayons,
            &mut debug_mode,
            &cfg,
        );

        assert_eq!(outcome.messages.len(), 1);
        assert!(crayons.contains(&ctrl_coord));
        assert_eq!(graph.get_machine(&mon_coord).unwrap().max_distance, 48);
        assert_eq!(graph.wireless_links.get(&tx_coord), Some(&rx_coord));
        assert!(matches!(
            outcome.open_gui,
            Some(GuiKind::NetworkGrid { ref controller, .. }) if controller == &ctrl_coord
        ));
        assert!(graph.get_machine(&harvest_coord).is_none());
        assert!(!storage.quantum_storages.contains_key(&harvest_coord));
        assert!(outcome.clear_world_blocks.contains(&harvest_coord));
        assert_eq!(outcome.give_items.len(), 1);
        assert_eq!(
            outcome.give_items[0].0.custom_item_id.as_deref(),
            Some("NTW_QUANTUM_STORAGE_1")
        );
        assert!(!outcome.give_items[0].0.nbt_bytes.is_empty());

        // PasteItemFrameTemplate updated monitor template_items[0]
        assert_eq!(
            graph.get_machine(&mon_coord).unwrap().template_items[0],
            Some(iron)
        );

        // Quantum storage started at 200, -50 (Extract) +10 (Deposit) -32 (FillContainer) = 128
        assert_eq!(storage.quantum_storages.get(&q_coord).unwrap().amount, 128);
        assert_eq!(
            storage
                .vanilla_containers
                .get(&container_coord)
                .unwrap()
                .count_of(&diamond, MatchOption::Exact),
            32
        );
        assert!(outcome.dirty_quantums.contains(&q_coord));
        assert!(outcome.dirty_quantums.contains(&harvest_coord));

        // BindChainTargets stored targets in machine.extra
        let chain_extra = &graph.get_machine(&chain_coord).unwrap().extra["bound_targets"];
        assert_eq!(chain_extra.as_array().unwrap().len(), 2);

        // SetEnderDriveChannel updated storage & machine.extra
        assert_eq!(
            storage
                .ender_drives
                .get(&ender_coord)
                .unwrap()
                .channel_id
                .as_deref(),
            Some("alpha")
        );
        assert!(storage.ender_channels.contains_key("alpha"));
        assert_eq!(
            graph.get_machine(&ender_coord).unwrap().extra["channel_id"],
            serde_json::Value::String("alpha".to_string())
        );

        // BindCollectRune stored player UUID on controller
        assert_eq!(
            graph.get_machine(&ctrl_coord).unwrap().extra["collect_rune_players"]
                [0xABCDu128.to_string()],
            serde_json::Value::Bool(true)
        );
    }

    #[test]
    fn storage_command_mutations_and_snapshots_work_for_quantum_and_drawer() {
        let mut storage = StorageRegistry::new();
        let q_coord = ow(10, 64, 10);
        let d_coord = ow(11, 64, 10);
        let empty_coord = ow(99, 64, 99);

        let diamond = ItemKey::vanilla("minecraft:diamond");
        let gold = ItemKey::vanilla("minecraft:gold_ingot");

        let mut q = QuantumStorageState::new(1000, false);
        q.deposit(&diamond, 100, MatchOption::Exact, false);
        storage.quantum_storages.insert(q_coord.clone(), q);

        let mut d = DrawerState::new(StorageUnitType::Tiny); // max_each = 256
        d.deposit(&diamond, 100, MatchOption::Exact);
        d.deposit(&gold, 50, MatchOption::Exact);
        storage.drawers.insert(d_coord.clone(), d);

        // Snapshots
        let q_snap = build_targeted_storage_snapshot(&q_coord, &storage).unwrap();
        assert_eq!(q_snap.amount, 100);
        assert_eq!(q_snap.limit, 1000);
        assert_eq!(q_snap.item_label, "diamond");

        let d_snap = build_targeted_storage_snapshot(&d_coord, &storage).unwrap();
        assert_eq!(d_snap.amount, 150);
        assert_eq!(d_snap.limit, 256 * 32);
        assert!(d_snap.item_label.contains("+1 more"));

        assert!(build_targeted_storage_snapshot(&empty_coord, &storage).is_none());

        // Quantum add (clamped to limit) & reduce (clears unlocked item at 0)
        assert_eq!(
            apply_storage_command_mutation(&q_coord, 500, &mut storage),
            Some((100, 600))
        );
        assert_eq!(
            apply_storage_command_mutation(&q_coord, 9999, &mut storage),
            Some((600, 1000))
        );
        assert_eq!(
            apply_storage_command_mutation(&q_coord, -1500, &mut storage),
            Some((1000, 0))
        );
        assert!(storage.quantum_storages.get(&q_coord).unwrap().item.is_none());

        // Drawer add across slots & reduce
        assert_eq!(
            apply_storage_command_mutation(&d_coord, 200, &mut storage),
            Some((150, 350))
        );
        assert_eq!(
            apply_storage_command_mutation(&d_coord, -300, &mut storage),
            Some((350, 50))
        );
        assert_eq!(storage.drawers.get(&d_coord).unwrap().slots.len(), 1);

        // Non-storage returns None
        assert_eq!(
            apply_storage_command_mutation(&empty_coord, 10, &mut storage),
            None
        );
    }

    #[test]
    fn build_inspected_network_stats_aggregates_nodes_power_and_storage() {
        let cfg = NetworksConfig::default();
        let mut graph = NetworkGraph::new();
        let mut storage = StorageRegistry::new();
        let mut crayons = HashSet::new();

        let ctrl = ow(0, 70, 0);
        let power = ow(0, 70, 1);
        let mon = ow(1, 70, 0);
        let q_pos = ow(2, 70, 0);
        let drive = ow(0, 70, -1);

        graph.place_machine(NetworkMachineData::new(
            ctrl.clone(),
            "NTW_CONTROLLER",
            NodeType::Controller,
        ));
        let mut pn = NetworkMachineData::new(power.clone(), "NTW_POWER_NODE_1", NodeType::PowerNode);
        pn.power_stored = 2_500;
        pn.power_capacity = 10_000;
        graph.place_machine(pn);

        let mut sm = NetworkMachineData::new(
            mon.clone(),
            "NTW_STORAGE_MONITOR",
            NodeType::StorageMonitor,
        );
        sm.facing = Facing::East;
        graph.place_machine(sm);

        graph.place_machine(NetworkMachineData::new(
            drive.clone(),
            "NTW_EXPANSION_CELL_DRIVE",
            NodeType::CellDrive,
        ));
        storage
            .cell_drives
            .insert(drive.clone(), CellDriveState::new(None));

        let mut qs = QuantumStorageState::new(4096, false);
        qs.deposit(
            &ItemKey::vanilla("minecraft:emerald"),
            64,
            MatchOption::Exact,
            false,
        );
        storage.quantum_storages.insert(q_pos.clone(), qs);
        crayons.insert(ctrl.clone());

        let stats =
            build_inspected_network_stats(&mon, &mut graph, &storage, &crayons, &cfg).unwrap();
        assert_eq!(stats.controller, ctrl);
        assert_eq!(stats.node_count, 4);
        assert_eq!(stats.power_stored, 2_500);
        assert_eq!(stats.power_capacity, 10_000);
        assert_eq!(stats.stored_item_types, 1);
        assert_eq!(stats.quantum_count, 1);
        assert_eq!(stats.drawer_count, 0);
        assert_eq!(stats.drive_count, 1);
        assert!(stats.highlight_enabled);

        assert!(
            build_inspected_network_stats(&ow(99, 70, 99), &mut graph, &storage, &crayons, &cfg)
                .is_none()
        );
    }
}
