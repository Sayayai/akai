//! 100% Vanilla-Client Interactive Survival Workbenches for NetworksExpansion.
//!
//! Renders strictly 6-row (54-slot) virtual chest GUIs for:
//! - `EnhancedCraftingTable` ("增强型工作台")
//! - `ExpansionWorkbench` ("网络拓展工作台")
//! - `QuantumWorkbench` ("网络量子工作台")
//! - `StorageUnitUpgradeTable` ("存储单元升级台")
//!
//! Includes a built-in paginated recipe selector / auto-fill strip so vanilla
//! Minecraft players can craft any NetworksExpansion recipe smoothly without
//! manually dragging custom items into the 3×3 matrix.

use std::collections::HashMap;

use super::crafting::{CraftingRecipe, RecipeRegistry};
use super::gui::{ClickType, GuiSlotItem, GuiView, SlotTag};
use super::items::{all_items, all_recipes, find_item, to_item_key};
use super::types::{BlockCoord, CraftType, ItemKey, MatchOption, NodeType, StoredItemStack};

// ============================================================================
// Slot Constants (6-row / 54-slot Vanilla Chest GUI)
// ============================================================================

/// 3×3 crafting matrix slots (rows 1..=3, cols 1..=3).
pub const MATRIX_SLOTS: [usize; 9] = [10, 11, 12, 19, 20, 21, 28, 29, 30];

/// Live recipe output preview slot (row 2, col 5).
pub const OUTPUT_SLOT: usize = 23;

/// Status arrow indicator between matrix and output (row 2, col 4).
pub const STATUS_ARROW_SLOT: usize = 22;

/// Craft 1× button slot (row 3, col 5).
pub const CRAFT_X1_SLOT: usize = 32;

/// Craft up to 64× button slot (row 3, col 6).
pub const CRAFT_X64_SLOT: usize = 33;

/// Clear 3×3 crafting matrix button slot (row 4, col 2).
pub const CLEAR_MATRIX_SLOT: usize = 38;

/// Previous recipe page button slot (row 5, col 0).
pub const PREV_RECIPE_PAGE_SLOT: usize = 45;

/// Close workbench GUI button slot (row 5, col 4).
pub const CLOSE_SLOT: usize = 49;

/// Next recipe page button slot (row 5, col 8).
pub const NEXT_RECIPE_PAGE_SLOT: usize = 53;

/// Quick-fill recipe selector slots along the bottom bar (row 5, flanking `CLOSE_SLOT`).
pub const RECIPE_SLOTS: [usize; 6] = [46, 47, 48, 50, 51, 52];

/// Top-center workbench info badge slot (row 0, col 4).
pub const INFO_BADGE_SLOT: usize = 4;

// ============================================================================
// Public Types
// ============================================================================

/// Per-player active workbench GUI session state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkbenchSession {
    pub coord: Option<BlockCoord>,
    pub craft_type: CraftType,
    pub matrix: [Option<ItemKey>; 9],
    pub recipe_page: usize,
    pub zh: bool,
    pub window: Option<i32>,
    pub last_title: String,
}

impl WorkbenchSession {
    pub fn new(coord: Option<BlockCoord>, craft_type: CraftType, zh: bool) -> Self {
        Self {
            coord,
            craft_type,
            matrix: Default::default(),
            recipe_page: 0,
            zh,
            window: None,
            last_title: String::new(),
        }
    }

    pub fn clear_matrix(&mut self) {
        self.matrix = Default::default();
    }

    pub fn load_recipe(&mut self, recipe: &CraftingRecipe) {
        self.matrix = recipe.inputs.clone();
    }
}

/// Player inventory abstraction for survival crafting ingredient checks,
/// atomic consumption, and output delivery.
pub trait PlayerInventoryAccess {
    fn count_item(&self, key: &ItemKey) -> i64;
    fn consume_items(&mut self, required: &[(ItemKey, i64)]) -> bool;
    fn give_item(&mut self, key: &ItemKey, amount: i64) -> bool;
}

/// Deterministic in-memory player inventory implementation for unit & integration tests.
#[derive(Clone, Debug, Default)]
pub struct MockPlayerInventory {
    pub items: HashMap<ItemKey, i64>,
}

impl MockPlayerInventory {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_item(mut self, key: ItemKey, amount: i64) -> Self {
        if amount > 0 {
            self.give_item(&key, amount);
        }
        self
    }

    fn find_matching_key(&self, target: &ItemKey) -> Option<ItemKey> {
        if self.items.contains_key(target) {
            return Some(target.clone());
        }
        self.items
            .keys()
            .find(|k| k.matches(target, MatchOption::CustomIdOrMaterial))
            .cloned()
    }
}

impl PlayerInventoryAccess for MockPlayerInventory {
    fn count_item(&self, key: &ItemKey) -> i64 {
        if let Some(&amt) = self.items.get(key) {
            return amt.max(0);
        }
        self.items
            .iter()
            .filter(|(k, _)| k.matches(key, MatchOption::CustomIdOrMaterial))
            .map(|(_, &amt)| amt.max(0))
            .sum()
    }

    fn consume_items(&mut self, required: &[(ItemKey, i64)]) -> bool {
        // Aggregate required amounts first so duplicate entries are validated atomically.
        let mut aggregated: Vec<(ItemKey, i64)> = Vec::new();
        for (key, amt) in required {
            if *amt <= 0 {
                continue;
            }
            if let Some((_, existing)) = aggregated
                .iter_mut()
                .find(|(k, _)| k.matches(key, MatchOption::CustomIdOrMaterial))
            {
                *existing = existing.saturating_add(*amt);
            } else {
                aggregated.push((key.clone(), *amt));
            }
        }

        // Phase 1: pre-check all requirements before mutating inventory.
        for (key, needed) in &aggregated {
            if self.count_item(key) < *needed {
                return false;
            }
        }

        // Phase 2: deduct items atomically.
        for (key, mut remaining) in aggregated {
            if let Some(entry) = self.items.get_mut(&key) {
                let take = (*entry).min(remaining);
                *entry -= take;
                remaining -= take;
                if *entry <= 0 {
                    self.items.remove(&key);
                }
            }
            if remaining > 0 {
                let matching_keys: Vec<ItemKey> = self
                    .items
                    .keys()
                    .filter(|k| k.matches(&key, MatchOption::CustomIdOrMaterial))
                    .cloned()
                    .collect();
                for mk in matching_keys {
                    if remaining <= 0 {
                        break;
                    }
                    if let Some(entry) = self.items.get_mut(&mk) {
                        let take = (*entry).min(remaining);
                        *entry -= take;
                        remaining -= take;
                        if *entry <= 0 {
                            self.items.remove(&mk);
                        }
                    }
                }
            }
        }

        true
    }

    fn give_item(&mut self, key: &ItemKey, amount: i64) -> bool {
        if amount <= 0 {
            return true;
        }
        if let Some(existing_key) = self.find_matching_key(key) {
            let entry = self.items.entry(existing_key).or_insert(0);
            *entry = entry.saturating_add(amount);
        } else {
            self.items.insert(key.clone(), amount);
        }
        true
    }
}

/// Outcome returned by `handle_workbench_click` and `craft_from_inventory`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorkbenchClickOutcome {
    Redraw,
    Crafted { output: StoredItemStack, times: i32 },
    MissingIngredients { missing: Vec<(ItemKey, i64)> },
    NoMatchingRecipe,
    Close,
    NoOp,
}

// ============================================================================
// Title, Registry & Recipe Helpers
// ============================================================================

/// Returns the localized workbench title for a given `CraftType`.
pub fn workbench_title(craft_type: CraftType, zh: bool) -> &'static str {
    match (craft_type, zh) {
        (CraftType::EnhancedCraftingTable, true) => "增强型工作台",
        (CraftType::EnhancedCraftingTable, false) => "Enhanced Crafting Table",
        (CraftType::ExpansionWorkbench, true) => "网络拓展工作台",
        (CraftType::ExpansionWorkbench, false) => "Expansion Workbench",
        (CraftType::QuantumWorkbench, true) => "网络量子工作台",
        (CraftType::QuantumWorkbench, false) => "Quantum Workbench",
        (CraftType::CraftingTable, true) => "工作台",
        (CraftType::CraftingTable, false) => "Crafting Table",
        (CraftType::AncientAltar, true) => "古代祭坛",
        (CraftType::AncientAltar, false) => "Ancient Altar",
        (CraftType::ArmorForge, true) => "盔甲锻造台",
        (CraftType::ArmorForge, false) => "Armor Forge",
        (CraftType::Compressor, true) => "压缩机",
        (CraftType::Compressor, false) => "Compressor",
        (CraftType::GrindStone, true) => "磨石",
        (CraftType::GrindStone, false) => "Grind Stone",
        (CraftType::Juicer, true) => "榨汁机",
        (CraftType::Juicer, false) => "Juicer",
        (CraftType::MagicWorkbench, true) => "魔法工作台",
        (CraftType::MagicWorkbench, false) => "Magic Workbench",
        (CraftType::OreCrusher, true) => "碎矿机",
        (CraftType::OreCrusher, false) => "Ore Crusher",
        (CraftType::PressureChamber, true) => "压力机",
        (CraftType::PressureChamber, false) => "Pressure Chamber",
        (CraftType::Smeltery, true) => "冶炼炉",
        (CraftType::Smeltery, false) => "Smeltery",
    }
}

/// Returns the localized title for a placed workbench `NodeType`, including
/// `NodeType::StorageUnitUpgradeTable` ("存储单元升级台").
pub fn workbench_title_for_node(node_type: NodeType, zh: bool) -> &'static str {
    match (node_type, zh) {
        (NodeType::NetworkCraftingTable, true) => "网络工作台",
        (NodeType::NetworkCraftingTable, false) => "Network Crafting Table",
        (NodeType::ExpansionWorkbench, true) => "网络拓展工作台",
        (NodeType::ExpansionWorkbench, false) => "Expansion Workbench",
        (NodeType::QuantumWorkbench, true) => "网络量子工作台",
        (NodeType::QuantumWorkbench, false) => "Quantum Workbench",
        (NodeType::StorageUnitUpgradeTable, true) => "存储单元升级台",
        (NodeType::StorageUnitUpgradeTable, false) => "Storage Unit Upgrade Table",
        (_, true) => "增强型工作台",
        (_, false) => "Enhanced Crafting Table",
    }
}

/// Builds a `RecipeRegistry` populated with all vanilla defaults plus all
/// NetworksExpansion recipes from `super::items::all_recipes()`.
pub fn build_full_recipe_registry(zh: bool) -> RecipeRegistry {
    let mut reg = RecipeRegistry::with_vanilla_defaults();
    for (idx, def) in all_recipes().iter().enumerate() {
        let mut inputs: [Option<ItemKey>; 9] = Default::default();
        for (slot_idx, ing) in def.ingredients.iter().enumerate() {
            if !ing.is_empty() {
                if let Some(item_def) = find_item(ing) {
                    inputs[slot_idx] = Some(to_item_key(item_def, zh));
                } else {
                    inputs[slot_idx] = Some(ItemKey::vanilla(*ing));
                }
            }
        }
        let out_key = find_item(def.output_id)
            .map(|d| to_item_key(d, zh))
            .unwrap_or_else(|| ItemKey::vanilla(def.output_id));
        let base_id = format!("ne:{}", def.output_id.to_ascii_lowercase());
        let recipe_id = if reg.get_recipe(&base_id).is_some() {
            format!("{base_id}#{idx}")
        } else {
            base_id
        };
        reg.register_recipe(CraftingRecipe {
            id: recipe_id,
            craft_type: def.craft_type,
            inputs,
            output: StoredItemStack::new(out_key, i64::from(def.output_amount)),
            shapeless: false,
        });
    }
    reg
}

/// Aggregates duplicate slots in a recipe's 3×3 matrix into exact `(ItemKey, count)`
/// pairs preserving deterministic first-seen order.
pub fn required_ingredients_for_recipe(recipe: &CraftingRecipe) -> Vec<(ItemKey, i64)> {
    recipe.aggregated_inputs()
}

/// Returns all recipes belonging to `craft_type` in stable sorted order by `recipe.id`.
pub fn recipes_for_workbench<'a>(
    recipes: &'a RecipeRegistry,
    craft_type: CraftType,
) -> Vec<&'a CraftingRecipe> {
    let mut list: Vec<&'a CraftingRecipe> = recipes
        .all_recipes()
        .iter()
        .filter(|r| r.craft_type == craft_type)
        .collect();
    list.sort_by(|a, b| a.id.cmp(&b.id));
    list
}

/// Attempts to craft `recipe` up to `max_times` times using items from `inv`.
///
/// Crafts as many times as player inventory allows (up to `max_times.max(1)`).
/// If the player cannot afford even 1× craft, returns `MissingIngredients`
/// listing each missing `(ItemKey, shortage)` without modifying `inv`.
pub fn craft_from_inventory(
    recipe: &CraftingRecipe,
    max_times: i32,
    inv: &mut dyn PlayerInventoryAccess,
) -> WorkbenchClickOutcome {
    let target_times = max_times.max(1);
    let required = required_ingredients_for_recipe(recipe);
    if required.is_empty() {
        return WorkbenchClickOutcome::NoMatchingRecipe;
    }

    let mut missing: Vec<(ItemKey, i64)> = Vec::new();
    let mut max_affordable: i64 = i64::from(target_times);

    for (key, per_craft) in &required {
        if *per_craft <= 0 {
            continue;
        }
        let have = inv.count_item(key).max(0);
        if have < *per_craft {
            missing.push((key.clone(), *per_craft - have));
        }
        max_affordable = max_affordable.min(have / *per_craft);
    }

    if !missing.is_empty() || max_affordable <= 0 {
        return WorkbenchClickOutcome::MissingIngredients { missing };
    }

    let times = max_affordable.min(i64::from(target_times)) as i32;
    let total_required: Vec<(ItemKey, i64)> = required
        .iter()
        .map(|(k, amt)| (k.clone(), amt.saturating_mul(i64::from(times))))
        .collect();

    if !inv.consume_items(&total_required) {
        return WorkbenchClickOutcome::MissingIngredients {
            missing: total_required,
        };
    }

    let total_output = recipe.output.amount.saturating_mul(i64::from(times));
    if !inv.give_item(&recipe.output.key, total_output) {
        // Roll back consumed ingredients to guarantee zero item loss.
        for (k, amt) in &total_required {
            let _ = inv.give_item(k, *amt);
        }
        return WorkbenchClickOutcome::NoOp;
    }

    WorkbenchClickOutcome::Crafted {
        output: StoredItemStack::new(recipe.output.key.clone(), total_output),
        times,
    }
}

// ============================================================================
// Rendering (Strictly 6-row / 54-slot Vanilla Chest GUI)
// ============================================================================

fn total_recipe_pages(recipe_count: usize) -> usize {
    let per_page = RECIPE_SLOTS.len();
    recipe_count.max(1).div_ceil(per_page)
}

fn localized_item_label(key: &ItemKey, zh: bool) -> String {
    if let Some(cid) = &key.custom_item_id
        && let Some(def) = find_item(cid)
    {
        return if zh {
            def.name_zh.to_string()
        } else {
            def.name_en.to_string()
        };
    }
    key.searchable_name()
}

fn workbench_icon_material(craft_type: CraftType) -> &'static str {
    match craft_type {
        CraftType::EnhancedCraftingTable => "minecraft:crafting_table",
        CraftType::ExpansionWorkbench => "minecraft:smithing_table",
        CraftType::QuantumWorkbench => "minecraft:enchanting_table",
        CraftType::CraftingTable => "minecraft:crafting_table",
        _ => "minecraft:cartography_table",
    }
}

/// Renders a 6-row (54-slot) vanilla chest GUI for the active `WorkbenchSession`.
pub fn render_workbench_gui(
    session: &WorkbenchSession,
    recipes: &RecipeRegistry,
    inv: &dyn PlayerInventoryAccess,
) -> GuiView {
    let base_title = workbench_title(session.craft_type, session.zh);
    render_workbench_gui_with_title(session, base_title, recipes, inv)
}

/// Renders a 6-row (54-slot) vanilla chest GUI titled for `StorageUnitUpgradeTable`
/// ("存储单元升级台" / "Storage Unit Upgrade Table").
pub fn render_storage_upgrade_table_gui(
    session: &WorkbenchSession,
    recipes: &RecipeRegistry,
    inv: &dyn PlayerInventoryAccess,
) -> GuiView {
    let base_title = workbench_title_for_node(NodeType::StorageUnitUpgradeTable, session.zh);
    render_workbench_gui_with_title(session, base_title, recipes, inv)
}

/// Renders a 6-row (54-slot) vanilla chest GUI titled for a specific placed workbench `NodeType`.
pub fn render_workbench_gui_for_node(
    session: &WorkbenchSession,
    node_type: NodeType,
    recipes: &RecipeRegistry,
    inv: &dyn PlayerInventoryAccess,
) -> GuiView {
    let base_title = workbench_title_for_node(node_type, session.zh);
    render_workbench_gui_with_title(session, base_title, recipes, inv)
}

fn render_workbench_gui_with_title(
    session: &WorkbenchSession,
    base_title: &str,
    recipes: &RecipeRegistry,
    inv: &dyn PlayerInventoryAccess,
) -> GuiView {
    let zh = session.zh;
    let wb_recipes = recipes_for_workbench(recipes, session.craft_type);
    let per_page = RECIPE_SLOTS.len();
    let total_pages = total_recipe_pages(wb_recipes.len());
    let cur_page = session.recipe_page.min(total_pages.saturating_sub(1));

    let title = format!("§6{base_title} ({}/{})", cur_page + 1, total_pages);
    let mut view = GuiView::new(title, 6);

    // Top-center workbench info badge (slot 4)
    let info_lore = if zh {
        vec![
            format!("§7当前工作台配方: §e{}", wb_recipes.len()),
            format!("§7网络拓展物品总数: §b{}", all_items().len()),
            "§7点击底栏配方可一键自动填充 3×3 合成槽".to_string(),
        ]
    } else {
        vec![
            format!("§7Workbench Recipes: §e{}", wb_recipes.len()),
            format!("§7Registered Items: §b{}", all_items().len()),
            "§7Click any recipe below to auto-fill the 3x3 matrix".to_string(),
        ]
    };
    view.set_slot(
        INFO_BADGE_SLOT,
        GuiSlotItem::icon(
            workbench_icon_material(session.craft_type),
            format!("§6{base_title}"),
        )
        .with_lore(info_lore),
    );

    // 3×3 Crafting Matrix (slots 10, 11, 12, 19, 20, 21, 28, 29, 30)
    for (m_idx, &slot_pos) in MATRIX_SLOTS.iter().enumerate() {
        if let Some(key) = &session.matrix[m_idx] {
            let have = inv.count_item(key);
            let label = localized_item_label(key, zh);
            let lore = if zh {
                vec![
                    format!("§7背包持有: §f{have}"),
                    "§e右键: 清除该槽位".to_string(),
                ]
            } else {
                vec![
                    format!("§7In Inventory: §f{have}"),
                    "§eRight-click: Clear slot".to_string(),
                ]
            };
            view.set_slot(
                slot_pos,
                GuiSlotItem::icon(key.item_id.clone(), format!("§f{label}"))
                    .with_lore(lore)
                    .with_item_key(key.clone())
                    .with_tag(SlotTag::CraftMatrix {
                        matrix_index: m_idx,
                    }),
            );
        } else {
            let empty_name = if zh {
                "§7合成槽"
            } else {
                "§7Crafting Slot"
            };
            view.set_slot(
                slot_pos,
                GuiSlotItem::icon("minecraft:light_gray_stained_glass_pane", empty_name)
                    .with_tag(SlotTag::CraftMatrix {
                        matrix_index: m_idx,
                    }),
            );
        }
    }

    // Live Recipe Output Preview (slot 23) + Status Arrow (slot 22)
    if let Some(matched) = recipes.find_match(session.craft_type, &session.matrix) {
        let required = required_ingredients_for_recipe(matched);
        let mut all_ok = true;
        let mut lore = Vec::new();
        if zh {
            lore.push(format!("§7产出数量: §a{}", matched.output.amount));
            lore.push("§7所需材料:".to_string());
        } else {
            lore.push(format!("§7Output Amount: §a{}", matched.output.amount));
            lore.push("§7Required Ingredients:".to_string());
        }

        for (ing_key, needed) in &required {
            let have = inv.count_item(ing_key);
            let ok = have >= *needed;
            if !ok {
                all_ok = false;
            }
            let ing_name = localized_item_label(ing_key, zh);
            if ok {
                lore.push(format!("§a✔ {ing_name} ({have}/{needed})"));
            } else {
                lore.push(format!("§c✘ {ing_name} ({have}/{needed})"));
            }
        }

        if zh {
            lore.push("§e左键: 合成 x1 | Shift+左键: 合成 x64".to_string());
        } else {
            lore.push("§eLeft-click: Craft x1 | Shift+Left: Craft x64".to_string());
        }

        let arrow_pane = if all_ok {
            "minecraft:lime_stained_glass_pane"
        } else {
            "minecraft:red_stained_glass_pane"
        };
        let arrow_name = match (all_ok, zh) {
            (true, true) => "§a✔ 材料充足",
            (true, false) => "§a✔ Ready to Craft",
            (false, true) => "§c✘ 缺少材料",
            (false, false) => "§c✘ Missing Ingredients",
        };
        view.set_slot(STATUS_ARROW_SLOT, GuiSlotItem::icon(arrow_pane, arrow_name));

        let out_label = localized_item_label(&matched.output.key, zh);
        view.set_slot(
            OUTPUT_SLOT,
            GuiSlotItem::icon(matched.output.key.item_id.clone(), format!("§a{out_label}"))
                .with_count(matched.output.amount.clamp(1, 64) as i32)
                .with_lore(lore)
                .with_glint(all_ok)
                .with_item_key(matched.output.key.clone())
                .with_tag(SlotTag::CraftOutput),
        );
    } else {
        view.set_slot(
            STATUS_ARROW_SLOT,
            GuiSlotItem::filler_pane("minecraft:gray_stained_glass_pane"),
        );
        let no_match_name = if zh {
            "§7无匹配配方"
        } else {
            "§7No Matching Recipe"
        };
        let no_match_lore = if zh {
            vec!["§8请从下方配方栏选择配方自动填充".to_string()]
        } else {
            vec!["§8Select a recipe below to auto-fill the matrix".to_string()]
        };
        view.set_slot(
            OUTPUT_SLOT,
            GuiSlotItem::icon("minecraft:barrier", no_match_name)
                .with_lore(no_match_lore)
                .with_tag(SlotTag::CraftOutput),
        );
    }

    // Craft x1, Craft x64, Clear Matrix controls
    view.set_slot(
        CRAFT_X1_SLOT,
        GuiSlotItem::icon(
            "minecraft:lime_dye",
            if zh { "§a合成 x1" } else { "§aCraft x1" },
        )
        .with_lore(vec![if zh {
            "§7从背包扣除材料并合成 1 次".to_string()
        } else {
            "§7Consume ingredients from inventory and craft 1x".to_string()
        }])
        .with_tag(SlotTag::CraftX1),
    );

    view.set_slot(
        CRAFT_X64_SLOT,
        GuiSlotItem::icon(
            "minecraft:emerald",
            if zh { "§a合成 x64" } else { "§aCraft x64" },
        )
        .with_lore(vec![if zh {
            "§7尽可能连续合成最多 64 次".to_string()
        } else {
            "§7Craft as many times as possible up to 64x".to_string()
        }])
        .with_tag(SlotTag::CraftX64),
    );

    view.set_slot(
        CLEAR_MATRIX_SLOT,
        GuiSlotItem::icon(
            "minecraft:red_dye",
            if zh {
                "§c清空合成槽"
            } else {
                "§cClear Matrix"
            },
        )
        .with_lore(vec![if zh {
            "§7清空当前 3×3 合成网格".to_string()
        } else {
            "§7Clear all 9 slots in the 3x3 matrix".to_string()
        }])
        .with_tag(SlotTag::ClearCraftingGrid),
    );

    // Bottom Recipe Selector & Navigation Bar (Row 5: slots 45..=53)
    view.set_slot(
        PREV_RECIPE_PAGE_SLOT,
        GuiSlotItem::icon(
            "minecraft:arrow",
            if zh { "§e上一页" } else { "§ePrevious Page" },
        )
        .with_lore(vec![format!("§7({}/{})", cur_page + 1, total_pages)])
        .with_tag(SlotTag::PrevPage),
    );

    let start = cur_page * per_page;
    for (offset, &slot_pos) in RECIPE_SLOTS.iter().enumerate() {
        if let Some(recipe) = wb_recipes.get(start + offset) {
            let required = required_ingredients_for_recipe(recipe);
            let craftable = !required.is_empty()
                && required
                    .iter()
                    .all(|(k, amt)| inv.count_item(k) >= *amt);
            let label = localized_item_label(&recipe.output.key, zh);
            let status_line = match (craftable, zh) {
                (true, true) => "§a✔ 材料充足",
                (true, false) => "§a✔ Craftable",
                (false, true) => "§c✘ 缺少材料",
                (false, false) => "§c✘ Missing Ingredients",
            };
            let hint_line = if zh {
                "§e点击自动填充配方"
            } else {
                "§eClick to auto-fill recipe"
            };
            view.set_slot(
                slot_pos,
                GuiSlotItem::icon(recipe.output.key.item_id.clone(), format!("§b{label}"))
                    .with_count(recipe.output.amount.clamp(1, 64) as i32)
                    .with_lore(vec![status_line.to_string(), hint_line.to_string()])
                    .with_glint(craftable)
                    .with_item_key(recipe.output.key.clone())
                    .with_tag(SlotTag::GuideEntry {
                        item_id: recipe.id.clone(),
                    }),
            );
        }
    }

    view.set_slot(
        CLOSE_SLOT,
        GuiSlotItem::icon(
            "minecraft:barrier",
            if zh { "§c关闭" } else { "§cClose" },
        )
        .with_tag(SlotTag::Close),
    );

    view.set_slot(
        NEXT_RECIPE_PAGE_SLOT,
        GuiSlotItem::icon(
            "minecraft:arrow",
            if zh { "§e下一页" } else { "§eNext Page" },
        )
        .with_lore(vec![format!("§7({}/{})", cur_page + 1, total_pages)])
        .with_tag(SlotTag::NextPage),
    );

    // Fill decorative panes for remaining empty slots
    view.fill_row_with_pane(5, "minecraft:black_stained_glass_pane");
    view.fill_empty_with_pane("minecraft:gray_stained_glass_pane");
    view
}

// ============================================================================
// Click Handling
// ============================================================================

/// Processes a vanilla chest GUI click inside an active `WorkbenchSession`.
pub fn handle_workbench_click(
    session: &mut WorkbenchSession,
    slot: usize,
    click: ClickType,
    recipes: &RecipeRegistry,
    inv: &mut dyn PlayerInventoryAccess,
) -> WorkbenchClickOutcome {
    if slot == CLOSE_SLOT {
        return WorkbenchClickOutcome::Close;
    }

    if slot == CLEAR_MATRIX_SLOT {
        session.clear_matrix();
        return WorkbenchClickOutcome::Redraw;
    }

    if slot == PREV_RECIPE_PAGE_SLOT {
        if session.recipe_page > 0 {
            session.recipe_page -= 1;
            return WorkbenchClickOutcome::Redraw;
        }
        return WorkbenchClickOutcome::NoOp;
    }

    if slot == NEXT_RECIPE_PAGE_SLOT {
        let wb_recipes = recipes_for_workbench(recipes, session.craft_type);
        let total_pages = total_recipe_pages(wb_recipes.len());
        if session.recipe_page + 1 < total_pages {
            session.recipe_page += 1;
            return WorkbenchClickOutcome::Redraw;
        }
        return WorkbenchClickOutcome::NoOp;
    }

    // Quick-fill recipe selector slots
    if let Some(offset) = RECIPE_SLOTS.iter().position(|&s| s == slot) {
        let wb_recipes = recipes_for_workbench(recipes, session.craft_type);
        let total_pages = total_recipe_pages(wb_recipes.len());
        let cur_page = session.recipe_page.min(total_pages.saturating_sub(1));
        let idx = cur_page * RECIPE_SLOTS.len() + offset;
        if let Some(recipe) = wb_recipes.get(idx) {
            session.load_recipe(recipe);
            return WorkbenchClickOutcome::Redraw;
        }
        return WorkbenchClickOutcome::NoOp;
    }

    // Matrix slot right-click clears that slot
    if let Some(matrix_idx) = MATRIX_SLOTS.iter().position(|&s| s == slot) {
        if matches!(click, ClickType::Right | ClickType::ShiftRight)
            && session.matrix[matrix_idx].is_some()
        {
            session.matrix[matrix_idx] = None;
            return WorkbenchClickOutcome::Redraw;
        }
        return WorkbenchClickOutcome::NoOp;
    }

    // Craft buttons & output slot
    if slot == CRAFT_X1_SLOT {
        return match recipes.find_match(session.craft_type, &session.matrix) {
            Some(recipe) => craft_from_inventory(recipe, 1, inv),
            None => WorkbenchClickOutcome::NoMatchingRecipe,
        };
    }

    if slot == CRAFT_X64_SLOT {
        return match recipes.find_match(session.craft_type, &session.matrix) {
            Some(recipe) => craft_from_inventory(recipe, 64, inv),
            None => WorkbenchClickOutcome::NoMatchingRecipe,
        };
    }

    if slot == OUTPUT_SLOT {
        return match recipes.find_match(session.craft_type, &session.matrix) {
            Some(recipe) => match click {
                ClickType::Left => craft_from_inventory(recipe, 1, inv),
                ClickType::ShiftLeft | ClickType::ShiftRight => {
                    craft_from_inventory(recipe, 64, inv)
                }
                _ => WorkbenchClickOutcome::NoOp,
            },
            None => WorkbenchClickOutcome::NoMatchingRecipe,
        };
    }

    WorkbenchClickOutcome::NoOp
}

// ============================================================================
// Unit Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn key_for(id: &str, zh: bool) -> ItemKey {
        find_item(id)
            .map(|d| to_item_key(d, zh))
            .unwrap_or_else(|| ItemKey::vanilla(id))
    }

    #[test]
    fn renders_all_four_workbench_types_in_zh_and_en() {
        let recipes = build_full_recipe_registry(true);
        let inv = MockPlayerInventory::new();

        // 1. EnhancedCraftingTable
        let s_enh_zh = WorkbenchSession::new(None, CraftType::EnhancedCraftingTable, true);
        let v_enh_zh = render_workbench_gui(&s_enh_zh, &recipes, &inv);
        assert_eq!(v_enh_zh.rows, 6);
        assert_eq!(v_enh_zh.slot_count(), 54);
        assert!(v_enh_zh.title.contains("增强型工作台"));

        let s_enh_en = WorkbenchSession::new(None, CraftType::EnhancedCraftingTable, false);
        let v_enh_en = render_workbench_gui(&s_enh_en, &recipes, &inv);
        assert!(v_enh_en.title.contains("Enhanced Crafting Table"));

        // 2. ExpansionWorkbench
        let s_exp_zh = WorkbenchSession::new(None, CraftType::ExpansionWorkbench, true);
        let v_exp_zh = render_workbench_gui(&s_exp_zh, &recipes, &inv);
        assert_eq!(v_exp_zh.rows, 6);
        assert!(v_exp_zh.title.contains("网络拓展工作台"));

        let s_exp_en = WorkbenchSession::new(None, CraftType::ExpansionWorkbench, false);
        let v_exp_en = render_workbench_gui(&s_exp_en, &recipes, &inv);
        assert!(v_exp_en.title.contains("Expansion Workbench"));

        // 3. QuantumWorkbench
        let s_q_zh = WorkbenchSession::new(None, CraftType::QuantumWorkbench, true);
        let v_q_zh = render_workbench_gui(&s_q_zh, &recipes, &inv);
        assert_eq!(v_q_zh.rows, 6);
        assert!(v_q_zh.title.contains("网络量子工作台"));

        let s_q_en = WorkbenchSession::new(None, CraftType::QuantumWorkbench, false);
        let v_q_en = render_workbench_gui(&s_q_en, &recipes, &inv);
        assert!(v_q_en.title.contains("Quantum Workbench"));

        // 4. StorageUnitUpgradeTable
        let s_up_zh = WorkbenchSession::new(
            Some(BlockCoord::new("minecraft:overworld", 10, 64, -5)),
            CraftType::ExpansionWorkbench,
            true,
        );
        let v_up_zh = render_storage_upgrade_table_gui(&s_up_zh, &recipes, &inv);
        assert_eq!(v_up_zh.rows, 6);
        assert_eq!(v_up_zh.slot_count(), 54);
        assert!(v_up_zh.title.contains("存储单元升级台"));

        let s_up_en = WorkbenchSession::new(None, CraftType::ExpansionWorkbench, false);
        let v_up_en = render_storage_upgrade_table_gui(&s_up_en, &recipes, &inv);
        assert!(v_up_en.title.contains("Storage Unit Upgrade Table"));
    }

    #[test]
    fn recipe_pagination_and_auto_fill_work_deterministically() {
        let recipes = build_full_recipe_registry(true);
        let mut inv = MockPlayerInventory::new();
        let mut session = WorkbenchSession::new(None, CraftType::ExpansionWorkbench, true);

        let wb_recipes = recipes_for_workbench(&recipes, CraftType::ExpansionWorkbench);
        assert!(wb_recipes.len() > RECIPE_SLOTS.len());

        // Page 0 -> PrevPage is NoOp
        assert_eq!(
            handle_workbench_click(
                &mut session,
                PREV_RECIPE_PAGE_SLOT,
                ClickType::Left,
                &recipes,
                &mut inv
            ),
            WorkbenchClickOutcome::NoOp
        );

        // NextPage advances to page 1
        assert_eq!(
            handle_workbench_click(
                &mut session,
                NEXT_RECIPE_PAGE_SLOT,
                ClickType::Left,
                &recipes,
                &mut inv
            ),
            WorkbenchClickOutcome::Redraw
        );
        assert_eq!(session.recipe_page, 1);

        // Clicking first quick-fill slot on page 1 populates matrix with recipe #6
        let expected_recipe = wb_recipes[RECIPE_SLOTS.len()];
        assert_eq!(
            handle_workbench_click(
                &mut session,
                RECIPE_SLOTS[0],
                ClickType::Left,
                &recipes,
                &mut inv
            ),
            WorkbenchClickOutcome::Redraw
        );
        assert_eq!(session.matrix, expected_recipe.inputs);

        // Right-clicking a populated matrix slot clears just that slot
        let populated_idx = session
            .matrix
            .iter()
            .position(|s| s.is_some())
            .expect("recipe has at least one ingredient");
        assert_eq!(
            handle_workbench_click(
                &mut session,
                MATRIX_SLOTS[populated_idx],
                ClickType::Right,
                &recipes,
                &mut inv
            ),
            WorkbenchClickOutcome::Redraw
        );
        assert!(session.matrix[populated_idx].is_none());

        // Clear Matrix clears all 9 slots
        assert_eq!(
            handle_workbench_click(
                &mut session,
                CLEAR_MATRIX_SLOT,
                ClickType::Left,
                &recipes,
                &mut inv
            ),
            WorkbenchClickOutcome::Redraw
        );
        assert!(session.matrix.iter().all(Option::is_none));

        // Close returns Close
        assert_eq!(
            handle_workbench_click(&mut session, CLOSE_SLOT, ClickType::Left, &recipes, &mut inv),
            WorkbenchClickOutcome::Close
        );
    }

    #[test]
    fn craft_x1_craft_x64_and_missing_ingredients() {
        let recipes = build_full_recipe_registry(true);
        let recipe = recipes
            .get_recipe("ne:ntw_optic_glass")
            .expect("NTW_OPTIC_GLASS recipe must exist");
        let reqs = required_ingredients_for_recipe(recipe);
        assert!(!reqs.is_empty());

        let mut session = WorkbenchSession::new(None, recipe.craft_type, true);
        session.load_recipe(recipe);

        // Empty inventory -> MissingIngredients
        let mut inv = MockPlayerInventory::new();
        let view_missing = render_workbench_gui(&session, &recipes, &inv);
        let out_slot = view_missing.slots[OUTPUT_SLOT].as_ref().unwrap();
        assert!(!out_slot.glint);
        assert!(out_slot.lore.iter().any(|l| l.contains("§c✘")));

        let res_missing = handle_workbench_click(
            &mut session,
            CRAFT_X1_SLOT,
            ClickType::Left,
            &recipes,
            &mut inv,
        );
        match res_missing {
            WorkbenchClickOutcome::MissingIngredients { missing } => {
                assert_eq!(missing, reqs);
            }
            other => panic!("expected MissingIngredients, got {other:?}"),
        }

        // Give exact ingredients for 5 crafts
        for (k, amt) in &reqs {
            inv.give_item(k, amt * 5);
        }

        // Preview now shows green checkmarks and glint
        let view_ready = render_workbench_gui(&session, &recipes, &inv);
        let out_ready = view_ready.slots[OUTPUT_SLOT].as_ref().unwrap();
        assert!(out_ready.glint);
        assert!(out_ready.lore.iter().any(|l| l.contains("§a✔")));

        // Craft x1 via OUTPUT_SLOT Left-click
        let res_x1 = handle_workbench_click(
            &mut session,
            OUTPUT_SLOT,
            ClickType::Left,
            &recipes,
            &mut inv,
        );
        assert_eq!(
            res_x1,
            WorkbenchClickOutcome::Crafted {
                output: recipe.output.clone(),
                times: 1,
            }
        );

        // Craft x64 via Shift-Left on OUTPUT_SLOT -> crafts remaining 4x
        let res_x64 = handle_workbench_click(
            &mut session,
            OUTPUT_SLOT,
            ClickType::ShiftLeft,
            &recipes,
            &mut inv,
        );
        assert_eq!(
            res_x64,
            WorkbenchClickOutcome::Crafted {
                output: StoredItemStack::new(
                    recipe.output.key.clone(),
                    recipe.output.amount * 4,
                ),
                times: 4,
            }
        );
        assert_eq!(inv.count_item(&recipe.output.key), recipe.output.amount * 5);
        for (k, _) in &reqs {
            assert_eq!(inv.count_item(k), 0);
        }

        // Craft x64 button when inventory is now empty -> MissingIngredients
        assert!(matches!(
            handle_workbench_click(
                &mut session,
                CRAFT_X64_SLOT,
                ClickType::Left,
                &recipes,
                &mut inv
            ),
            WorkbenchClickOutcome::MissingIngredients { .. }
        ));
    }

    #[test]
    fn multi_step_survival_progression_crafting() {
        let recipes = build_full_recipe_registry(true);

        // Pick a real multi-step Networks chain:
        // Step 1: Craft NTW_OPTIC_GLASS
        // Step 2: Craft NTW_OPTIC_CABLE (uses NTW_OPTIC_GLASS)
        let r_glass = recipes
            .get_recipe("ne:ntw_optic_glass")
            .expect("NTW_OPTIC_GLASS recipe");
        let r_cable = recipes
            .get_recipe("ne:ntw_optic_cable")
            .expect("NTW_OPTIC_CABLE recipe");

        let cable_reqs = required_ingredients_for_recipe(r_cable);
        let glass_key = key_for("NTW_OPTIC_GLASS", true);
        let glass_needed = cable_reqs
            .iter()
            .find(|(k, _)| k.matches(&glass_key, MatchOption::CustomIdOrMaterial))
            .map(|(_, amt)| *amt)
            .unwrap_or(1);

        let crafts_needed_for_glass =
            (glass_needed + r_glass.output.amount - 1) / r_glass.output.amount;

        // Seed player inventory with raw ingredients for Step 1 + non-glass ingredients for Step 2
        let mut inv = MockPlayerInventory::new();
        for (k, amt) in required_ingredients_for_recipe(r_glass) {
            inv.give_item(&k, amt * crafts_needed_for_glass);
        }
        for (k, amt) in &cable_reqs {
            if !k.matches(&glass_key, MatchOption::CustomIdOrMaterial) {
                inv.give_item(k, *amt);
            }
        }

        // Step 1: Open workbench for NTW_OPTIC_GLASS and craft enough via CRAFT_X64_SLOT
        let mut session1 = WorkbenchSession::new(None, r_glass.craft_type, true);
        session1.load_recipe(r_glass);
        let step1 = handle_workbench_click(
            &mut session1,
            CRAFT_X64_SLOT,
            ClickType::Left,
            &recipes,
            &mut inv,
        );
        assert!(matches!(step1, WorkbenchClickOutcome::Crafted { .. }));
        assert!(inv.count_item(&glass_key) >= glass_needed);

        // Step 2: Open workbench for NTW_OPTIC_CABLE and craft 1x
        let mut session2 = WorkbenchSession::new(None, r_cable.craft_type, true);
        session2.load_recipe(r_cable);
        let step2 = handle_workbench_click(
            &mut session2,
            CRAFT_X1_SLOT,
            ClickType::Left,
            &recipes,
            &mut inv,
        );
        assert_eq!(
            step2,
            WorkbenchClickOutcome::Crafted {
                output: r_cable.output.clone(),
                times: 1,
            }
        );
        assert_eq!(
            inv.count_item(&key_for("NTW_OPTIC_CABLE", true)),
            r_cable.output.amount
        );
    }

    #[test]
    fn no_matching_recipe_on_empty_matrix() {
        let recipes = build_full_recipe_registry(false);
        let mut inv = MockPlayerInventory::new();
        let mut session = WorkbenchSession::new(None, CraftType::QuantumWorkbench, false);

        assert_eq!(
            handle_workbench_click(
                &mut session,
                CRAFT_X1_SLOT,
                ClickType::Left,
                &recipes,
                &mut inv
            ),
            WorkbenchClickOutcome::NoMatchingRecipe
        );
        assert_eq!(
            handle_workbench_click(
                &mut session,
                OUTPUT_SLOT,
                ClickType::Left,
                &recipes,
                &mut inv
            ),
            WorkbenchClickOutcome::NoMatchingRecipe
        );
    }
}
