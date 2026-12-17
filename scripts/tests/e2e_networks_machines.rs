//! Module E2E: Pure-Rust NetworksExpansion Machines, Chain Transport, Crafting & Assembly,
//! Vanilla Chest GUIs (with Pinyin Search & Chat Input), All 18+ Tools, and Commands / Tab Completion.

use std::collections::{BTreeMap, HashMap};

use akai::modules::networks::cargo::{
    ADVANCED_TRANSFER_LIMIT, BASIC_TRANSFER_LIMIT, BidirectionalTickState,
    CHAIN_DEFAULT_BASE_DISTANCE, CHAIN_DEFAULT_MAX_DISTANCE, CONTROL_REQUIRED_POWER,
    ChainMachineKind, ChainTransportEngine, DueLane, DueMachineState, GrabberConfig,
    LineTraversalRule, NetworkAccess, OFFSETTER_MAX_OFFSET, OffsetterState,
    PLUS_TRANSFER_DEFAULT_POWER, PusherConfig, WorldContainerAccess, effective_target_coord,
    tick_advanced_export, tick_advanced_greedy_block, tick_advanced_import, tick_advanced_purger,
    tick_advanced_vacuum, tick_bidirectional_transfer, tick_control_v, tick_control_x,
    tick_due_machine, tick_due_machine_with_network, tick_export, tick_grabber, tick_greedy_block,
    tick_import, tick_offsetter, tick_purger, tick_pusher, tick_smart_grabber, tick_vacuum,
};
use akai::modules::networks::commands::{
    ADMIN_SUBCOMMANDS, CatalogItemInfo, CommandAction, CommandContext, NETWORKS_COMMAND_ALIASES,
    NetworksCommand, PLAYER_SUBCOMMANDS, RuntimeStatusSnapshot, StorageSubcommand,
    TargetedStorageSnapshot, execute_command, parse_command_line, suggest_arguments,
    suggest_item_ids, suggest_subcommands,
};
use akai::modules::networks::crafting::{
    AssemblyCardData, AssemblyDriveState, AssemblyWorkshopState, AutoCraftOutcome,
    AutoCrafterState, BLUEPRINT_ENCODE_POWER_COST, CraftLimit, CraftingNetworkAccess,
    CraftingRecipe, DrawerData, DrawerTier, FacingPreset, FacingPresetterState, ItemDiffField,
    RecipeRegistry, SmartCraftingGrid, apply_facing_preset, decode_blueprint, diff_items,
    encode_blueprint, encode_blueprint_with_network, read_facing_preset, tick_auto_crafter,
    upgrade_storage_unit,
};
use akai::modules::networks::gui::{
    CargoMachineSnapshot, CellDriveSnapshot, CellSlotSummary, ChatInputResult, ClickType,
    CraftingGridSnapshot, DrawerSnapshot, GridSearchEngine, GridSnapshot, GuiAction, GuiKind,
    GuiSessionManager, GuideCatalog, ItemFlowSnapshot, PendingChatInput, QuantumStorageSnapshot,
    render_cargo_machine, render_cell_drive, render_crafting_grid, render_expansion_guide,
    render_item_flow_viewer, render_network_grid, render_networks_drawer, render_quantum_storage,
    to_pinyin_full_and_initials,
};
use akai::modules::networks::tools::{
    NetworkStatsSummary, ToolData, ToolEffect, ToolInteractionContext, ToolKind,
    collect_rune_target, handle_tool_use,
};
use akai::modules::networks::types::{
    BlockCoord, CraftType, Facing, FilterMode, ItemFlowRecord, ItemKey, ItemRequest,
    MatchOption, NetworkMachineData, NodeType, SortOrder, StoredItemStack, TransferDirection,
    WorkMode,
};

// ============================================================================
// Shared Test Doubles for Cargo & Crafting Traits
// ============================================================================

#[derive(Default)]
struct TestNetwork {
    storage: Vec<StoredItemStack>,
    power: i64,
    capacity_limit: Option<i64>,
    flow_log: Vec<(ItemKey, i64)>,
    fail_withdraw_for: Option<ItemKey>,
}

impl TestNetwork {
    fn with_power(power: i64) -> Self {
        Self {
            power,
            ..Self::default()
        }
    }

    fn seed(&mut self, key: ItemKey, amount: i64) {
        if let Some(entry) = self.storage.iter_mut().find(|s| s.key == key) {
            entry.amount += amount;
        } else {
            self.storage.push(StoredItemStack::new(key, amount));
        }
    }

    fn amount_of(&self, key: &ItemKey) -> i64 {
        self.storage
            .iter()
            .filter(|s| &s.key == key)
            .map(|s| s.amount)
            .sum()
    }

    fn total_stored(&self) -> i64 {
        self.storage.iter().map(|s| s.amount).sum()
    }
}

impl NetworkAccess for TestNetwork {
    fn deposit_item(&mut self, key: &ItemKey, amount: i64) -> i64 {
        if amount <= 0 {
            return 0;
        }
        let accepted = if let Some(cap) = self.capacity_limit {
            let free = (cap - self.total_stored()).max(0);
            amount.min(free)
        } else {
            amount
        };
        if accepted > 0 {
            self.seed(key.clone(), accepted);
        }
        accepted
    }

    fn withdraw_item(&mut self, req: &ItemRequest) -> i64 {
        if req.amount <= 0 {
            return 0;
        }
        let mut remaining = req.amount;
        let mut taken = 0i64;
        for entry in &mut self.storage {
            if remaining == 0 {
                break;
            }
            if entry.amount > 0 && entry.key.matches(&req.key, req.match_option) {
                let take = entry.amount.min(remaining);
                entry.amount -= take;
                remaining -= take;
                taken += take;
            }
        }
        self.storage.retain(|s| s.amount > 0);
        taken
    }

    fn count_item(&self, key: &ItemKey, match_opt: MatchOption) -> i64 {
        self.storage
            .iter()
            .filter(|s| s.key.matches(key, match_opt))
            .map(|s| s.amount)
            .sum()
    }

    fn consume_power(&mut self, amount: i64) -> bool {
        if amount <= 0 {
            return true;
        }
        if self.power >= amount {
            self.power -= amount;
            true
        } else {
            false
        }
    }

    fn record_flow(&mut self, key: &ItemKey, delta: i64) {
        self.flow_log.push((key.clone(), delta));
    }
}

impl CraftingNetworkAccess for TestNetwork {
    fn count_item(&self, key: &ItemKey) -> i64 {
        self.amount_of(key)
    }

    fn withdraw_item(&mut self, key: &ItemKey, amount: i64) -> i64 {
        if self.fail_withdraw_for.as_ref() == Some(key) {
            return 0;
        }
        let req = ItemRequest::new(key.clone(), amount);
        <Self as NetworkAccess>::withdraw_item(self, &req)
    }

    fn deposit_item(&mut self, stack: StoredItemStack) -> i64 {
        <Self as NetworkAccess>::deposit_item(self, &stack.key, stack.amount)
    }

    fn consume_power(&mut self, amount: i64) -> bool {
        <Self as NetworkAccess>::consume_power(self, amount)
    }

    fn available_capacity(&self, _key: &ItemKey) -> i64 {
        match self.capacity_limit {
            Some(cap) => (cap - self.total_stored()).max(0),
            None => i64::MAX,
        }
    }
}

#[derive(Default)]
struct TestContainer {
    items: Vec<StoredItemStack>,
    capacity: Option<i64>,
}

impl TestContainer {
    fn total(&self) -> i64 {
        self.items.iter().map(|s| s.amount).sum()
    }

    fn amount_of(&self, key: &ItemKey) -> i64 {
        self.items
            .iter()
            .filter(|s| &s.key == key)
            .map(|s| s.amount)
            .sum()
    }
}

#[derive(Default)]
struct TestWorld {
    containers: BTreeMap<BlockCoord, TestContainer>,
    drops: Vec<(BlockCoord, StoredItemStack)>,
    placed_blocks: HashMap<BlockCoord, ItemKey>,
    obstructed_blocks: HashMap<BlockCoord, bool>,
}

impl TestWorld {
    fn add_container(&mut self, coord: BlockCoord, items: Vec<StoredItemStack>) {
        self.containers.insert(
            coord,
            TestContainer {
                items,
                capacity: None,
            },
        );
    }

    fn add_capped_container(&mut self, coord: BlockCoord, capacity: i64) {
        self.containers.insert(
            coord,
            TestContainer {
                items: Vec::new(),
                capacity: Some(capacity),
            },
        );
    }

    fn container_amount(&self, coord: &BlockCoord, key: &ItemKey) -> i64 {
        self.containers
            .get(coord)
            .map(|c| c.amount_of(key))
            .unwrap_or(0)
    }
}

impl WorldContainerAccess for TestWorld {
    fn has_container(&self, coord: &BlockCoord) -> bool {
        self.containers.contains_key(coord)
    }

    fn list_container_items(&self, coord: &BlockCoord) -> Vec<StoredItemStack> {
        self.containers
            .get(coord)
            .map(|c| c.items.iter().filter(|s| !s.is_empty()).cloned().collect())
            .unwrap_or_default()
    }

    fn extract_from_container(
        &mut self,
        coord: &BlockCoord,
        filter: Option<&ItemKey>,
        match_opt: MatchOption,
        max_amount: i64,
        blacklist: &[ItemKey],
    ) -> Option<StoredItemStack> {
        if max_amount <= 0 {
            return None;
        }
        let container = self.containers.get_mut(coord)?;
        for stack in &mut container.items {
            if stack.is_empty() {
                continue;
            }
            if blacklist.iter().any(|b| stack.key.matches(b, match_opt)) {
                continue;
            }
            if let Some(f) = filter
                && !stack.key.matches(f, match_opt)
            {
                continue;
            }
            let take = stack.amount.min(max_amount);
            stack.amount -= take;
            let key = stack.key.clone();
            container.items.retain(|s| !s.is_empty());
            return Some(StoredItemStack::new(key, take));
        }
        None
    }

    fn insert_into_container(&mut self, coord: &BlockCoord, key: &ItemKey, amount: i64) -> i64 {
        if amount <= 0 {
            return 0;
        }
        let Some(container) = self.containers.get_mut(coord) else {
            return 0;
        };
        let accepted = if let Some(cap) = container.capacity {
            let free = (cap - container.total()).max(0);
            amount.min(free)
        } else {
            amount
        };
        if accepted > 0 {
            if let Some(existing) = container.items.iter_mut().find(|s| &s.key == key) {
                existing.amount += accepted;
            } else {
                container.items.push(StoredItemStack::new(key.clone(), accepted));
            }
        }
        accepted
    }

    fn collect_dropped_items(
        &mut self,
        center: &BlockCoord,
        radius: i32,
        max_stacks: usize,
    ) -> Vec<StoredItemStack> {
        let mut collected = Vec::new();
        let mut remaining = Vec::new();
        let r_i64 = i64::from(radius);
        for (pos, stack) in self.drops.drain(..) {
            let in_range = pos.dim == center.dim
                && (i64::from(pos.x) - i64::from(center.x)).abs() <= r_i64
                && (i64::from(pos.y) - i64::from(center.y)).abs() <= r_i64
                && (i64::from(pos.z) - i64::from(center.z)).abs() <= r_i64;
            if in_range && collected.len() < max_stacks {
                collected.push(stack);
            } else {
                remaining.push((pos, stack));
            }
        }
        self.drops = remaining;
        collected
    }

    fn cut_block(&mut self, coord: &BlockCoord) -> Option<ItemKey> {
        self.placed_blocks.remove(coord)
    }

    fn paste_block(&mut self, coord: &BlockCoord, key: &ItemKey) -> bool {
        if *self.obstructed_blocks.get(coord).unwrap_or(&false)
            || self.placed_blocks.contains_key(coord)
        {
            return false;
        }
        self.placed_blocks.insert(coord.clone(), key.clone());
        true
    }
}

fn ow(x: i32, y: i32, z: i32) -> BlockCoord {
    BlockCoord::new("minecraft:overworld", x, y, z)
}

// ============================================================================
// 1. Cargo Point & Line Transfers (Basic & Advanced)
// ============================================================================

#[test]
fn cargo_point_and_line_transfers_basic_and_advanced() {
    let diamond = ItemKey::vanilla("minecraft:diamond");
    let iron = ItemKey::vanilla("minecraft:iron_ingot");
    let gold = ItemKey::vanilla("minecraft:gold_ingot");
    let cobble = ItemKey::vanilla("minecraft:cobblestone");
    let emerald = ItemKey::vanilla("minecraft:emerald");

    // --- 1a. Import & AdvancedImport ---
    {
        let mut net = TestNetwork::with_power(10_000);
        let mut world = TestWorld::default();
        let mut imp = NetworkMachineData::new(ow(0, 64, 0), "NTW_IMPORT", NodeType::Import);
        let mut slots = vec![Some(StoredItemStack::new(diamond.clone(), 40))];
        let stats = tick_import(&mut imp, &mut slots, &mut net, &mut world);
        assert_eq!(stats.items_grabbed, 40);
        assert_eq!(net.amount_of(&diamond), 40);
        assert!(slots[0].is_none());

        // AdvancedImport with Blacklist skips cobblestone, imports iron
        let mut adv_imp =
            NetworkMachineData::new(ow(1, 64, 0), "NTW_ADVANCED_IMPORT", NodeType::AdvancedImport);
        adv_imp.filter_mode = FilterMode::Blacklist;
        adv_imp.template_items = vec![Some(cobble.clone())];
        let mut adv_slots = vec![
            Some(StoredItemStack::new(cobble.clone(), 32)),
            Some(StoredItemStack::new(iron.clone(), 200)),
        ];
        let stats2 = tick_advanced_import(&mut adv_imp, &mut adv_slots, &mut net, &mut world);
        assert_eq!(stats2.items_grabbed, 200);
        assert_eq!(net.amount_of(&iron), 200);
        assert_eq!(net.amount_of(&cobble), 0);
        assert_eq!(adv_slots[0].as_ref().unwrap().amount, 32);
    }

    // --- 1b. Export & AdvancedExport ---
    {
        let mut net = TestNetwork::with_power(10_000);
        net.seed(gold.clone(), 500);
        let mut world = TestWorld::default();

        let mut exp = NetworkMachineData::new(ow(0, 64, 0), "NTW_EXPORT", NodeType::Export);
        exp.template_items = vec![Some(gold.clone())];
        let mut out_slots = vec![None];
        let stats = tick_export(&mut exp, &mut out_slots, &mut net, &mut world);
        assert_eq!(stats.items_pushed, BASIC_TRANSFER_LIMIT);
        assert_eq!(out_slots[0].as_ref().unwrap().amount, BASIC_TRANSFER_LIMIT);

        net.seed(iron.clone(), 200);
        let mut adv_exp =
            NetworkMachineData::new(ow(2, 64, 0), "NTW_ADVANCED_EXPORT", NodeType::AdvancedExport);
        adv_exp.template_items = vec![Some(gold.clone()), Some(iron.clone())];
        let mut adv_out = vec![None, None, None];
        let stats2 = tick_advanced_export(&mut adv_exp, &mut adv_out, &mut net, &mut world);
        assert_eq!(stats2.items_pushed, 128);
        assert_eq!(net.amount_of(&gold), 500 - 64 - 64);
        assert_eq!(net.amount_of(&iron), 200 - 64);
    }

    // --- 1c. Pusher, MorePusher (2 templates), BestPusher (9 templates) ---
    {
        let mut net = TestNetwork::with_power(10_000);
        let mut world = TestWorld::default();
        let target = ow(1, 64, 0);
        world.add_container(target.clone(), vec![]);

        let items: Vec<ItemKey> = (0..9)
            .map(|i| ItemKey::vanilla(format!("minecraft:wool_{i}")))
            .collect();
        for k in &items {
            net.seed(k.clone(), 100);
        }

        let mut basic_pusher = NetworkMachineData::new(ow(0, 64, 0), "NTW_PUSHER", NodeType::Pusher);
        basic_pusher.facing = Facing::East;
        basic_pusher.template_items = items.iter().cloned().map(Some).collect();
        assert_eq!(PusherConfig::from_machine(&basic_pusher).max_templates, 1);
        let s1 = tick_pusher(&mut basic_pusher, &mut net, &mut world);
        assert_eq!(s1.items_pushed, 64);

        let mut more_pusher =
            NetworkMachineData::new(ow(0, 64, 0), "NTW_MORE_PUSHER", NodeType::Pusher);
        more_pusher.facing = Facing::East;
        more_pusher.template_items = items.iter().cloned().map(Some).collect();
        assert_eq!(PusherConfig::from_machine(&more_pusher).max_templates, 2);
        let s2 = tick_pusher(&mut more_pusher, &mut net, &mut world);
        assert_eq!(s2.items_pushed, 36 + 64); // 36 remaining of wool_0 + 64 of wool_1

        let mut best_pusher =
            NetworkMachineData::new(ow(0, 64, 0), "NTW_BEST_PUSHER", NodeType::Pusher);
        best_pusher.facing = Facing::East;
        best_pusher.template_items = items.iter().cloned().map(Some).collect();
        assert_eq!(PusherConfig::from_machine(&best_pusher).max_templates, 9);
        let s3 = tick_pusher(&mut best_pusher, &mut net, &mut world);
        assert!(s3.items_pushed >= 7 * 64);
    }

    // --- 1d. Grabber, Whitelisted/Blacklisted Grabber, SmartGrabber ---
    {
        let mut net = TestNetwork::with_power(10_000);
        let mut world = TestWorld::default();
        let chest = ow(1, 64, 0);
        world.add_container(
            chest.clone(),
            vec![
                StoredItemStack::new(cobble.clone(), 100),
                StoredItemStack::new(diamond.clone(), 50),
                StoredItemStack::new(emerald.clone(), 200),
            ],
        );

        // Whitelisted grabber pulls ONLY diamonds
        let mut wl = NetworkMachineData::new(
            ow(0, 64, 0),
            "NTW_WHITELISTED_GRABBER",
            NodeType::Grabber,
        );
        wl.facing = Facing::East;
        wl.filter_mode = FilterMode::Whitelist;
        wl.template_items = vec![Some(diamond.clone())];
        assert!(GrabberConfig::from_machine(&wl).whitelisted);
        let st_wl = tick_grabber(&mut wl, &mut net, &mut world);
        assert_eq!(st_wl.items_grabbed, 50);
        assert_eq!(net.amount_of(&diamond), 50);
        assert_eq!(net.amount_of(&cobble), 0);

        // Blacklisted grabber skips cobble, grabs emerald (capped at 64)
        let mut bl = NetworkMachineData::new(ow(0, 64, 0), "NTW_GRABBER", NodeType::Grabber);
        bl.facing = Facing::East;
        bl.filter_mode = FilterMode::Blacklist;
        bl.template_items = vec![Some(cobble.clone())];
        let st_bl = tick_grabber(&mut bl, &mut net, &mut world);
        assert_eq!(st_bl.items_grabbed, 64);
        assert_eq!(net.amount_of(&emerald), 64);

        // SmartGrabber pulls across all slots in a single tick up to ADVANCED_TRANSFER_LIMIT
        let mut smart =
            NetworkMachineData::new(ow(0, 64, 0), "NTW_SMART_GRABBER", NodeType::SmartGrabber);
        smart.facing = Facing::East;
        smart.custom_amount = ADVANCED_TRANSFER_LIMIT as i32;
        let st_smart = tick_smart_grabber(&mut smart, &mut net, &mut world);
        assert_eq!(st_smart.items_grabbed, 236); // remaining 136 emeralds + 100 cobble in one tick
        assert_eq!(net.amount_of(&emerald), 200);
        assert_eq!(net.amount_of(&cobble), 100);
    }

    // --- 1e. LineTransfer (32 blocks), LineTransferPlus (64 blocks + power cost), AdvancedTransfer custom amount ---
    {
        let mut net = TestNetwork::with_power(PLUS_TRANSFER_DEFAULT_POWER * 2);
        net.seed(iron.clone(), 10_000);
        let mut world = TestWorld::default();

        // Line of 64 containers east of origin (1..=64)
        for d in 1..=64 {
            world.add_container(ow(d, 64, 0), vec![]);
        }

        // Standard LineTransfer stops at distance 32
        let mut line32 =
            NetworkMachineData::new(ow(0, 64, 0), "NTW_LINE_TRANSFER", NodeType::LineTransfer);
        line32.facing = Facing::East;
        line32.max_distance = 32;
        line32.transport_mode = TransferDirection::Push;
        line32.template_items = vec![Some(iron.clone())];
        let mut state32 = BidirectionalTickState::default();
        let st32 = tick_bidirectional_transfer(&mut line32, &mut state32, &mut net, &mut world);
        assert_eq!(st32.items_pushed, 32 * 64);
        assert_eq!(world.container_amount(&ow(32, 64, 0), &iron), 64);
        assert_eq!(world.container_amount(&ow(33, 64, 0), &iron), 0);

        // LineTransferPlus reaches distance 64 and consumes PLUS_TRANSFER_DEFAULT_POWER
        let mut line64 = NetworkMachineData::new(
            ow(0, 64, 0),
            "NTW_LINE_TRANSFER_PLUS",
            NodeType::LineTransfer,
        );
        line64.facing = Facing::East;
        line64.max_distance = 64;
        line64.transport_mode = TransferDirection::Push;
        line64.template_items = vec![Some(iron.clone())];
        let mut state64 = BidirectionalTickState::default();
        let st64 = tick_bidirectional_transfer(&mut line64, &mut state64, &mut net, &mut world);
        assert_eq!(st64.power_used, PLUS_TRANSFER_DEFAULT_POWER);
        assert_eq!(world.container_amount(&ow(64, 64, 0), &iron), 64);

        // Starving LineTransferPlus of power halts transfer cleanly
        net.power = 100;
        let st_no_power =
            tick_bidirectional_transfer(&mut line64, &mut state64, &mut net, &mut world);
        assert!(st_no_power.is_idle());
        assert_eq!(net.power, 100);

        // AdvancedTransfer with custom_amount = 512 (> 64)
        let mut adv_t = NetworkMachineData::new(
            ow(0, 65, 0),
            "NTW_ADVANCED_TRANSFER",
            NodeType::Transfer,
        );
        adv_t.facing = Facing::East;
        adv_t.transport_mode = TransferDirection::Push;
        adv_t.custom_amount = 512;
        adv_t.template_items = vec![Some(iron.clone())];
        world.add_container(ow(1, 65, 0), vec![]);
        let mut adv_state = BidirectionalTickState::default();
        let st_adv =
            tick_bidirectional_transfer(&mut adv_t, &mut adv_state, &mut net, &mut world);
        assert_eq!(st_adv.items_pushed, 512);
        assert_eq!(world.container_amount(&ow(1, 65, 0), &iron), 512);
    }

    // --- 1f. Purger & AdvancedPurger ---
    {
        let mut net = TestNetwork::with_power(10_000);
        net.seed(cobble.clone(), 500);
        net.seed(iron.clone(), 300);
        net.seed(gold.clone(), 200);

        let mut purger = NetworkMachineData::new(ow(0, 64, 0), "NTW_PURGER", NodeType::Purger);
        purger.template_items = vec![Some(cobble.clone())];
        purger.extra = serde_json::json!({ "keep_amount": 450 });
        let st_p = tick_purger(&mut purger, &mut net);
        assert_eq!(st_p.items_purged, 50); // capped by keep_amount (500 - 450)
        assert_eq!(net.amount_of(&cobble), 450);
        // Next tick purges 0 because keep_amount threshold is met
        assert_eq!(tick_purger(&mut purger, &mut net).items_purged, 0);

        let mut adv_purger = NetworkMachineData::new(
            ow(0, 64, 1),
            "NTW_ADVANCED_PURGER",
            NodeType::AdvancedPurger,
        );
        adv_purger.template_items = vec![Some(iron.clone()), Some(gold.clone())];
        adv_purger.extra = serde_json::json!({ "keep_amount": 50, "max_purge_amount": 100 });
        let st_ap = tick_advanced_purger(&mut adv_purger, &mut net);
        assert_eq!(st_ap.items_purged, 200); // 100 iron + 100 gold
        assert_eq!(net.amount_of(&iron), 200);
        assert_eq!(net.amount_of(&gold), 100);
    }

    // --- 1g. Vacuum & AdvancedVacuum ---
    {
        let mut net = TestNetwork::with_power(10_000);
        let mut world = TestWorld::default();
        world.drops.push((ow(2, 64, 0), StoredItemStack::new(diamond.clone(), 12)));
        world.drops.push((ow(4, 64, 0), StoredItemStack::new(emerald.clone(), 8)));
        world.drops.push((ow(4, 64, 0), StoredItemStack::new(cobble.clone(), 64)));

        // Basic Vacuum (radius 2) grabs diamond at dist 2, leaves items at dist 4
        let mut vac = NetworkMachineData::new(ow(0, 64, 0), "NTW_VACUUM", NodeType::Vacuum);
        let st_v = tick_vacuum(&mut vac, &mut net, &mut world);
        assert_eq!(st_v.items_vacuumed, 12);
        assert_eq!(net.amount_of(&diamond), 12);
        assert_eq!(net.amount_of(&emerald), 0);

        // AdvancedVacuum (radius 5) with Blacklist on cobble grabs emerald at dist 4, leaves cobble
        let mut adv_vac = NetworkMachineData::new(
            ow(0, 64, 0),
            "NTW_ADVANCED_VACUUM",
            NodeType::AdvancedVacuum,
        );
        adv_vac.max_distance = 5;
        adv_vac.filter_mode = FilterMode::Blacklist;
        adv_vac.template_items = vec![Some(cobble.clone())];
        let st_av = tick_advanced_vacuum(&mut adv_vac, &mut net, &mut world);
        assert_eq!(st_av.items_vacuumed, 8);
        assert_eq!(net.amount_of(&emerald), 8);
        assert_eq!(net.amount_of(&cobble), 0);
    }

    // --- 1h. GreedyBlock & AdvancedGreedyBlock ---
    {
        let mut net = TestNetwork::with_power(10_000);
        net.seed(diamond.clone(), 1000);

        let mut greedy =
            NetworkMachineData::new(ow(0, 64, 0), "NTW_GREEDY_BLOCK", NodeType::GreedyBlock);
        greedy.template_items = vec![Some(diamond.clone())];
        let mut buf = None;
        let st_g = tick_greedy_block(&mut greedy, &mut buf, &mut net);
        assert_eq!(st_g.items_pushed, 64);
        assert_eq!(buf.as_ref().unwrap().amount, 64);

        let mut adv_greedy = NetworkMachineData::new(
            ow(0, 64, 1),
            "NTW_ADVANCED_GREEDY_BLOCK",
            NodeType::AdvancedGreedyBlock,
        );
        adv_greedy.template_items = vec![Some(diamond.clone())];
        adv_greedy.custom_amount = 300;
        let mut adv_buf = None;
        let st_ag = tick_advanced_greedy_block(&mut adv_greedy, &mut adv_buf, &mut net);
        assert_eq!(st_ag.items_pushed, 300);
        assert_eq!(adv_buf.as_ref().unwrap().amount, 300);
    }

    // --- 1i. ControlX & ControlV ---
    {
        let mut net = TestNetwork::with_power(CONTROL_REQUIRED_POWER * 4);
        let mut world = TestWorld::default();
        let stone = ItemKey::vanilla("minecraft:stone");
        let front = ow(1, 64, 0);
        world.placed_blocks.insert(front.clone(), stone.clone());

        // ControlX cuts stone in front into network
        let mut cx = NetworkMachineData::new(ow(0, 64, 0), "NTW_CONTROL_X", NodeType::Cutter);
        cx.facing = Facing::East;
        let st_x = tick_control_x(&mut cx, &mut net, &mut world);
        assert_eq!(st_x.items_grabbed, 1);
        assert_eq!(st_x.power_used, CONTROL_REQUIRED_POWER);
        assert_eq!(net.amount_of(&stone), 1);
        assert!(!world.placed_blocks.contains_key(&front));

        // ControlV pastes stone back from network in front
        let mut cv = NetworkMachineData::new(ow(0, 64, 0), "NTW_CONTROL_V", NodeType::Paster);
        cv.facing = Facing::East;
        cv.template_items = vec![Some(stone.clone())];
        let st_v = tick_control_v(&mut cv, &mut net, &mut world);
        assert_eq!(st_v.items_pushed, 1);
        assert_eq!(st_v.power_used, CONTROL_REQUIRED_POWER);
        assert_eq!(net.amount_of(&stone), 0);
        assert_eq!(world.placed_blocks.get(&front), Some(&stone));

        // ControlV rollback when target is obstructed: item stays in network!
        net.seed(stone.clone(), 1);
        let st_v_obs = tick_control_v(&mut cv, &mut net, &mut world);
        assert_eq!(st_v_obs.items_pushed, 0);
        assert_eq!(net.amount_of(&stone), 1);
    }

    // --- 1j. Offsetter ---
    {
        let mut world = TestWorld::default();
        let origin = ow(10, 64, 10);
        let mut off = OffsetterState::new(origin.clone(), Facing::East, 999);
        assert_eq!(off.offset, OFFSETTER_MAX_OFFSET);
        off.set_offset(5);
        assert_eq!(
            off.effective_target_coord(),
            effective_target_coord(&origin, Facing::East, 5)
        );
        assert_eq!(off.effective_target_coord(), ow(16, 64, 10));

        world.add_container(
            ow(11, 64, 10),
            vec![StoredItemStack::new(diamond.clone(), 10)],
        );
        world.add_container(ow(9, 64, 10), vec![]);
        let st_off = tick_offsetter(&off, &mut world);
        assert_eq!(st_off.items_pushed, 10);
        assert_eq!(world.container_amount(&ow(9, 64, 10), &diamond), 10);
    }

    // --- 1k. DueMachine ---
    {
        let mut due = DueMachineState {
            lanes: vec![DueLane {
                due_item: Some(StoredItemStack::new(iron.clone(), 10)),
                input: Some(StoredItemStack::new(iron.clone(), 25)),
                output: None,
            }],
            match_option: MatchOption::Exact,
            schedule_interval: 2,
            tick_counter: 0,
            last_triggered: false,
        };
        // Tick 1 (counter=0 % 2 == 0): triggers and moves exact due amount (10)
        let st1 = tick_due_machine(&mut due);
        assert_eq!(st1.items_pushed, 10);
        assert!(due.last_triggered);
        assert_eq!(due.lanes[0].input.as_ref().unwrap().amount, 15);
        assert_eq!(due.lanes[0].output.as_ref().unwrap().amount, 10);
        // Tick 2 (counter=1 % 2 != 0): interval 2 not yet due
        let st2 = tick_due_machine(&mut due);
        assert_eq!(st2.items_pushed, 0);
        assert!(!due.last_triggered);

        // Network-integrated DueMachine flushes output into the target container in front
        let mut net = TestNetwork::with_power(1000);
        let mut world = TestWorld::default();
        let out_chest = ow(1, 64, 0);
        world.add_container(out_chest.clone(), vec![]);
        let mut dm_machine =
            NetworkMachineData::new(ow(0, 64, 0), "NTW_DUE_MACHINE", NodeType::DueMachine);
        dm_machine.facing = Facing::East;
        due.schedule_interval = 1;
        let st_net = tick_due_machine_with_network(&mut dm_machine, &mut due, &mut net, &mut world);
        assert_eq!(st_net.items_pushed, 10);
        assert_eq!(world.container_amount(&out_chest, &iron), 20);
    }

    // Verify LineTraversalRule SkipNonContainers vs StopOnNonContainer
    {
        let mut world = TestWorld::default();
        world.add_container(ow(1, 70, 0), vec![]);
        // gap at x=2
        world.add_container(ow(3, 70, 0), vec![]);
        let stop_targets = akai::modules::networks::cargo::collect_line_targets(
            &ow(0, 70, 0),
            Facing::East,
            5,
            LineTraversalRule::StopOnNonContainer,
            &world,
        );
        let skip_targets = akai::modules::networks::cargo::collect_line_targets(
            &ow(0, 70, 0),
            Facing::East,
            5,
            LineTraversalRule::SkipNonContainers,
            &world,
        );
        assert_eq!(stop_targets.len(), 1);
        assert_eq!(skip_targets.len(), 2);
    }
}

// ============================================================================
// 2. Chain Transport Framework (Modes, Range, Expansion Modules, Cache & Sleep)
// ============================================================================

#[test]
fn chain_transport_framework_modes_and_range() {
    let iron = ItemKey::vanilla("minecraft:iron_ingot");
    let gold = ItemKey::vanilla("minecraft:gold_ingot");

    // --- 2a. Kind mapping, Distance modules & Max distance cap, Expansion modules (3 -> 6 -> 9) ---
    assert_eq!(
        ChainMachineKind::from_node_type(NodeType::ChainGrabber),
        Some(ChainMachineKind::Grabber)
    );
    assert_eq!(
        ChainMachineKind::from_node_type(NodeType::ChainPusher),
        Some(ChainMachineKind::Pusher)
    );
    assert_eq!(
        ChainMachineKind::from_node_type(NodeType::ChainTransceiver),
        Some(ChainMachineKind::Transceiver)
    );
    assert!(ChainMachineKind::Transceiver.does_push() && ChainMachineKind::Transceiver.does_grab());

    let mut engine = ChainTransportEngine::new(ow(0, 64, 0), ChainMachineKind::Pusher, Facing::East);
    assert_eq!(engine.effective_range(), CHAIN_DEFAULT_BASE_DISTANCE); // 16
    assert_eq!(engine.effective_template_slots(), 3);

    engine.distance_modules = 1;
    assert_eq!(engine.effective_range(), 32);
    engine.distance_modules = 2;
    assert_eq!(engine.effective_range(), 48);
    engine.distance_modules = 3;
    assert_eq!(engine.effective_range(), CHAIN_DEFAULT_MAX_DISTANCE); // 64
    engine.distance_modules = 99; // capped
    assert_eq!(engine.effective_range(), CHAIN_DEFAULT_MAX_DISTANCE);
    assert!(engine.is_in_range(&ow(64, 64, 0)));
    assert!(!engine.is_in_range(&ow(65, 64, 0)));
    assert!(!engine.is_in_range(&BlockCoord::new("minecraft:the_nether", 5, 64, 0)));

    engine.expansion_modules = 1;
    assert_eq!(engine.effective_template_slots(), 6);
    engine.expansion_modules = 2;
    assert_eq!(engine.effective_template_slots(), 9);
    engine.expansion_modules = 10; // capped at 9
    assert_eq!(engine.effective_template_slots(), 9);

    // --- 2b. WorkMode::RoundRobin ---
    {
        let mut net = TestNetwork::with_power(10_000);
        net.seed(iron.clone(), 1_000);
        let mut world = TestWorld::default();
        let c1 = ow(2, 64, 0);
        let c2 = ow(4, 64, 0);
        let c3 = ow(6, 64, 0);
        world.add_container(c1.clone(), vec![]);
        world.add_container(c2.clone(), vec![]);
        world.add_container(c3.clone(), vec![]);

        let mut rr = ChainTransportEngine::new(ow(0, 64, 0), ChainMachineKind::Pusher, Facing::East);
        rr.bound_targets = vec![c1.clone(), c2.clone(), c3.clone()];
        rr.work_mode = WorkMode::RoundRobin;
        rr.templates = vec![Some(iron.clone())];
        rr.per_target_limit = 16;

        rr.tick(1, &mut net, &mut world);
        rr.tick(2, &mut net, &mut world);
        rr.tick(3, &mut net, &mut world);
        assert_eq!(world.container_amount(&c1, &iron), 16);
        assert_eq!(world.container_amount(&c2, &iron), 16);
        assert_eq!(world.container_amount(&c3, &iron), 16);
    }

    // --- 2c. WorkMode::Priority (fills first container before spilling to second) ---
    {
        let mut net = TestNetwork::with_power(10_000);
        net.seed(iron.clone(), 16);
        let mut world = TestWorld::default();
        let c1 = ow(2, 64, 0);
        let c2 = ow(4, 64, 0);
        world.add_capped_container(c1.clone(), 20);
        world.add_capped_container(c2.clone(), 100);

        let mut prio =
            ChainTransportEngine::new(ow(0, 64, 0), ChainMachineKind::Pusher, Facing::East);
        prio.bound_targets = vec![c1.clone(), c2.clone()];
        prio.work_mode = WorkMode::Priority;
        prio.templates = vec![Some(iron.clone())];
        prio.per_target_limit = 16;

        prio.tick(1, &mut net, &mut world);
        assert_eq!(world.container_amount(&c1, &iron), 16);
        assert_eq!(world.container_amount(&c2, &iron), 0);

        net.seed(iron.clone(), 20);
        prio.tick(2, &mut net, &mut world);
        assert_eq!(world.container_amount(&c1, &iron), 20); // filled to cap
        assert_eq!(world.container_amount(&c2, &iron), 16); // spilled remainder to c2
    }

    // --- 2d. WorkMode::Balanced (pushes to least-filled target first) ---
    {
        let mut net = TestNetwork::with_power(10_000);
        net.seed(iron.clone(), 31);
        let mut world = TestWorld::default();
        let heavy = ow(2, 64, 0);
        let light = ow(4, 64, 0);
        world.add_container(heavy.clone(), vec![StoredItemStack::new(iron.clone(), 100)]);
        world.add_container(light.clone(), vec![StoredItemStack::new(iron.clone(), 10)]);

        let mut bal =
            ChainTransportEngine::new(ow(0, 64, 0), ChainMachineKind::Pusher, Facing::East);
        bal.bound_targets = vec![heavy.clone(), light.clone()];
        bal.work_mode = WorkMode::Balanced;
        bal.templates = vec![Some(iron.clone())];
        bal.per_target_limit = 30;

        bal.tick(1, &mut net, &mut world);
        assert_eq!(world.container_amount(&light, &iron), 26); // least-filled gets 15 + 1 remainder
        assert_eq!(world.container_amount(&heavy, &iron), 115); // heavier gets 15
    }

    // --- 2e. ChainGrabber & ChainTransceiver (simultaneous grab + push) ---
    {
        let mut net = TestNetwork::with_power(10_000);
        net.seed(gold.clone(), 64);
        let mut world = TestWorld::default();
        let c1 = ow(2, 64, 0);
        world.add_container(c1.clone(), vec![StoredItemStack::new(iron.clone(), 32)]);

        let mut grabber =
            ChainTransportEngine::new(ow(0, 64, 0), ChainMachineKind::Grabber, Facing::East);
        grabber.bound_targets = vec![c1.clone()];
        grabber.templates = vec![Some(iron.clone())];
        let st_g = grabber.tick(1, &mut net, &mut world);
        assert_eq!(st_g.items_grabbed, 32);
        assert_eq!(net.amount_of(&iron), 32);

        // Transceiver grabs iron from c2 and pushes gold into c2
        let c2 = ow(3, 64, 0);
        world.add_container(c2.clone(), vec![StoredItemStack::new(iron.clone(), 20)]);
        let mut xcvr =
            ChainTransportEngine::new(ow(0, 64, 0), ChainMachineKind::Transceiver, Facing::East);
        xcvr.bound_targets = vec![c2.clone()];
        xcvr.templates = vec![Some(gold.clone()), Some(iron.clone())];
        xcvr.per_target_limit = 16;
        let st_x = xcvr.tick(1, &mut net, &mut world);
        assert!(st_x.items_pushed > 0 && st_x.items_grabbed > 0);
    }

    // --- 2f. Cache TTL & Idle Sleep ---
    {
        let mut net = TestNetwork::with_power(10_000);
        let mut world = TestWorld::default();
        let mut idle_eng =
            ChainTransportEngine::new(ow(0, 64, 0), ChainMachineKind::Grabber, Facing::East);
        idle_eng.work_cache_ttl_ticks = 40;
        idle_eng.idle_sleep_ttl_ticks = 200;
        idle_eng.max_empty_scans = 3;

        // 3 consecutive empty scans across cache TTL boundaries trigger idle sleep
        assert!(!idle_eng.is_sleeping(1));
        idle_eng.tick(1, &mut net, &mut world);
        idle_eng.tick(41, &mut net, &mut world);
        idle_eng.tick(81, &mut net, &mut world);
        assert!(idle_eng.is_sleeping(90));
        assert!(!idle_eng.is_sleeping(285));

        // Explicit cache invalidation wakes immediately and refreshes targets
        world.add_container(ow(1, 64, 0), vec![StoredItemStack::new(iron.clone(), 5)]);
        idle_eng.invalidate_cache();
        assert!(!idle_eng.is_sleeping(90));
        idle_eng.refresh_targets(90, &world);
        assert_eq!(idle_eng.cached_targets(), &[ow(1, 64, 0)]);
    }
}

// ============================================================================
// 3. Crafting, Blueprints, AutoCrafter Atomic Rollback, Assembly & Utilities
// ============================================================================

#[test]
fn crafting_blueprints_autocrafter_and_assembly() {
    let mut registry = RecipeRegistry::with_vanilla_defaults();
    let planks = ItemKey::vanilla("minecraft:oak_planks");
    let stick = ItemKey::vanilla("minecraft:stick");
    let diamond = ItemKey::vanilla("minecraft:diamond");
    let iron = ItemKey::vanilla("minecraft:iron_ingot");
    let redstone = ItemKey::vanilla("minecraft:redstone");

    // --- 3a. Shaped & Shapeless recipe matching ---
    let mut stick_grid: [Option<ItemKey>; 9] = Default::default();
    stick_grid[0] = Some(planks.clone());
    stick_grid[3] = Some(planks.clone());
    let matched_shaped = registry
        .find_match(CraftType::CraftingTable, &stick_grid)
        .expect("shaped stick recipe should match");
    assert_eq!(matched_shaped.output.key, stick);
    assert_eq!(matched_shaped.output.amount, 4);

    // Custom shapeless recipe: diamond + redstone -> energized crystal
    let crystal = ItemKey::custom(
        "minecraft:amethyst_shard",
        "NTW_TEST_CRYSTAL",
        Some("Energized Crystal".to_string()),
    );
    registry.register_recipe(CraftingRecipe::shapeless(
        "test:energized_crystal",
        CraftType::CraftingTable,
        &[diamond.clone(), redstone.clone()],
        StoredItemStack::new(crystal.clone(), 2),
    ));
    let mut shapeless_grid: [Option<ItemKey>; 9] = Default::default();
    shapeless_grid[2] = Some(redstone.clone());
    shapeless_grid[7] = Some(diamond.clone());
    let matched_shapeless = registry
        .find_match(CraftType::CraftingTable, &shapeless_grid)
        .expect("shapeless recipe should match regardless of slot positions");
    assert_eq!(matched_shapeless.output.key, crystal);
    assert_eq!(matched_shapeless.output.amount, 2);

    // --- 3b. BlueprintEncoder & Decoder round-trip ---
    let bp = encode_blueprint(CraftType::CraftingTable, &shapeless_grid, &registry)
        .expect("blueprint encoding should succeed");
    let (decoded_grid, decoded_out) = decode_blueprint(&bp);
    assert_eq!(decoded_grid, shapeless_grid);
    assert_eq!(decoded_out.key, crystal);
    assert_eq!(decoded_out.amount, 2);

    let mut enc_net = TestNetwork::with_power(BLUEPRINT_ENCODE_POWER_COST);
    let bp_powered = encode_blueprint_with_network(
        CraftType::CraftingTable,
        &stick_grid,
        &registry,
        &mut enc_net,
    )
    .expect("powered encoding succeeds");
    assert_eq!(enc_net.power, 0);
    assert_eq!(bp_powered.output.key, stick);
    assert!(
        encode_blueprint_with_network(
            CraftType::CraftingTable,
            &stick_grid,
            &registry,
            &mut enc_net,
        )
        .is_err(),
        "encoding without power must fail"
    );

    // --- 3c. AutoCrafter & AdvancedAutoCrafter + ATOMIC ROLLBACK (0 items lost!) ---
    {
        let mut net = TestNetwork::with_power(10_000);
        net.seed(diamond.clone(), 10);
        // Intentionally 0 redstone -> missing 1 ingredient!
        let mut basic = AutoCrafterState::basic(100, false).with_blueprint(bp.clone());
        let outcome = tick_auto_crafter(&mut basic, &mut net);
        assert!(matches!(outcome, AutoCraftOutcome::MissingIngredients(_)));
        assert_eq!(
            net.amount_of(&diamond),
            10,
            "atomic rollback: 0 diamonds may be lost when redstone is missing"
        );
        assert_eq!(net.power, 10_000, "no power lost on missing ingredients");

        // Also test mid-withdrawal failure rollback: diamond withdraws, then redstone fails -> diamond restored!
        net.seed(redstone.clone(), 10);
        net.fail_withdraw_for = Some(redstone.clone());
        let outcome_fail = tick_auto_crafter(&mut basic, &mut net);
        assert!(matches!(outcome_fail, AutoCraftOutcome::MissingIngredients(_)));
        assert_eq!(
            net.amount_of(&diamond),
            10,
            "atomic rollback must restore already-withdrawn diamonds"
        );
        assert_eq!(net.amount_of(&redstone), 10);
        net.fail_withdraw_for = None;

        // Now allow withdrawal -> Basic crafts 1 batch (2 crystals)
        let ok_basic = tick_auto_crafter(&mut basic, &mut net);
        assert_eq!(
            ok_basic,
            AutoCraftOutcome::Crafted {
                batches: 1,
                output_amount: 2,
                power_used: 100,
            }
        );
        assert_eq!(net.amount_of(&crystal), 2);

        // AdvancedAutoCrafter crafts multi-batch up to blueprint_stack_count & craft_limit
        let mut adv = AutoCrafterState::advanced(50, false, 4, 100).with_blueprint(bp.clone());
        let ok_adv = tick_auto_crafter(&mut adv, &mut net);
        assert_eq!(
            ok_adv,
            AutoCraftOutcome::Crafted {
                batches: 4,
                output_amount: 8,
                power_used: 200,
            }
        );
        assert_eq!(net.amount_of(&crystal), 10);
        assert_eq!(net.amount_of(&diamond), 5);
        assert_eq!(net.amount_of(&redstone), 5);
    }

    // --- 3d. AssemblyWorkshop / Drive / Monitor: OverclockCore, SmartCore, batch_fetch, StockTarget, ExactBatch ---
    {
        let mut net = TestNetwork::with_power(100_000);
        net.seed(planks.clone(), 200);
        // Deliberately omit diamond so crystal blueprint is blocked, testing SmartCore skip!

        let mut drive = AssemblyDriveState::new("drive-alpha");
        drive.name = Some("Alpha Line".to_string());
        drive.overclock_cores = 2; // 2^2 = 4x speed multiplier
        assert_eq!(drive.speed_multiplier(), 4);
        drive.smart_core = true;
        drive.batch_fetch = true;

        // Card 1: blocked blueprint (missing diamond/redstone)
        let blocked_card = AssemblyCardData::new("card-blocked", CraftLimit::Unlimited)
            .with_blueprint(bp.clone())
            .unwrap();
        // Card 2: StockTarget(16) sticks (4 sticks/batch -> needs 4 batches = 8 planks)
        let stock_card = AssemblyCardData::new("card-stock", CraftLimit::StockTarget(16))
            .with_blueprint(bp_powered.clone())
            .unwrap();
        // Card 3: ExactBatch(8) sticks (2 batches = 4 planks)
        let exact_card = AssemblyCardData::new("card-exact", CraftLimit::ExactBatch(8))
            .with_blueprint(bp_powered.clone())
            .unwrap();

        drive.install_card(blocked_card);
        drive.install_card(stock_card);
        drive.install_card(exact_card);

        let mut workshop = AssemblyWorkshopState::new();
        workshop.add_drive(drive);

        let reports = workshop.tick_all_drives(&mut net);
        assert_eq!(reports.len(), 1);
        assert!(reports[0].active);
        // SmartCore skipped blocked crystal blueprint and still crafted sticks!
        assert!(!reports[0].shortages.is_empty());
        assert!(net.amount_of(&stick) >= 16);

        let snap = workshop.monitor_snapshot();
        assert_eq!(snap.total_active_drives, 1);
        assert_eq!(snap.drives[0].speed_multiplier, 4);
        assert!(snap.drives[0].smart_core);
        assert!(snap.total_crafted >= 16);
        assert!(!snap.shortages.is_empty());
    }

    // --- 3e. StorageUnitUpgradeTable ---
    {
        let drawer = DrawerData {
            drawer_id: 42,
            tier: DrawerTier::Mini,
            locked: true,
            void_excess: true,
            stored_items: vec![StoredItemStack::new(diamond.clone(), 500)],
        };
        let mut grid: [Option<ItemKey>; 9] = std::array::from_fn(|_| Some(iron.clone()));
        grid[4] = Some(ItemKey::custom(
            "minecraft:barrel",
            "NTW_EXPANSION_DRAWER_MINI",
            None,
        ));
        let upgraded = upgrade_storage_unit(&drawer, &grid).expect("Mini -> Small should succeed");
        assert_eq!(upgraded.tier, DrawerTier::Small);
        assert_eq!(upgraded.drawer_id, 42);
        assert!(upgraded.locked);
        assert!(upgraded.void_excess);
        assert_eq!(upgraded.stored_items, drawer.stored_items);

        // Wrong material rejected
        let mut bad_grid: [Option<ItemKey>; 9] = std::array::from_fn(|_| Some(diamond.clone()));
        bad_grid[4] = grid[4].clone();
        assert!(upgrade_storage_unit(&drawer, &bad_grid).is_err());

        // Super tier cannot upgrade further
        let max_drawer = DrawerData {
            tier: DrawerTier::Super,
            ..drawer
        };
        assert!(upgrade_storage_unit(&max_drawer, &grid).is_err());
    }

    // --- 3f. FacingPresetter ---
    {
        let mut machine_item = ItemKey::custom(
            "minecraft:dispenser",
            "NTW_PUSHER",
            Some("Network Pusher".to_string()),
        );
        let mut presetter = FacingPresetterState::new(FacingPreset::East);
        presetter
            .apply_to_item(&mut machine_item)
            .expect("apply East preset");
        assert_eq!(read_facing_preset(&machine_item), Some(FacingPreset::East));

        presetter.set_preset(FacingPreset::Auto);
        apply_facing_preset(&mut machine_item, FacingPreset::Auto).expect("apply Auto preset");
        assert_eq!(read_facing_preset(&machine_item), Some(FacingPreset::Auto));
    }

    // --- 3g. ItemDifferenter ---
    {
        let a = ItemKey::custom(
            "minecraft:diamond",
            "NTW_CRYSTAL",
            Some("Crystal A".to_string()),
        )
        .with_lore(vec!["Line 1".to_string()])
        .with_nbt(vec![1, 2, 3]);
        let same = a.clone();
        let report_same = diff_items(&a, &same);
        assert!(report_same.identical);
        assert!(report_same.fingerprint_match);
        assert!(report_same.differences.is_empty());

        let b = ItemKey::custom(
            "minecraft:emerald",
            "NTW_CRYSTAL_V2",
            Some("Crystal B".to_string()),
        )
        .with_lore(vec!["Line 2".to_string()])
        .with_nbt(vec![9, 8]);
        let report_diff = diff_items(&a, &b);
        assert!(!report_diff.identical);
        let diff_fields: Vec<ItemDiffField> =
            report_diff.differences.iter().map(|d| d.field).collect();
        assert!(diff_fields.contains(&ItemDiffField::ItemId));
        assert!(diff_fields.contains(&ItemDiffField::CustomItemId));
        assert!(diff_fields.contains(&ItemDiffField::DisplayName));
        assert!(diff_fields.contains(&ItemDiffField::Lore));
        assert!(diff_fields.contains(&ItemDiffField::NbtBytes));
    }
}

// ============================================================================
// 4. Vanilla Chest GUIs: Grid, Pinyin Search, Crafting Grid, Storage/Cargo/Guide & Chat Input
// ============================================================================

#[test]
fn vanilla_chest_gui_grid_search_pinyin_and_crafting() {
    let controller = ow(0, 64, 0);
    let player = 0xAA01_BB02u128;
    let search = GridSearchEngine::new(true);

    // --- 4a. Pinyin & Substring Search ---
    let cn_diamond = ItemKey::custom("minecraft:diamond", "CN_DIAMOND", Some("§b钻石".to_string()));
    let cn_iron = ItemKey::custom("minecraft:iron_ingot", "CN_IRON", Some("§f铁锭".to_string()));
    let en_emerald = ItemKey::vanilla("minecraft:emerald");

    let (full_py, init_py) = to_pinyin_full_and_initials("钻石");
    assert_eq!(full_py, "zuanshi");
    assert_eq!(init_py, "zs");
    assert!(search.matches(&cn_diamond, "zuanshi"));
    assert!(search.matches(&cn_diamond, "zs"));
    assert!(search.matches(&cn_diamond, "钻石"));
    assert!(search.matches(&en_emerald, "emer"));
    assert!(!search.matches(&cn_iron, "zuanshi"));

    // --- 4b. NetworkGrid & NewStyleGrid pagination & sorting ---
    let mut big_items = Vec::new();
    big_items.push(StoredItemStack::new(cn_diamond.clone(), 500));
    big_items.push(StoredItemStack::new(cn_iron.clone(), 1200));
    big_items.push(StoredItemStack::new(en_emerald.clone(), 50));
    for i in 0..50 {
        big_items.push(StoredItemStack::new(
            ItemKey::vanilla(format!("minecraft:block_{i:02}")),
            10 + i,
        ));
    }
    let grid_snap = GridSnapshot {
        items: big_items,
        power_stored: 50_000,
        power_capacity: 100_000,
    };

    let grid_kind = GuiKind::NetworkGrid {
        controller: controller.clone(),
        page: 0,
        sort: SortOrder::AmountDesc,
        filter: None,
        custom_amount: 64,
        is_new_style: true,
    };
    let view_p0 = render_network_grid(&grid_kind, &grid_snap, &search);
    assert_eq!(view_p0.rows, 6);
    assert_eq!(view_p0.slot_count(), 54);
    assert!(view_p0.title.contains("高级网络网格"));
    // Highest amount item (cn_iron = 1200) is first under AmountDesc
    assert_eq!(
        view_p0.slots[0].as_ref().unwrap().item_key.as_ref(),
        Some(&cn_iron)
    );

    // Click NextPage (slot 53), SortToggle (slot 47), SearchFilter (slot 46), and Chat Input flow
    let mut sessions = GuiSessionManager::new();
    sessions.open_session(player, grid_kind);
    sessions.set_rendered_view(player, view_p0);

    // Left-click slot 0 withdraws 1 item; ShiftLeft withdraws stack
    let act_w1 = sessions.handle_click(player, 0, ClickType::Left, false);
    assert!(matches!(act_w1, GuiAction::WithdrawItem { amount: 1, .. }));
    let act_w64 = sessions.handle_click(player, 0, ClickType::ShiftLeft, false);
    assert!(matches!(act_w64, GuiAction::WithdrawItem { amount: 64, .. }));

    // NextPage advances page 0 -> 1
    assert_eq!(
        sessions.handle_click(player, 53, ClickType::Left, false),
        GuiAction::RefreshView
    );
    if let GuiKind::NetworkGrid { page, .. } = sessions.get_session(player).unwrap().kind {
        assert_eq!(page, 1);
    } else {
        panic!("expected NetworkGrid");
    }

    // SearchFilter click triggers PendingChatInput::GridSearch, then chat "zs" filters to 钻石
    let prompt_act = sessions.handle_click(player, 46, ClickType::Left, false);
    assert!(matches!(
        prompt_act,
        GuiAction::PromptChatInput {
            input: PendingChatInput::GridSearch { .. },
            ..
        }
    ));
    assert!(sessions.has_pending_input(player));
    let chat_res = sessions.handle_chat_input(player, "zs").unwrap();
    match chat_res {
        ChatInputResult::UpdatedFilter { gui, filter, .. } => {
            assert_eq!(filter.as_deref(), Some("zs"));
            let filtered_view = render_network_grid(&gui, &grid_snap, &search);
            assert_eq!(
                filtered_view.slots[0].as_ref().unwrap().item_key.as_ref(),
                Some(&cn_diamond)
            );
            assert!(filtered_view.slots[1].is_none());
        }
        other => panic!("unexpected chat result: {other:?}"),
    }

    // CustomAmount chat input validation (valid vs out-of-range)
    let cur_view = render_network_grid(&sessions.get_session(player).unwrap().kind, &grid_snap, &search);
    sessions.set_rendered_view(player, cur_view);
    assert!(matches!(
        sessions.handle_click(player, 48, ClickType::Left, false),
        GuiAction::PromptChatInput {
            input: PendingChatInput::CustomAmount { .. },
            ..
        }
    ));
    assert!(matches!(
        sessions.handle_chat_input(player, "999999").unwrap(),
        ChatInputResult::InvalidInput { .. }
    ));
    let cur_view2 =
        render_network_grid(&sessions.get_session(player).unwrap().kind, &grid_snap, &search);
    sessions.set_rendered_view(player, cur_view2);
    let _ = sessions.handle_click(player, 48, ClickType::Left, false);
    assert!(matches!(
        sessions.handle_chat_input(player, "128").unwrap(),
        ChatInputResult::UpdatedCustomAmount { amount: 128, .. }
    ));

    // --- 4c. NetworkCraftingGrid & SmartCraftingGrid 3x3 crafting + auto-pull ---
    let planks = ItemKey::vanilla("minecraft:oak_planks");
    let stick = ItemKey::vanilla("minecraft:stick");
    let mut craft_slots: [Option<ItemKey>; 9] = Default::default();
    craft_slots[0] = Some(planks.clone());
    craft_slots[3] = Some(planks.clone());

    let craft_kind = GuiKind::NetworkCraftingGrid {
        controller: controller.clone(),
        page: 0,
        sort: SortOrder::AmountDesc,
        filter: None,
        grid_slots: craft_slots.clone(),
        smart_mode: true,
    };
    let craft_snap = CraftingGridSnapshot {
        grid: grid_snap,
        output: Some(StoredItemStack::new(stick.clone(), 4)),
        last_crafted: None,
    };
    let craft_view = render_crafting_grid(&craft_kind, &craft_snap, &search);
    assert_eq!(craft_view.slot_count(), 54);
    sessions.open_session(player, craft_kind);
    sessions.set_rendered_view(player, craft_view);

    // Click CraftX1 (slot 5) & CraftX64 (slot 6) & ToggleSmartMode (slot 8)
    assert!(matches!(
        sessions.handle_click(player, 5, ClickType::Left, false),
        GuiAction::CraftItem { times: 1, .. }
    ));
    assert!(matches!(
        sessions.handle_click(player, 6, ClickType::Left, false),
        GuiAction::CraftItem { times: 64, .. }
    ));
    assert_eq!(
        sessions.handle_click(player, 8, ClickType::Left, false),
        GuiAction::RefreshView
    );

    // SmartCraftingGrid auto-pulls ingredients from network
    let smart_grid = SmartCraftingGrid::new(RecipeRegistry::with_vanilla_defaults());
    let mut craft_net = TestNetwork::with_power(1_000);
    craft_net.seed(planks.clone(), 10);
    let crafted = smart_grid
        .craft_from_grid(&craft_slots, &mut craft_net, 3)
        .expect("should craft 3 batches of sticks");
    assert_eq!(crafted.key, stick);
    assert_eq!(crafted.amount, 12);
    assert_eq!(craft_net.amount_of(&planks), 4);

    // --- 4d. QuantumStorage (27-slot), Drawer (54-slot), CellDrive/EnderDrive (27-slot), Cargo (54-slot), FlowViewer (54-slot), ExpansionGuide (54-slot) ---
    let q_coord = ow(5, 64, 5);
    let q_view = render_quantum_storage(&QuantumStorageSnapshot {
        coord: q_coord.clone(),
        tier: 4,
        stored: Some(StoredItemStack::new(cn_diamond.clone(), 4096)),
        limit: 65_536,
        custom_limit: None,
        locked: false,
        void_excess: false,
    });
    assert_eq!(q_view.rows, 3);
    assert_eq!(q_view.slot_count(), 27);
    sessions.open_session(player, GuiKind::QuantumStorage { coord: q_coord.clone() });
    sessions.set_rendered_view(player, q_view);
    assert_eq!(
        sessions.handle_click(player, 19, ClickType::Left, false),
        GuiAction::ToggleQuantumLock { coord: q_coord.clone() }
    );
    assert_eq!(
        sessions.handle_click(player, 21, ClickType::Left, false),
        GuiAction::ToggleQuantumVoid { coord: q_coord.clone() }
    );

    let d_coord = ow(6, 64, 5);
    let d_view = render_networks_drawer(
        &DrawerSnapshot {
            coord: d_coord.clone(),
            tier: 3,
            slots: vec![Some(StoredItemStack::new(en_emerald.clone(), 256))],
            slot_capacity: 65_536,
            locked: false,
            void_excess: false,
        },
        0,
    );
    assert_eq!(d_view.slot_count(), 54);
    sessions.open_session(
        player,
        GuiKind::NetworksDrawer {
            coord: d_coord.clone(),
            page: 0,
        },
    );
    sessions.set_rendered_view(player, d_view);
    assert_eq!(
        sessions.handle_click(player, 49, ClickType::Left, false),
        GuiAction::ToggleDrawerLock { coord: d_coord.clone() }
    );

    let cd_coord = ow(7, 64, 5);
    let cd_view = render_cell_drive(&CellDriveSnapshot {
        coord: cd_coord.clone(),
        cells: vec![Some(CellSlotSummary {
            cell_uuid: "cell-001".to_string(),
            display_name: "64K Cell".to_string(),
            material: "minecraft:prismarine_shard".to_string(),
            used_types: 12,
            max_types: 63,
            used_bytes: 1024,
            max_bytes: 65_536,
        })],
        power_stored: 25_000,
        is_ender: true,
        channel_id: Some("main-base".to_string()),
    });
    assert_eq!(cd_view.slot_count(), 27);
    sessions.open_session(player, GuiKind::EnderDrive { coord: cd_coord.clone() });
    sessions.set_rendered_view(player, cd_view.clone());
    // Click EnderChannel (slot 4) -> chat input updates channel name
    assert!(matches!(
        sessions.handle_click(player, 4, ClickType::Left, false),
        GuiAction::PromptChatInput {
            input: PendingChatInput::ChannelName { .. },
            ..
        }
    ));
    assert!(matches!(
        sessions.handle_chat_input(player, "nether-hub").unwrap(),
        ChatInputResult::UpdatedChannelName { channel, .. } if channel == "nether-hub"
    ));
    // Re-render EnderDrive view, then click CellSlot (slot 10) -> opens CellBrowser
    sessions.set_rendered_view(player, cd_view);
    assert_eq!(
        sessions.handle_click(player, 10, ClickType::Left, false),
        GuiAction::OpenCellBrowser {
            cell_uuid: "cell-001".to_string()
        }
    );

    let cargo_coord = ow(8, 64, 5);
    let cargo_view = render_cargo_machine(&CargoMachineSnapshot {
        machine: NetworkMachineData::new(cargo_coord.clone(), "NTW_PUSHER", NodeType::Pusher),
        target_block_name: Some("minecraft:chest".to_string()),
        status_message: "Running".to_string(),
    });
    assert_eq!(cargo_view.slot_count(), 54);
    sessions.open_session(player, GuiKind::CargoMachine { coord: cargo_coord.clone() });
    sessions.set_rendered_view(player, cargo_view);
    assert_eq!(
        sessions.handle_click(player, 10, ClickType::Left, false),
        GuiAction::CycleCargoFacing { coord: cargo_coord.clone() }
    );
    assert_eq!(
        sessions.handle_click(player, 12, ClickType::Left, false),
        GuiAction::ToggleCargoFilterMode { coord: cargo_coord }
    );

    let flow_view = render_item_flow_viewer(
        &ItemFlowSnapshot {
            controller: controller.clone(),
            records: vec![ItemFlowRecord {
                key: cn_diamond,
                total_in: 500,
                total_out: 120,
                last_updated_ms: 1_700_000_000,
            }],
        },
        0,
    );
    assert_eq!(flow_view.slot_count(), 54);
    assert!(flow_view.slots[0].is_some());

    let catalog = GuideCatalog::builtin_default();
    assert!(!catalog.categories.is_empty());
    let first_id = catalog.all_item_ids()[0].clone();
    let guide_recipe_kind = GuiKind::ExpansionGuide {
        category_index: 0,
        page: 0,
        viewing_recipe_for: Some(first_id.clone()),
    };
    let guide_view = render_expansion_guide(&guide_recipe_kind, &catalog, true);
    assert_eq!(guide_view.slot_count(), 54);
    sessions.open_session(player, guide_recipe_kind);
    sessions.set_rendered_view(player, guide_view);
    assert_eq!(
        sessions.handle_click(player, 25, ClickType::ShiftLeft, true),
        GuiAction::GiveGuideItem {
            item_id: first_id,
            amount: 1,
        }
    );
}

// ============================================================================
// 5. All Tools End-to-End
// ============================================================================

#[test]
fn all_tools_end_to_end() {
    let player = 0xDEAD_BEEFu128;
    let ctrl_coord = ow(0, 64, 0);
    let stats = NetworkStatsSummary {
        controller: ctrl_coord.clone(),
        node_count: 14,
        max_nodes: 2000,
        power_stored: 80_000,
        power_capacity: 100_000,
        stored_item_types: 42,
        quantum_count: 3,
        drawer_count: 2,
        drive_count: 1,
        highlight_enabled: false,
    };

    // 1. NetworkProbe
    let mut ctx = ToolInteractionContext::new(player, ow(1, 64, 0));
    ctx.network_stats = Some(stats.clone());
    let probe_res = handle_tool_use(ToolKind::NetworkProbe, &ToolData::None, &ctx);
    assert!(probe_res.success);
    assert_eq!(probe_res.messages[0].i18n_key, "networks.tool.probe_report");

    // 2. NetworkCrayon (toggles particle highlight on/off)
    let crayon_on = handle_tool_use(ToolKind::NetworkCrayon, &ToolData::None, &ctx);
    assert!(crayon_on.success);
    assert!(matches!(
        crayon_on.effects.as_slice(),
        [ToolEffect::ToggleParticleHighlight { controller, enabled: true }] if controller == &ctrl_coord
    ));

    // 3. NetworkConfigurator (sneak-copy from pusher A, paste onto pusher B)
    let mut pusher_a = NetworkMachineData::new(ow(2, 64, 0), "NTW_PUSHER", NodeType::Pusher);
    pusher_a.facing = Facing::South;
    pusher_a.filter_mode = FilterMode::Blacklist;
    pusher_a.match_option = MatchOption::MaterialOnly;
    pusher_a.template_items = vec![Some(ItemKey::vanilla("minecraft:diamond"))];

    let mut copy_ctx = ToolInteractionContext::new(player, ow(2, 64, 1));
    copy_ctx.sneaking = true;
    copy_ctx.target_machine = Some(pusher_a.clone());
    let copied = handle_tool_use(ToolKind::NetworkConfigurator, &ToolData::None, &copy_ctx);
    assert!(copied.success);
    let clip_data = copied.updated_tool_data.unwrap();

    let pusher_b = NetworkMachineData::new(ow(3, 64, 0), "NTW_PUSHER", NodeType::Pusher);
    let mut paste_ctx = ToolInteractionContext::new(player, ow(3, 64, 1));
    paste_ctx.target_machine = Some(pusher_b);
    let pasted = handle_tool_use(ToolKind::NetworkConfigurator, &clip_data, &paste_ctx);
    assert!(pasted.success);
    match &pasted.effects[0] {
        ToolEffect::UpdateMachine { coord, updated } => {
            assert_eq!(coord, &ow(3, 64, 0));
            assert_eq!(updated.facing, Facing::South);
            assert_eq!(updated.filter_mode, FilterMode::Blacklist);
            assert_eq!(updated.match_option, MatchOption::MaterialOnly);
            assert_eq!(updated.template_items, pusher_a.template_items);
        }
        other => panic!("expected UpdateMachine, got {other:?}"),
    }

    // 4. WirelessConfigurator (select transmitter -> bind receiver)
    let tx = NetworkMachineData::new(
        ow(10, 64, 0),
        "NTW_WIRELESS_TRANSMITTER",
        NodeType::WirelessTransmitter,
    );
    let rx = NetworkMachineData::new(
        ow(50, 64, 0),
        "NTW_WIRELESS_RECEIVER",
        NodeType::WirelessReceiver,
    );
    let mut tx_ctx = ToolInteractionContext::new(player, ow(10, 64, 1));
    tx_ctx.target_machine = Some(tx);
    let tx_res = handle_tool_use(ToolKind::NetworkWirelessConfigurator, &ToolData::None, &tx_ctx);
    assert!(tx_res.success);
    let pending = tx_res.updated_tool_data.unwrap();

    let mut rx_ctx = ToolInteractionContext::new(player, ow(50, 64, 1));
    rx_ctx.target_machine = Some(rx);
    let rx_res = handle_tool_use(ToolKind::NetworkWirelessConfigurator, &pending, &rx_ctx);
    assert!(rx_res.success);
    assert!(matches!(
        rx_res.effects.as_slice(),
        [ToolEffect::BindWireless { transmitter, receiver }]
            if transmitter == &ow(10, 64, 0) && receiver == &ow(50, 64, 0)
    ));

    // 5. NetworkRemote Tiers 1..=4 (range & cross-dim enforcement)
    let grid_machine = NetworkMachineData::new(ow(0, 64, 5), "NTW_GRID", NodeType::Grid);
    let mut bind_ctx = ToolInteractionContext::new(player, ow(0, 64, 6));
    bind_ctx.sneaking = true;
    bind_ctx.target_machine = Some(grid_machine);
    bind_ctx.network_stats = Some(stats.clone());
    let bound = handle_tool_use(ToolKind::NetworkRemote { tier: 1 }, &ToolData::None, &bind_ctx);
    assert!(bound.success);
    let remote_data = bound.updated_tool_data.unwrap();

    // Tier 1 (150m): ok at 100m, rejected at 200m
    let ok_100 = handle_tool_use(
        ToolKind::NetworkRemote { tier: 1 },
        &remote_data,
        &ToolInteractionContext::new(player, ow(100, 64, 5)),
    );
    assert!(ok_100.success);
    let fail_200 = handle_tool_use(
        ToolKind::NetworkRemote { tier: 1 },
        &remote_data,
        &ToolInteractionContext::new(player, ow(200, 64, 5)),
    );
    assert!(!fail_200.success);

    // Tier 2 (500m): ok at 400m, rejected at 600m
    assert!(
        handle_tool_use(
            ToolKind::NetworkRemote { tier: 2 },
            &remote_data,
            &ToolInteractionContext::new(player, ow(400, 64, 5)),
        )
        .success
    );
    assert!(
        !handle_tool_use(
            ToolKind::NetworkRemote { tier: 2 },
            &remote_data,
            &ToolInteractionContext::new(player, ow(600, 64, 5)),
        )
        .success
    );

    // Tier 3 (unlimited same-dim, no cross-dim)
    assert!(
        handle_tool_use(
            ToolKind::NetworkRemote { tier: 3 },
            &remote_data,
            &ToolInteractionContext::new(player, ow(50_000, 64, 5)),
        )
        .success
    );
    let nether_ctx =
        ToolInteractionContext::new(player, BlockCoord::new("minecraft:the_nether", 0, 64, 0));
    assert!(!handle_tool_use(ToolKind::NetworkRemote { tier: 3 }, &remote_data, &nether_ctx).success);

    // Tier 4 (unlimited cross-dim)
    let t4_cross = handle_tool_use(ToolKind::NetworkRemote { tier: 4 }, &remote_data, &nether_ctx);
    assert!(t4_cross.success);
    assert!(matches!(
        t4_cross.effects[0],
        ToolEffect::OpenRemoteGrid { .. }
    ));

    // 6. NetworkRake
    let mut rake_ctx = ToolInteractionContext::new(player, ow(2, 64, 1));
    rake_ctx.target_machine = Some(pusher_a.clone());
    let rake_res = handle_tool_use(ToolKind::NetworkRake, &ToolData::None, &rake_ctx);
    assert!(rake_res.success);
    assert!(matches!(
        rake_res.effects[0],
        ToolEffect::HarvestNetworkBlock { .. }
    ));

    // 7. NetworkAdminDebugger (OP vs non-OP)
    assert!(!handle_tool_use(ToolKind::NetworkAdminDebugger, &ToolData::None, &rake_ctx).success);
    rake_ctx.is_op = true;
    assert!(handle_tool_use(ToolKind::NetworkAdminDebugger, &ToolData::None, &rake_ctx).success);

    // 8. CargoNodeQuickTool
    let mut cq_copy_ctx = ToolInteractionContext::new(player, ow(2, 64, 1));
    cq_copy_ctx.sneaking = true;
    cq_copy_ctx.target_machine = Some(pusher_a.clone());
    let cq_copied = handle_tool_use(ToolKind::CargoNodeQuickTool, &ToolData::None, &cq_copy_ctx);
    assert!(cq_copied.success);
    let cq_data = cq_copied.updated_tool_data.unwrap();
    let mut cq_paste_ctx = ToolInteractionContext::new(player, ow(3, 64, 1));
    cq_paste_ctx.target_machine =
        Some(NetworkMachineData::new(ow(3, 64, 0), "NTW_PUSHER", NodeType::Pusher));
    let cq_pasted = handle_tool_use(ToolKind::CargoNodeQuickTool, &cq_data, &cq_paste_ctx);
    assert!(cq_pasted.success);

    // 9. ItemMover (extract & deposit)
    let mut im_extract = ToolInteractionContext::new(player, ow(4, 64, 1));
    im_extract.sneaking = true;
    im_extract.target_coord = Some(ow(4, 64, 0));
    im_extract.secondary_item = Some(StoredItemStack::new(
        ItemKey::vanilla("minecraft:diamond"),
        128,
    ));
    let im_res1 = handle_tool_use(ToolKind::ItemMover, &ToolData::None, &im_extract);
    assert!(im_res1.success);
    assert!(matches!(
        im_res1.effects[0],
        ToolEffect::ExtractFromStorage { .. }
    ));
    let im_data = im_res1.updated_tool_data.unwrap();

    let mut im_deposit = ToolInteractionContext::new(player, ow(5, 64, 1));
    im_deposit.target_coord = Some(ow(5, 64, 0));
    let im_res2 = handle_tool_use(ToolKind::ItemMover, &im_data, &im_deposit);
    assert!(im_res2.success);
    assert!(matches!(
        im_res2.effects[0],
        ToolEffect::DepositToStorage { .. }
    ));

    // 10. ChainBrush & ChainConfigurator
    let mut brush_ctx1 = ToolInteractionContext::new(player, ow(0, 64, 0));
    brush_ctx1.target_coord = Some(ow(10, 64, 0));
    let b1 = handle_tool_use(ToolKind::ChainBrush, &ToolData::None, &brush_ctx1);
    let mut brush_ctx2 = ToolInteractionContext::new(player, ow(0, 64, 0));
    brush_ctx2.target_coord = Some(ow(12, 64, 0));
    let b2 = handle_tool_use(ToolKind::ChainBrush, &b1.updated_tool_data.unwrap(), &brush_ctx2);
    let chain_sel = b2.updated_tool_data.unwrap();

    let mut cc_ctx = ToolInteractionContext::new(player, ow(0, 64, 0));
    cc_ctx.target_machine = Some(NetworkMachineData::new(
        ow(1, 64, 0),
        "NTW_EXPANSION_CHAIN_PUSHER",
        NodeType::ChainPusher,
    ));
    let cc_res = handle_tool_use(ToolKind::ChainConfigurator, &chain_sel, &cc_ctx);
    assert!(cc_res.success);
    assert!(matches!(
        cc_res.effects.as_slice(),
        [ToolEffect::BindChainTargets { machine_coord, targets }]
            if machine_coord == &ow(1, 64, 0) && targets == &vec![ow(10, 64, 0), ow(12, 64, 0)]
    ));

    // 11. ChannelConfigurator (EnderDrive channel copy/paste)
    let mut ender_src =
        NetworkMachineData::new(ow(20, 64, 0), "NTW_EXPANSION_ENDER_DRIVE", NodeType::EnderDrive);
    ender_src.extra = serde_json::json!({ "channel_id": "vault-7" });
    let mut ch_copy = ToolInteractionContext::new(player, ow(20, 64, 1));
    ch_copy.sneaking = true;
    ch_copy.target_machine = Some(ender_src);
    let ch_data = handle_tool_use(ToolKind::ChannelConfigurator, &ToolData::None, &ch_copy)
        .updated_tool_data
        .unwrap();

    let mut ch_paste = ToolInteractionContext::new(player, ow(21, 64, 1));
    ch_paste.target_machine = Some(NetworkMachineData::new(
        ow(21, 64, 0),
        "NTW_EXPANSION_ENDER_DRIVE",
        NodeType::EnderDrive,
    ));
    let ch_res = handle_tool_use(ToolKind::ChannelConfigurator, &ch_data, &ch_paste);
    assert!(ch_res.success);
    assert!(matches!(
        ch_res.effects.as_slice(),
        [ToolEffect::SetEnderDriveChannel { coord, channel_id }]
            if coord == &ow(21, 64, 0) && channel_id == "vault-7"
    ));

    // 12. ContainerFiller
    let mut cf_set = ToolInteractionContext::new(player, ow(0, 64, 0));
    cf_set.sneaking = true;
    cf_set.secondary_item = Some(StoredItemStack::new(
        ItemKey::vanilla("minecraft:torch"),
        64,
    ));
    let cf_data = handle_tool_use(ToolKind::ContainerFiller, &ToolData::None, &cf_set)
        .updated_tool_data
        .unwrap();

    let mut cf_use = ToolInteractionContext::new(player, ow(0, 64, 0));
    cf_use.network_stats = Some(stats);
    cf_use.target_coord = Some(ow(2, 64, 2));
    let cf_res = handle_tool_use(ToolKind::ContainerFiller, &cf_data, &cf_use);
    assert!(cf_res.success);
    assert!(matches!(
        cf_res.effects[0],
        ToolEffect::FillContainerFromNetwork { amount: 64, .. }
    ));

    // 13. CollectRune (bind to controller, toggle off, toggle on)
    let mut cr_bind = ToolInteractionContext::new(player, ow(0, 64, 1));
    cr_bind.sneaking = true;
    cr_bind.target_machine = Some(NetworkMachineData::new(
        ctrl_coord.clone(),
        "NTW_CONTROLLER",
        NodeType::Controller,
    ));
    let cr_res = handle_tool_use(ToolKind::CollectRune, &ToolData::None, &cr_bind);
    assert!(cr_res.success);
    let cr_on = cr_res.updated_tool_data.unwrap();
    assert_eq!(collect_rune_target(&cr_on), Some(&ctrl_coord));

    let cr_off = handle_tool_use(
        ToolKind::CollectRune,
        &cr_on,
        &ToolInteractionContext::new(player, ow(0, 64, 1)),
    )
    .updated_tool_data
    .unwrap();
    assert_eq!(collect_rune_target(&cr_off), None);
}

// ============================================================================
// 6. Commands & Tab Completion
// ============================================================================

#[test]
fn commands_and_tab_completion() {
    // --- 6a. Root aliases & `/akai networks` parsing ---
    assert_eq!(NETWORKS_COMMAND_ALIASES, &["networks", "ntw", "netex"]);
    assert_eq!(parse_command_line("/networks").unwrap(), NetworksCommand::Help);
    assert_eq!(parse_command_line("/ntw help").unwrap(), NetworksCommand::Help);
    assert_eq!(parse_command_line("/netex guide").unwrap(), NetworksCommand::Guide);
    assert_eq!(
        parse_command_line("/akai networks status").unwrap(),
        NetworksCommand::Status
    );
    assert_eq!(
        parse_command_line("/akai ntw give ntw_controller 4 Steve").unwrap(),
        NetworksCommand::Give {
            item_id: "NTW_CONTROLLER".to_string(),
            amount: 4,
            target_player: Some("Steve".to_string()),
        }
    );
    assert_eq!(
        parse_command_line("/networks list cargo").unwrap(),
        NetworksCommand::List {
            category: Some("cargo".to_string()),
        }
    );
    assert_eq!(
        parse_command_line("/networks inspect").unwrap(),
        NetworksCommand::Inspect
    );
    assert_eq!(
        parse_command_line("/networks storage add 500").unwrap(),
        NetworksCommand::Storage(StorageSubcommand::Add { amount: 500 })
    );
    assert_eq!(
        parse_command_line("/networks clearcache").unwrap(),
        NetworksCommand::ClearCache
    );
    assert_eq!(
        parse_command_line("/networks debug on").unwrap(),
        NetworksCommand::Debug {
            enabled: Some(true),
        }
    );
    assert_eq!(
        parse_command_line("/akai networks reload").unwrap(),
        NetworksCommand::Reload
    );

    // --- 6b. Execution for player vs OP across all subcommands ---
    let base_ctx = CommandContext {
        sender_uuid: Some(0x1234u128),
        sender_name: "Alice".to_string(),
        is_op: false,
        status: RuntimeStatusSnapshot {
            network_count: 3,
            total_nodes: 120,
            open_gui_sessions: 2,
            debug_enabled: false,
            cached_entries: 45,
        },
        registered_items: vec![
            CatalogItemInfo {
                item_id: "NTW_CONTROLLER".to_string(),
                category: "core".to_string(),
            },
            CatalogItemInfo {
                item_id: "NTW_PUSHER".to_string(),
                category: "cargo".to_string(),
            },
        ],
        inspected_network: Some(NetworkStatsSummary {
            controller: ow(0, 64, 0),
            node_count: 15,
            max_nodes: 2000,
            power_stored: 10_000,
            power_capacity: 100_000,
            stored_item_types: 8,
            quantum_count: 1,
            drawer_count: 1,
            drive_count: 1,
            highlight_enabled: false,
        }),
        targeted_storage: Some(TargetedStorageSnapshot {
            coord: ow(1, 64, 0),
            item_label: "Diamond".to_string(),
            amount: 500,
            limit: 65_536,
            locked: false,
            void_excess: false,
        }),
    };

    // Player-accessible commands succeed
    assert!(execute_command(NetworksCommand::Help, &base_ctx).success);
    let guide_out = execute_command(NetworksCommand::Guide, &base_ctx);
    assert!(guide_out.success);
    assert!(matches!(guide_out.actions[0], CommandAction::OpenGui { .. }));
    assert!(execute_command(NetworksCommand::Status, &base_ctx).success);
    assert!(execute_command(NetworksCommand::List { category: None }, &base_ctx).success);
    assert!(execute_command(NetworksCommand::Inspect, &base_ctx).success);
    assert!(
        execute_command(NetworksCommand::Storage(StorageSubcommand::Info), &base_ctx).success
    );

    // Admin commands denied for non-OP
    for admin_cmd in [
        NetworksCommand::Give {
            item_id: "NTW_CONTROLLER".to_string(),
            amount: 1,
            target_player: None,
        },
        NetworksCommand::ClearCache,
        NetworksCommand::Debug {
            enabled: Some(true),
        },
        NetworksCommand::Reload,
    ] {
        let denied = execute_command(admin_cmd, &base_ctx);
        assert!(!denied.success);
    }

    // Admin commands succeed for OP and emit actions
    let op_ctx = CommandContext {
        is_op: true,
        ..base_ctx
    };
    let give_ok = execute_command(
        NetworksCommand::Give {
            item_id: "NTW_CONTROLLER".to_string(),
            amount: 2,
            target_player: None,
        },
        &op_ctx,
    );
    assert!(give_ok.success);
    assert_eq!(
        give_ok.actions,
        vec![CommandAction::GiveItem {
            target_player: "Alice".to_string(),
            item_id: "NTW_CONTROLLER".to_string(),
            amount: 2,
        }]
    );

    let cc_ok = execute_command(NetworksCommand::ClearCache, &op_ctx);
    assert!(cc_ok.success);
    assert_eq!(cc_ok.actions, vec![CommandAction::ClearAllCaches]);

    let dbg_ok = execute_command(
        NetworksCommand::Debug {
            enabled: Some(true),
        },
        &op_ctx,
    );
    assert!(dbg_ok.success);
    assert_eq!(
        dbg_ok.actions,
        vec![CommandAction::SetDebugMode { enabled: true }]
    );

    let rel_ok = execute_command(NetworksCommand::Reload, &op_ctx);
    assert!(rel_ok.success);
    assert_eq!(rel_ok.actions, vec![CommandAction::ReloadConfig]);

    // --- 6c. Tab completion suggestions ---
    let player_subs = suggest_subcommands("", false);
    assert_eq!(player_subs.len(), PLAYER_SUBCOMMANDS.len());
    assert!(!player_subs.contains(&"give"));

    let op_subs = suggest_subcommands("", true);
    assert_eq!(
        op_subs.len(),
        PLAYER_SUBCOMMANDS.len() + ADMIN_SUBCOMMANDS.len()
    );
    assert!(op_subs.contains(&"give"));
    assert!(op_subs.contains(&"reload"));

    let all_ids = ["NTW_CONTROLLER", "NTW_GRID", "NTW_PUSHER", "NTW_PURGER"];
    let categories = ["core", "cargo", "storage", "tools"];

    assert_eq!(
        suggest_item_ids("ntw_p", &all_ids),
        vec!["NTW_PURGER", "NTW_PUSHER"]
    );
    assert_eq!(
        suggest_arguments(&["give", "grid"], true, &all_ids, &categories),
        vec!["NTW_GRID"]
    );
    assert!(
        suggest_arguments(&["give", "grid"], false, &all_ids, &categories).is_empty(),
        "non-OP should not get give completions"
    );
    assert_eq!(
        suggest_arguments(&["list", "ca"], false, &all_ids, &categories),
        vec!["cargo"]
    );
    assert_eq!(
        suggest_arguments(&["debug", "o"], true, &all_ids, &categories),
        vec!["on", "off"]
    );
    assert_eq!(
        suggest_arguments(&["storage", ""], false, &all_ids, &categories),
        vec!["info"]
    );
    assert_eq!(
        suggest_arguments(&["storage", ""], true, &all_ids, &categories),
        vec!["info", "add", "reduce"]
    );
}
