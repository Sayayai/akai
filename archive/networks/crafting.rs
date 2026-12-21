
use std::collections::{HashMap, HashSet};
use super::types::BlockCoord;
use std::fmt;

use serde::{Deserialize, Serialize};

use super::types::{CraftType, Facing, ItemKey, MatchOption, StoredItemStack};

pub const BLUEPRINT_ENCODE_POWER_COST: i64 = 2_000;

pub const STORAGE_CARD_MIN_ITEMS: i64 = 4_096;

pub const MAX_BLUEPRINTS_PER_CARD: usize = 18;

pub const MAX_OVERCLOCK_CORES: u8 = 4;

pub const MAX_ASSEMBLY_SPEED_MULTIPLIER: i64 = 16;

const FACING_PRESET_LORE_PREFIX: &str = "Facing Preset: ";

const FACING_PRESET_NBT_PREFIX: &[u8] = b"ntw_facing_preset=";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CraftingRecipe {
    pub id: String,
    pub craft_type: CraftType,
    pub inputs: [Option<ItemKey>; 9],
    pub output: StoredItemStack,
    pub shapeless: bool,
}

impl CraftingRecipe {
    pub fn new(
        id: impl Into<String>,
        craft_type: CraftType,
        inputs: [Option<ItemKey>; 9],
        output: StoredItemStack,
        shapeless: bool,
    ) -> Self {
        Self {
            id: id.into(),
            craft_type,
            inputs,
            output,
            shapeless,
        }
    }

    pub fn shaped(
        id: impl Into<String>,
        craft_type: CraftType,
        inputs: [Option<ItemKey>; 9],
        output: StoredItemStack,
    ) -> Self {
        Self::new(id, craft_type, inputs, output, false)
    }

    pub fn shapeless(
        id: impl Into<String>,
        craft_type: CraftType,
        ingredients: &[ItemKey],
        output: StoredItemStack,
    ) -> Self {
        let mut inputs: [Option<ItemKey>; 9] = std::array::from_fn(|_| None);
        for (idx, item) in ingredients.iter().take(9).enumerate() {
            inputs[idx] = Some(item.clone());
        }
        Self::new(id, craft_type, inputs, output, true)
    }

    pub fn aggregated_inputs(&self) -> Vec<(ItemKey, i64)> {
        aggregate_grid_inputs(&self.inputs)
    }

    pub fn matches_grid(&self, grid: &[Option<ItemKey>; 9]) -> bool {
        if self.shapeless {
            grids_match_shapeless(&self.inputs, grid)
        } else if self.craft_type == CraftType::CraftingTable {
            grids_match_shaped_normalized(&self.inputs, grid)
        } else {
            grids_match_exact(&self.inputs, grid)
        }
    }
}

pub fn aggregate_grid_inputs(grid: &[Option<ItemKey>; 9]) -> Vec<(ItemKey, i64)> {
    let mut order: Vec<ItemKey> = Vec::new();
    let mut counts: HashMap<ItemKey, i64> = HashMap::new();
    for slot in grid.iter().flatten() {
        let entry = counts.entry(slot.clone()).or_insert_with(|| {
            order.push(slot.clone());
            0
        });
        *entry += 1;
    }
    order
        .into_iter()
        .map(|k| {
            let amt = counts[&k];
            (k, amt)
        })
        .collect()
}

#[inline]
fn crafting_slot_matches(a: &ItemKey, b: &ItemKey) -> bool {
    a.matches(b, MatchOption::CustomIdOrMaterial)
}

fn grids_match_exact(recipe: &[Option<ItemKey>; 9], grid: &[Option<ItemKey>; 9]) -> bool {
    recipe
        .iter()
        .zip(grid.iter())
        .all(|(r, g)| match (r, g) {
            (None, None) => true,
            (Some(a), Some(b)) => crafting_slot_matches(a, b),
            _ => false,
        })
}

fn normalize_grid_top_left(grid: &[Option<ItemKey>; 9]) -> [Option<&ItemKey>; 9] {
    let mut min_row = 3usize;
    let mut min_col = 3usize;
    let mut any = false;

    for (idx, slot) in grid.iter().enumerate() {
        if slot.is_some() {
            let r = idx / 3;
            let c = idx % 3;
            min_row = min_row.min(r);
            min_col = min_col.min(c);
            any = true;
        }
    }

    let mut out: [Option<&ItemKey>; 9] = [None; 9];
    if !any {
        return out;
    }

    for (idx, slot) in grid.iter().enumerate() {
        if let Some(item) = slot {
            let r = (idx / 3) - min_row;
            let c = (idx % 3) - min_col;
            out[r * 3 + c] = Some(item);
        }
    }
    out
}

fn grids_match_shaped_normalized(recipe: &[Option<ItemKey>; 9], grid: &[Option<ItemKey>; 9]) -> bool {
    let norm_r = normalize_grid_top_left(recipe);
    let norm_g = normalize_grid_top_left(grid);
    norm_r
        .iter()
        .zip(norm_g.iter())
        .all(|(r, g)| match (r, g) {
            (None, None) => true,
            (Some(a), Some(b)) => crafting_slot_matches(a, b),
            _ => false,
        })
}

fn grids_match_shapeless(recipe: &[Option<ItemKey>; 9], grid: &[Option<ItemKey>; 9]) -> bool {
    let recipe_items: Vec<&ItemKey> = recipe.iter().flatten().collect();
    let grid_items: Vec<&ItemKey> = grid.iter().flatten().collect();
    if recipe_items.is_empty() || recipe_items.len() != grid_items.len() {
        return false;
    }

    let mut used = [false; 9];
    for g in &grid_items {
        let mut found = false;
        for (idx, r) in recipe_items.iter().enumerate() {
            if !used[idx] && crafting_slot_matches(r, g) {
                used[idx] = true;
                found = true;
                break;
            }
        }
        if !found {
            return false;
        }
    }
    true
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RecipeRegistry {
    recipes: Vec<CraftingRecipe>,
    id_index: HashMap<String, usize>,
}

impl Default for RecipeRegistry {
    fn default() -> Self {
        Self::with_vanilla_defaults()
    }
}

impl RecipeRegistry {
    pub fn new() -> Self {
        Self {
            recipes: Vec::new(),
            id_index: HashMap::new(),
        }
    }

    pub fn with_vanilla_defaults() -> Self {
        let mut reg = Self::new();
        reg.register_vanilla_core_recipes();
        reg
    }

    pub fn register_recipe(&mut self, recipe: CraftingRecipe) {
        if let Some(&idx) = self.id_index.get(&recipe.id) {
            self.recipes[idx] = recipe;
        } else {
            let idx = self.recipes.len();
            self.id_index.insert(recipe.id.clone(), idx);
            self.recipes.push(recipe);
        }
    }

    pub fn unregister_recipe(&mut self, id: &str) -> bool {
        if let Some(idx) = self.id_index.remove(id) {
            self.recipes.swap_remove(idx);
            if idx < self.recipes.len() {
                let moved_id = self.recipes[idx].id.clone();
                self.id_index.insert(moved_id, idx);
            }
            true
        } else {
            false
        }
    }

    pub fn get_recipe(&self, id: &str) -> Option<&CraftingRecipe> {
        self.id_index.get(id).map(|&idx| &self.recipes[idx])
    }

    pub fn len(&self) -> usize {
        self.recipes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.recipes.is_empty()
    }

    pub fn all_recipes(&self) -> &[CraftingRecipe] {
        &self.recipes
    }

    pub fn recipes_for_type(&self, craft_type: CraftType) -> Vec<&CraftingRecipe> {
        self.recipes
            .iter()
            .filter(|r| r.craft_type == craft_type)
            .collect()
    }

    pub fn find_match(
        &self,
        craft_type: CraftType,
        grid: &[Option<ItemKey>; 9],
    ) -> Option<&CraftingRecipe> {
        self.find_match_with_target(craft_type, grid, None)
    }

    pub fn find_match_with_target(
        &self,
        craft_type: CraftType,
        grid: &[Option<ItemKey>; 9],
        target_output: Option<&ItemKey>,
    ) -> Option<&CraftingRecipe> {
        self.recipes.iter().find(|r| {
            if r.craft_type != craft_type {
                return false;
            }
            if !r.matches_grid(grid) {
                return false;
            }
            match target_output {
                Some(target) => crafting_slot_matches(&r.output.key, target),
                None => true,
            }
        })
    }

    pub fn find_by_output(&self, output: &ItemKey) -> Vec<&CraftingRecipe> {
        self.recipes
            .iter()
            .filter(|r| crafting_slot_matches(&r.output.key, output))
            .collect()
    }

    fn register_vanilla_core_recipes(&mut self) {
        let v = |id: &str| ItemKey::vanilla(id);
        let grid_from = |pattern: [&str; 9]| -> [Option<ItemKey>; 9] {
            std::array::from_fn(|i| {
                if pattern[i].is_empty() {
                    None
                } else {
                    Some(v(pattern[i]))
                }
            })
        };

        for wood in [
            "oak", "spruce", "birch", "jungle", "acacia", "dark_oak", "mangrove", "cherry",
        ] {
            self.register_recipe(CraftingRecipe::shapeless(
                format!("vanilla:{wood}_planks"),
                CraftType::CraftingTable,
                &[v(&format!("{wood}_log"))],
                StoredItemStack::new(v(&format!("{wood}_planks")), 4),
            ));
        }

        for wood in [
            "oak", "spruce", "birch", "jungle", "acacia", "dark_oak", "mangrove", "cherry",
        ] {
            let p = format!("{wood}_planks");
            self.register_recipe(CraftingRecipe::shaped(
                format!("vanilla:stick_from_{wood}"),
                CraftType::CraftingTable,
                grid_from([&p, "", "", &p, "", "", "", "", ""]),
                StoredItemStack::new(v("stick"), 4),
            ));
        }

        for wood in ["oak", "spruce", "birch", "jungle", "acacia", "dark_oak"] {
            let p = format!("{wood}_planks");
            self.register_recipe(CraftingRecipe::shaped(
                format!("vanilla:crafting_table_{wood}"),
                CraftType::CraftingTable,
                grid_from([&p, &p, "", &p, &p, "", "", "", ""]),
                StoredItemStack::new(v("crafting_table"), 1),
            ));
        }

        for wood in ["oak", "spruce", "birch", "jungle", "acacia", "dark_oak"] {
            let p = format!("{wood}_planks");
            self.register_recipe(CraftingRecipe::shaped(
                format!("vanilla:chest_{wood}"),
                CraftType::CraftingTable,
                grid_from([&p, &p, &p, &p, "", &p, &p, &p, &p]),
                StoredItemStack::new(v("chest"), 1),
            ));
        }

        self.register_recipe(CraftingRecipe::shaped(
            "vanilla:furnace",
            CraftType::CraftingTable,
            grid_from([
                "cobblestone",
                "cobblestone",
                "cobblestone",
                "cobblestone",
                "",
                "cobblestone",
                "cobblestone",
                "cobblestone",
                "cobblestone",
            ]),
            StoredItemStack::new(v("furnace"), 1),
        ));

        self.register_recipe(CraftingRecipe::shaped(
            "vanilla:hopper",
            CraftType::CraftingTable,
            grid_from([
                "iron_ingot",
                "",
                "iron_ingot",
                "iron_ingot",
                "chest",
                "iron_ingot",
                "",
                "iron_ingot",
                "",
            ]),
            StoredItemStack::new(v("hopper"), 1),
        ));

        self.register_recipe(CraftingRecipe::shaped(
            "vanilla:piston",
            CraftType::CraftingTable,
            grid_from([
                "oak_planks",
                "oak_planks",
                "oak_planks",
                "cobblestone",
                "iron_ingot",
                "cobblestone",
                "cobblestone",
                "redstone",
                "cobblestone",
            ]),
            StoredItemStack::new(v("piston"), 1),
        ));
        self.register_recipe(CraftingRecipe::shaped(
            "vanilla:sticky_piston",
            CraftType::CraftingTable,
            grid_from(["slime_ball", "", "", "piston", "", "", "", "", ""]),
            StoredItemStack::new(v("sticky_piston"), 1),
        ));

        self.register_recipe(CraftingRecipe::shaped(
            "vanilla:redstone_torch",
            CraftType::CraftingTable,
            grid_from(["redstone", "", "", "stick", "", "", "", "", ""]),
            StoredItemStack::new(v("redstone_torch"), 1),
        ));
        self.register_recipe(CraftingRecipe::shaped(
            "vanilla:torch",
            CraftType::CraftingTable,
            grid_from(["coal", "", "", "stick", "", "", "", "", ""]),
            StoredItemStack::new(v("torch"), 4),
        ));
        self.register_recipe(CraftingRecipe::shaped(
            "vanilla:lever",
            CraftType::CraftingTable,
            grid_from(["stick", "", "", "cobblestone", "", "", "", "", ""]),
            StoredItemStack::new(v("lever"), 1),
        ));
        self.register_recipe(CraftingRecipe::shaped(
            "vanilla:repeater",
            CraftType::CraftingTable,
            grid_from([
                "redstone_torch",
                "redstone",
                "redstone_torch",
                "stone",
                "stone",
                "stone",
                "",
                "",
                "",
            ]),
            StoredItemStack::new(v("repeater"), 1),
        ));
        self.register_recipe(CraftingRecipe::shaped(
            "vanilla:comparator",
            CraftType::CraftingTable,
            grid_from([
                "",
                "redstone_torch",
                "",
                "redstone_torch",
                "quartz",
                "redstone_torch",
                "stone",
                "stone",
                "stone",
            ]),
            StoredItemStack::new(v("comparator"), 1),
        ));
        self.register_recipe(CraftingRecipe::shaped(
            "vanilla:dropper",
            CraftType::CraftingTable,
            grid_from([
                "cobblestone",
                "cobblestone",
                "cobblestone",
                "cobblestone",
                "",
                "cobblestone",
                "cobblestone",
                "redstone",
                "cobblestone",
            ]),
            StoredItemStack::new(v("dropper"), 1),
        ));
        self.register_recipe(CraftingRecipe::shaped(
            "vanilla:dispenser",
            CraftType::CraftingTable,
            grid_from([
                "cobblestone",
                "cobblestone",
                "cobblestone",
                "cobblestone",
                "bow",
                "cobblestone",
                "cobblestone",
                "redstone",
                "cobblestone",
            ]),
            StoredItemStack::new(v("dispenser"), 1),
        ));
        self.register_recipe(CraftingRecipe::shaped(
            "vanilla:observer",
            CraftType::CraftingTable,
            grid_from([
                "cobblestone",
                "cobblestone",
                "cobblestone",
                "redstone",
                "redstone",
                "quartz",
                "cobblestone",
                "cobblestone",
                "cobblestone",
            ]),
            StoredItemStack::new(v("observer"), 1),
        ));

        let compress_pairs = [
            ("redstone", "redstone_block"),
            ("iron_ingot", "iron_block"),
            ("iron_nugget", "iron_ingot"),
            ("gold_ingot", "gold_block"),
            ("gold_nugget", "gold_ingot"),
            ("diamond", "diamond_block"),
            ("emerald", "emerald_block"),
            ("lapis_lazuli", "lapis_block"),
            ("coal", "coal_block"),
            ("copper_ingot", "copper_block"),
            ("netherite_ingot", "netherite_block"),
        ];
        for (unit, block) in compress_pairs {
            self.register_recipe(CraftingRecipe::shaped(
                format!("vanilla:{block}_from_{unit}"),
                CraftType::CraftingTable,
                grid_from([unit, unit, unit, unit, unit, unit, unit, unit, unit]),
                StoredItemStack::new(v(block), 1),
            ));
            self.register_recipe(CraftingRecipe::shapeless(
                format!("vanilla:{unit}_from_{block}"),
                CraftType::CraftingTable,
                &[v(block)],
                StoredItemStack::new(v(unit), 9),
            ));
        }

        self.register_recipe(CraftingRecipe::shaped(
            "vanilla:quartz_block",
            CraftType::CraftingTable,
            grid_from(["quartz", "quartz", "", "quartz", "quartz", "", "", "", ""]),
            StoredItemStack::new(v("quartz_block"), 1),
        ));
        self.register_recipe(CraftingRecipe::shaped(
            "vanilla:glowstone",
            CraftType::CraftingTable,
            grid_from([
                "glowstone_dust",
                "glowstone_dust",
                "",
                "glowstone_dust",
                "glowstone_dust",
                "",
                "",
                "",
                "",
            ]),
            StoredItemStack::new(v("glowstone"), 1),
        ));
        self.register_recipe(CraftingRecipe::shaped(
            "vanilla:stone_bricks",
            CraftType::CraftingTable,
            grid_from(["stone", "stone", "", "stone", "stone", "", "", "", ""]),
            StoredItemStack::new(v("stone_bricks"), 4),
        ));

        self.register_recipe(CraftingRecipe::shaped(
            "vanilla:glass_pane",
            CraftType::CraftingTable,
            grid_from([
                "glass", "glass", "glass", "glass", "glass", "glass", "", "", "",
            ]),
            StoredItemStack::new(v("glass_pane"), 16),
        ));
        self.register_recipe(CraftingRecipe::shaped(
            "vanilla:glass_bottle",
            CraftType::CraftingTable,
            grid_from(["glass", "", "glass", "", "glass", "", "", "", ""]),
            StoredItemStack::new(v("glass_bottle"), 3),
        ));
        self.register_recipe(CraftingRecipe::shaped(
            "vanilla:bucket",
            CraftType::CraftingTable,
            grid_from([
                "iron_ingot",
                "",
                "iron_ingot",
                "",
                "iron_ingot",
                "",
                "",
                "",
                "",
            ]),
            StoredItemStack::new(v("bucket"), 1),
        ));
        self.register_recipe(CraftingRecipe::shaped(
            "vanilla:iron_bars",
            CraftType::CraftingTable,
            grid_from([
                "iron_ingot",
                "iron_ingot",
                "iron_ingot",
                "iron_ingot",
                "iron_ingot",
                "iron_ingot",
                "",
                "",
                "",
            ]),
            StoredItemStack::new(v("iron_bars"), 16),
        ));
        self.register_recipe(CraftingRecipe::shaped(
            "vanilla:paper",
            CraftType::CraftingTable,
            grid_from(["sugar_cane", "sugar_cane", "sugar_cane", "", "", "", "", "", ""]),
            StoredItemStack::new(v("paper"), 3),
        ));
        self.register_recipe(CraftingRecipe::shapeless(
            "vanilla:book",
            CraftType::CraftingTable,
            &[v("paper"), v("paper"), v("paper"), v("leather")],
            StoredItemStack::new(v("book"), 1),
        ));

        self.register_recipe(CraftingRecipe::shapeless(
            "vanilla:smelt_glass",
            CraftType::Smeltery,
            &[v("sand")],
            StoredItemStack::new(v("glass"), 1),
        ));
        self.register_recipe(CraftingRecipe::shapeless(
            "vanilla:smelt_iron_ingot",
            CraftType::Smeltery,
            &[v("raw_iron")],
            StoredItemStack::new(v("iron_ingot"), 1),
        ));
        self.register_recipe(CraftingRecipe::shapeless(
            "vanilla:smelt_gold_ingot",
            CraftType::Smeltery,
            &[v("raw_gold")],
            StoredItemStack::new(v("gold_ingot"), 1),
        ));
        self.register_recipe(CraftingRecipe::shapeless(
            "vanilla:smelt_stone",
            CraftType::Smeltery,
            &[v("cobblestone")],
            StoredItemStack::new(v("stone"), 1),
        ));
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CraftingBlueprint {
    pub blueprint_id: String,
    pub craft_type: CraftType,
    pub inputs: [Option<ItemKey>; 9],
    pub output: StoredItemStack,
}

impl CraftingBlueprint {
    pub fn aggregated_inputs(&self) -> Vec<(ItemKey, i64)> {
        aggregate_grid_inputs(&self.inputs)
    }
}

pub fn encode_blueprint(
    craft_type: CraftType,
    grid: &[Option<ItemKey>; 9],
    registry: &RecipeRegistry,
) -> Result<CraftingBlueprint, String> {
    encode_blueprint_with_target(craft_type, grid, None, registry)
}

pub fn encode_blueprint_with_target(
    craft_type: CraftType,
    grid: &[Option<ItemKey>; 9],
    target_output: Option<&ItemKey>,
    registry: &RecipeRegistry,
) -> Result<CraftingBlueprint, String> {
    if grid.iter().all(|slot| slot.is_none()) {
        return Err("Cannot encode empty crafting grid".to_string());
    }

    let recipe = registry
        .find_match_with_target(craft_type, grid, target_output)
        .ok_or_else(|| format!("No matching recipe found for {craft_type:?}"))?;

    Ok(CraftingBlueprint {
        blueprint_id: format!("bp:{}", recipe.id),
        craft_type,
        inputs: grid.clone(),
        output: recipe.output.clone(),
    })
}

pub fn encode_blueprint_with_network(
    craft_type: CraftType,
    grid: &[Option<ItemKey>; 9],
    registry: &RecipeRegistry,
    network: &mut impl CraftingNetworkAccess,
) -> Result<CraftingBlueprint, String> {
    let bp = encode_blueprint(craft_type, grid, registry)?;
    if !network.consume_power(BLUEPRINT_ENCODE_POWER_COST) {
        return Err(format!(
            "Insufficient network power: required {BLUEPRINT_ENCODE_POWER_COST}"
        ));
    }
    Ok(bp)
}

pub fn decode_blueprint(bp: &CraftingBlueprint) -> ([Option<ItemKey>; 9], StoredItemStack) {
    (bp.inputs.clone(), bp.output.clone())
}

pub trait CraftingNetworkAccess {
    fn count_item(&self, key: &ItemKey) -> i64;

    fn withdraw_item(&mut self, key: &ItemKey, amount: i64) -> i64;

    fn deposit_item(&mut self, stack: StoredItemStack) -> i64;

    fn consume_power(&mut self, amount: i64) -> bool;

    fn available_capacity(&self, _key: &ItemKey) -> i64 {
        i64::MAX
    }
}

fn atomic_withdraw_all(
    network: &mut impl CraftingNetworkAccess,
    requirements: &[(ItemKey, i64)],
) -> Result<(), Vec<(ItemKey, i64)>> {
    let mut shortages = Vec::new();
    for (key, needed) in requirements {
        if *needed <= 0 {
            continue;
        }
        let have = network.count_item(key);
        if have < *needed {
            shortages.push((key.clone(), *needed - have.max(0)));
        }
    }
    if !shortages.is_empty() {
        return Err(shortages);
    }

    let mut taken: Vec<StoredItemStack> = Vec::with_capacity(requirements.len());
    for (key, needed) in requirements {
        if *needed <= 0 {
            continue;
        }
        let got = network.withdraw_item(key, *needed);
        if got > 0 {
            taken.push(StoredItemStack::new(key.clone(), got));
        }
        if got < *needed {
            for refund in taken {
                network.deposit_item(refund);
            }
            return Err(vec![(key.clone(), *needed - got.max(0))]);
        }
    }

    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutoCrafterState {
    pub advanced: bool,
    pub blueprint: Option<CraftingBlueprint>,
    pub blueprint_stack_count: i64,
    pub craft_limit: i64,
    pub withhold_mode: bool,
    pub charge_per_craft: i64,
    pub internal_output: Option<StoredItemStack>,
    pub total_crafted: i64,
}

impl AutoCrafterState {
    pub fn basic(charge_per_craft: i64, withhold_mode: bool) -> Self {
        Self {
            advanced: false,
            blueprint: None,
            blueprint_stack_count: 1,
            craft_limit: 1,
            withhold_mode,
            charge_per_craft: charge_per_craft.max(0),
            internal_output: None,
            total_crafted: 0,
        }
    }

    pub fn advanced(
        charge_per_craft: i64,
        withhold_mode: bool,
        blueprint_stack_count: i64,
        craft_limit: i64,
    ) -> Self {
        Self {
            advanced: true,
            blueprint: None,
            blueprint_stack_count: blueprint_stack_count.max(1),
            craft_limit: craft_limit.max(1),
            withhold_mode,
            charge_per_craft: charge_per_craft.max(0),
            internal_output: None,
            total_crafted: 0,
        }
    }

    pub fn with_blueprint(mut self, bp: CraftingBlueprint) -> Self {
        self.blueprint = Some(bp);
        self
    }

    pub fn take_internal_output(&mut self) -> Option<StoredItemStack> {
        self.internal_output.take()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AutoCraftOutcome {
    Crafted {
        batches: i64,
        output_amount: i64,
        power_used: i64,
    },
    NoBlueprint,
    InvalidBlueprint,
    OutputFull,
    NotEnoughPower,
    MissingIngredients(Vec<(ItemKey, i64)>),
}

pub fn tick_auto_crafter(
    state: &mut AutoCrafterState,
    network: &mut impl CraftingNetworkAccess,
) -> AutoCraftOutcome {
    if !state.withhold_mode {
        if let Some(existing) = state.internal_output.take() {
            if !existing.is_empty() {
                let deposited = network.deposit_item(existing.clone());
                let leftover = existing.amount.saturating_sub(deposited);
                if leftover > 0 {
                    state.internal_output = Some(StoredItemStack::new(existing.key, leftover));
                    return AutoCraftOutcome::OutputFull;
                }
            }
        }
    }

    let bp = match &state.blueprint {
        Some(bp) => bp.clone(),
        None => return AutoCraftOutcome::NoBlueprint,
    };
    let aggregated = bp.aggregated_inputs();
    if aggregated.is_empty() || bp.output.amount <= 0 {
        return AutoCraftOutcome::InvalidBlueprint;
    }

    let max_batches = if state.advanced {
        state
            .blueprint_stack_count
            .max(1)
            .min(state.craft_limit.max(1))
    } else {
        1
    };

    let output_max_stack = i64::from(bp.output.key.max_stack_size()).max(1);
    let mut capacity_batches = max_batches;

    if let Some(existing) = &state.internal_output {
        if !existing.is_empty() {
            if !existing.key.matches(&bp.output.key, MatchOption::Exact) {
                return AutoCraftOutcome::OutputFull;
            }
            if state.withhold_mode {
                let free = output_max_stack.saturating_sub(existing.amount);
                let fits = free / bp.output.amount;
                if fits <= 0 {
                    return AutoCraftOutcome::OutputFull;
                }
                capacity_batches = capacity_batches.min(fits);
            }
        }
    } else if state.withhold_mode {
        let fits = output_max_stack / bp.output.amount;
        if fits <= 0 {
            return AutoCraftOutcome::OutputFull;
        }
        capacity_batches = capacity_batches.min(fits);
    }

    if !state.withhold_mode {
        let net_cap = network.available_capacity(&bp.output.key);
        let fits = net_cap / bp.output.amount;
        if fits <= 0 {
            return AutoCraftOutcome::OutputFull;
        }
        capacity_batches = capacity_batches.min(fits);
    }

    let mut feasible_batches = capacity_batches;
    let mut missing_for_one: Vec<(ItemKey, i64)> = Vec::new();
    for (key, per_craft) in &aggregated {
        let have = network.count_item(key).max(0);
        if have < *per_craft {
            missing_for_one.push((key.clone(), *per_craft - have));
            feasible_batches = 0;
        } else if feasible_batches > 0 {
            feasible_batches = feasible_batches.min(have / *per_craft);
        }
    }

    if feasible_batches <= 0 {
        return AutoCraftOutcome::MissingIngredients(missing_for_one);
    }

    let power_needed = state.charge_per_craft.saturating_mul(feasible_batches);
    if power_needed > 0 && !network.consume_power(power_needed) {
        if state.advanced && state.charge_per_craft > 0 && feasible_batches > 1 {
            if !network.consume_power(state.charge_per_craft) {
                return AutoCraftOutcome::NotEnoughPower;
            }
            let mut paid_batches: i64 = 1;
            let diff = (feasible_batches - 1) as u64;
            let mut step: i64 = if diff == 0 { 0 } else { 1i64 << (63 - diff.leading_zeros()).min(62) };
            while step >= 1 {
                let try_extra = step.min(feasible_batches - paid_batches);
                if try_extra > 0 {
                    let extra_cost = state.charge_per_craft.saturating_mul(try_extra);
                    if network.consume_power(extra_cost) {
                        paid_batches += try_extra;
                    }
                }
                step >>= 1;
            }
            feasible_batches = paid_batches;
        } else {
            return AutoCraftOutcome::NotEnoughPower;
        }
    }
    let power_used = state.charge_per_craft.saturating_mul(feasible_batches);

    let requirements: Vec<(ItemKey, i64)> = aggregated
        .iter()
        .map(|(k, per)| (k.clone(), per.saturating_mul(feasible_batches)))
        .collect();

    if let Err(shortages) = atomic_withdraw_all(network, &requirements) {
        return AutoCraftOutcome::MissingIngredients(shortages);
    }

    let output_amount = bp.output.amount.saturating_mul(feasible_batches);
    let produced = StoredItemStack::new(bp.output.key.clone(), output_amount);

    if state.withhold_mode {
        match &mut state.internal_output {
            Some(existing) if existing.key.matches(&produced.key, MatchOption::Exact) => {
                existing.amount = existing.amount.saturating_add(produced.amount);
            }
            _ => {
                state.internal_output = Some(produced);
            }
        }
    } else {
        let deposited = network.deposit_item(produced.clone());
        let leftover = produced.amount.saturating_sub(deposited);
        if leftover > 0 {
            match &mut state.internal_output {
                Some(existing) if existing.key.matches(&produced.key, MatchOption::Exact) => {
                    existing.amount = existing.amount.saturating_add(leftover);
                }
                _ => {
                    state.internal_output = Some(StoredItemStack::new(produced.key, leftover));
                }
            }
        }
    }

    state.total_crafted = state.total_crafted.saturating_add(output_amount);

    AutoCraftOutcome::Crafted {
        batches: feasible_batches,
        output_amount,
        power_used,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CraftLimit {
    #[default]
    Unlimited,
    StockTarget(i64),
    ExactBatch(i64),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssemblyCardData {
    pub card_id: String,
    pub blueprints: Vec<CraftingBlueprint>,
    pub craft_limit: CraftLimit,
    pub enabled: bool,
    pub crafted_count: i64,
}

impl AssemblyCardData {
    pub fn new(card_id: impl Into<String>, craft_limit: CraftLimit) -> Self {
        Self {
            card_id: card_id.into(),
            blueprints: Vec::new(),
            craft_limit,
            enabled: true,
            crafted_count: 0,
        }
    }

    pub fn with_blueprint(mut self, bp: CraftingBlueprint) -> Result<Self, String> {
        self.add_blueprint(bp)?;
        Ok(self)
    }

    pub fn add_blueprint(&mut self, bp: CraftingBlueprint) -> Result<(), String> {
        if self.blueprints.len() >= MAX_BLUEPRINTS_PER_CARD {
            return Err(format!(
                "AssemblyCard '{}' already holds the maximum of {MAX_BLUEPRINTS_PER_CARD} blueprints",
                self.card_id
            ));
        }
        self.blueprints.push(bp);
        Ok(())
    }

    pub fn clear(&mut self) {
        self.blueprints.clear();
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssemblyShortage {
    pub card_id: String,
    pub blueprint_id: String,
    pub missing_item: ItemKey,
    pub required: i64,
    pub available: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssemblyDriveState {
    pub drive_id: String,
    pub name: Option<String>,
    pub enabled: bool,
    pub cards: Vec<AssemblyCardData>,
    pub overclock_cores: u8,
    pub smart_core: bool,
    pub batch_fetch: bool,
    pub power_per_craft: i64,
    pub pending_outputs: Vec<StoredItemStack>,
    pub total_crafted: i64,
    pub last_shortages: Vec<AssemblyShortage>,
    pub rounds_executed: u64,
}

impl AssemblyDriveState {
    pub fn new(drive_id: impl Into<String>) -> Self {
        Self {
            drive_id: drive_id.into(),
            name: None,
            enabled: true,
            cards: Vec::new(),
            overclock_cores: 0,
            smart_core: false,
            batch_fetch: true,
            power_per_craft: 0,
            pending_outputs: Vec::new(),
            total_crafted: 0,
            last_shortages: Vec::new(),
            rounds_executed: 0,
        }
    }

    pub fn speed_multiplier(&self) -> i64 {
        let shift = u32::from(self.overclock_cores.min(MAX_OVERCLOCK_CORES));
        (1i64 << shift).min(MAX_ASSEMBLY_SPEED_MULTIPLIER)
    }

    pub fn install_card(&mut self, card: AssemblyCardData) {
        self.cards.push(card);
    }

    pub fn flush_pending_outputs(&mut self, network: &mut impl CraftingNetworkAccess) -> bool {
        if self.pending_outputs.is_empty() {
            return true;
        }
        let mut remaining = Vec::new();
        for stack in self.pending_outputs.drain(..) {
            if stack.is_empty() {
                continue;
            }
            let deposited = network.deposit_item(stack.clone());
            let leftover = stack.amount.saturating_sub(deposited);
            if leftover > 0 {
                remaining.push(StoredItemStack::new(stack.key, leftover));
            }
        }
        self.pending_outputs = remaining;
        self.pending_outputs.is_empty()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssemblyRoundReport {
    pub active: bool,
    pub total_batches_crafted: i64,
    pub total_items_produced: i64,
    pub crafted_by_blueprint: Vec<(String, i64)>,
    pub shortages: Vec<AssemblyShortage>,
    pub skipped_blueprints: Vec<String>,
}

struct PlannedLine {
    card_idx: usize,
    bp_idx: usize,
    card_id: String,
    blueprint: CraftingBlueprint,
    aggregated: Vec<(ItemKey, i64)>,
    desired_batches: i64,
}

fn build_execution_order(drive: &AssemblyDriveState) -> Vec<(usize, usize)> {
    let mut entries: Vec<(usize, usize)> = Vec::new();
    for (ci, card) in drive.cards.iter().enumerate() {
        if !card.enabled {
            continue;
        }
        for (bi, _) in card.blueprints.iter().enumerate() {
            entries.push((ci, bi));
        }
    }

    if !drive.smart_core || entries.len() <= 1 {
        return entries;
    }

    let mut producers: HashMap<ItemKey, Vec<usize>> = HashMap::new();
    for (idx, &(ci, bi)) in entries.iter().enumerate() {
        let out_key = drive.cards[ci].blueprints[bi].output.key.clone();
        producers.entry(out_key).or_default().push(idx);
    }

    let n = entries.len();
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut in_degree: Vec<usize> = vec![0; n];
    let mut edges_seen: HashSet<(usize, usize)> = HashSet::new();

    for (consumer, &(ci, bi)) in entries.iter().enumerate() {
        let bp = &drive.cards[ci].blueprints[bi];
        for (req_key, _) in bp.aggregated_inputs() {
            if let Some(prod_list) = producers.get(&req_key) {
                for &producer in prod_list {
                    if producer != consumer && edges_seen.insert((producer, consumer)) {
                        adj[producer].push(consumer);
                        in_degree[consumer] += 1;
                    }
                }
            }
        }
    }

    let mut ready: Vec<usize> = (0..n).filter(|&i| in_degree[i] == 0).collect();
    let mut ordered: Vec<(usize, usize)> = Vec::with_capacity(n);
    let mut visited = vec![false; n];

    while !ready.is_empty() {
        let pos = ready
            .iter()
            .enumerate()
            .min_by_key(|&(_, &v)| v)
            .map(|(p, _)| p)
            .unwrap();
        let u = ready.swap_remove(pos);
        visited[u] = true;
        ordered.push(entries[u]);
        for &v in &adj[u] {
            in_degree[v] -= 1;
            if in_degree[v] == 0 {
                ready.push(v);
            }
        }
    }

    for (i, entry) in entries.into_iter().enumerate() {
        if !visited[i] {
            ordered.push(entry);
        }
    }

    ordered
}

fn desired_batches_for_limit(
    limit: CraftLimit,
    output_per_craft: i64,
    speed_multiplier: i64,
    current_stock: i64,
    available_capacity: i64,
) -> i64 {
    let units = output_per_craft.max(1);
    let cap_batches = available_capacity.max(0) / units;
    if cap_batches <= 0 {
        return 0;
    }

    let limit_batches = match limit {
        CraftLimit::Unlimited => speed_multiplier,
        CraftLimit::StockTarget(target) => {
            if target <= current_stock {
                0
            } else {
                let deficit = target - current_stock;
                let needed = (deficit + units - 1) / units;
                needed.min(speed_multiplier)
            }
        }
        CraftLimit::ExactBatch(remaining) => {
            if remaining <= 0 {
                0
            } else {
                let needed = (remaining + units - 1) / units;
                needed.min(speed_multiplier)
            }
        }
    };

    limit_batches.min(cap_batches)
}

pub fn tick_assembly_drive(
    drive: &mut AssemblyDriveState,
    network: &mut impl CraftingNetworkAccess,
) -> AssemblyRoundReport {
    let mut report = AssemblyRoundReport::default();

    if !drive.enabled {
        return report;
    }

    if !drive.flush_pending_outputs(network) {
        return report;
    }

    drive.rounds_executed = drive.rounds_executed.saturating_add(1);
    let speed = drive.speed_multiplier();
    let order = build_execution_order(drive);

    let has_subrecipe_chain = if drive.smart_core && order.len() > 1 {
        let outputs: HashSet<ItemKey> = order
            .iter()
            .map(|&(ci, bi)| drive.cards[ci].blueprints[bi].output.key.clone())
            .collect();
        order.iter().any(|&(ci, bi)| {
            drive.cards[ci].blueprints[bi]
                .aggregated_inputs()
                .iter()
                .any(|(k, _)| outputs.contains(k))
        })
    } else {
        false
    };

    let use_batch_fetch = (drive.batch_fetch || drive.smart_core) && !has_subrecipe_chain;

    if use_batch_fetch {
        execute_assembly_round_batched(drive, network, &order, speed, &mut report);
    } else {
        execute_assembly_round_sequential(drive, network, &order, speed, &mut report);
    }

    drive.last_shortages = report.shortages.clone();
    report
}

fn execute_assembly_round_batched(
    drive: &mut AssemblyDriveState,
    network: &mut impl CraftingNetworkAccess,
    order: &[(usize, usize)],
    speed: i64,
    report: &mut AssemblyRoundReport,
) {
    let mut virtual_stock: HashMap<ItemKey, i64> = HashMap::new();
    let mut virtual_output_stock: HashMap<ItemKey, i64> = HashMap::new();
    let mut planned: Vec<(PlannedLine, i64)> = Vec::new();
    let mut batch_totals: HashMap<ItemKey, i64> = HashMap::new();
    let mut batch_key_order: Vec<ItemKey> = Vec::new();

    for &(ci, bi) in order {
        let card = &drive.cards[ci];
        let bp = &card.blueprints[bi];
        let aggregated = bp.aggregated_inputs();
        if aggregated.is_empty() || bp.output.amount <= 0 {
            continue;
        }

        let current_out_stock = *virtual_output_stock
            .entry(bp.output.key.clone())
            .or_insert_with(|| network.count_item(&bp.output.key).max(0));
        let avail_cap = network.available_capacity(&bp.output.key);
        let desired = desired_batches_for_limit(
            card.craft_limit,
            bp.output.amount,
            speed,
            current_out_stock,
            avail_cap,
        );
        if desired <= 0 {
            continue;
        }

        let mut feasible = desired;
        let mut line_shortages = Vec::new();
        for (req_key, per_craft) in &aggregated {
            let avail = *virtual_stock
                .entry(req_key.clone())
                .or_insert_with(|| network.count_item(req_key).max(0));
            if avail < *per_craft {
                line_shortages.push(AssemblyShortage {
                    card_id: card.card_id.clone(),
                    blueprint_id: bp.blueprint_id.clone(),
                    missing_item: req_key.clone(),
                    required: *per_craft,
                    available: avail,
                });
                feasible = 0;
            } else if feasible > 0 {
                feasible = feasible.min(avail / *per_craft);
            }
        }

        if feasible <= 0 {
            report.shortages.extend(line_shortages);
            if drive.smart_core {
                report.skipped_blueprints.push(bp.blueprint_id.clone());
                continue;
            } else {
                continue;
            }
        }

        for (req_key, per_craft) in &aggregated {
            let need = per_craft.saturating_mul(feasible);
            if let Some(avail) = virtual_stock.get_mut(req_key) {
                *avail = avail.saturating_sub(need);
            }
            let entry = batch_totals.entry(req_key.clone()).or_insert_with(|| {
                batch_key_order.push(req_key.clone());
                0
            });
            *entry = entry.saturating_add(need);
        }

        if let Some(out_stock) = virtual_output_stock.get_mut(&bp.output.key) {
            *out_stock = out_stock.saturating_add(bp.output.amount.saturating_mul(feasible));
        }

        planned.push((
            PlannedLine {
                card_idx: ci,
                bp_idx: bi,
                card_id: card.card_id.clone(),
                blueprint: bp.clone(),
                aggregated,
                desired_batches: desired,
            },
            feasible,
        ));
    }

    if planned.is_empty() {
        return;
    }

    let total_batches: i64 = planned.iter().map(|(_, f)| *f).sum();
    let total_power = drive.power_per_craft.saturating_mul(total_batches);
    if total_power > 0 && !network.consume_power(total_power) {
        return;
    }

    let requirements: Vec<(ItemKey, i64)> = batch_key_order
        .into_iter()
        .map(|k| {
            let amt = batch_totals[&k];
            (k, amt)
        })
        .collect();

    if atomic_withdraw_all(network, &requirements).is_err() {
        return;
    }

    for (line, feasible) in planned {
        let _ = (line.bp_idx, &line.card_id, &line.aggregated, line.desired_batches);
        let produced_amt = line.blueprint.output.amount.saturating_mul(feasible);
        let stack = StoredItemStack::new(line.blueprint.output.key.clone(), produced_amt);
        let deposited = network.deposit_item(stack.clone());
        let leftover = produced_amt.saturating_sub(deposited);
        if leftover > 0 {
            drive
                .pending_outputs
                .push(StoredItemStack::new(stack.key, leftover));
        }

        let card = &mut drive.cards[line.card_idx];
        card.crafted_count = card.crafted_count.saturating_add(produced_amt);
        if let CraftLimit::ExactBatch(rem) = &mut card.craft_limit {
            *rem = rem.saturating_sub(produced_amt).max(0);
        }

        drive.total_crafted = drive.total_crafted.saturating_add(produced_amt);
        report.active = true;
        report.total_batches_crafted = report.total_batches_crafted.saturating_add(feasible);
        report.total_items_produced = report.total_items_produced.saturating_add(produced_amt);
        report
            .crafted_by_blueprint
            .push((line.blueprint.blueprint_id, produced_amt));
    }
}

fn execute_assembly_round_sequential(
    drive: &mut AssemblyDriveState,
    network: &mut impl CraftingNetworkAccess,
    order: &[(usize, usize)],
    speed: i64,
    report: &mut AssemblyRoundReport,
) {
    for &(ci, bi) in order {
        let (card_id, craft_limit, bp) = {
            let card = &drive.cards[ci];
            (
                card.card_id.clone(),
                card.craft_limit,
                card.blueprints[bi].clone(),
            )
        };
        let aggregated = bp.aggregated_inputs();
        if aggregated.is_empty() || bp.output.amount <= 0 {
            continue;
        }

        let current_out_stock = network.count_item(&bp.output.key).max(0);
        let avail_cap = network.available_capacity(&bp.output.key);
        let desired = desired_batches_for_limit(
            craft_limit,
            bp.output.amount,
            speed,
            current_out_stock,
            avail_cap,
        );
        if desired <= 0 {
            continue;
        }

        let mut feasible = desired;
        let mut line_shortages = Vec::new();
        for (req_key, per_craft) in &aggregated {
            let avail = network.count_item(req_key).max(0);
            if avail < *per_craft {
                line_shortages.push(AssemblyShortage {
                    card_id: card_id.clone(),
                    blueprint_id: bp.blueprint_id.clone(),
                    missing_item: req_key.clone(),
                    required: *per_craft,
                    available: avail,
                });
                feasible = 0;
            } else if feasible > 0 {
                feasible = feasible.min(avail / *per_craft);
            }
        }

        if feasible <= 0 {
            report.shortages.extend(line_shortages);
            if drive.smart_core {
                report.skipped_blueprints.push(bp.blueprint_id.clone());
            }
            continue;
        }

        let power_needed = drive.power_per_craft.saturating_mul(feasible);
        if power_needed > 0 && !network.consume_power(power_needed) {
            continue;
        }

        let requirements: Vec<(ItemKey, i64)> = aggregated
            .iter()
            .map(|(k, per)| (k.clone(), per.saturating_mul(feasible)))
            .collect();

        if atomic_withdraw_all(network, &requirements).is_err() {
            continue;
        }

        let produced_amt = bp.output.amount.saturating_mul(feasible);
        let stack = StoredItemStack::new(bp.output.key.clone(), produced_amt);
        let deposited = network.deposit_item(stack.clone());
        let leftover = produced_amt.saturating_sub(deposited);
        if leftover > 0 {
            drive
                .pending_outputs
                .push(StoredItemStack::new(stack.key, leftover));
        }

        let card = &mut drive.cards[ci];
        card.crafted_count = card.crafted_count.saturating_add(produced_amt);
        if let CraftLimit::ExactBatch(rem) = &mut card.craft_limit {
            *rem = rem.saturating_sub(produced_amt).max(0);
        }

        drive.total_crafted = drive.total_crafted.saturating_add(produced_amt);
        report.active = true;
        report.total_batches_crafted = report.total_batches_crafted.saturating_add(feasible);
        report.total_items_produced = report.total_items_produced.saturating_add(produced_amt);
        report
            .crafted_by_blueprint
            .push((bp.blueprint_id, produced_amt));
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DriveMonitorEntry {
    pub drive_id: String,
    pub name: Option<String>,
    pub enabled: bool,
    pub overclock_cores: u8,
    pub speed_multiplier: i64,
    pub smart_core: bool,
    pub active_blueprints: usize,
    pub blocked_blueprints: usize,
    pub total_crafted: i64,
    pub pending_output_count: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssemblyMonitorSnapshot {
    pub drives: Vec<DriveMonitorEntry>,
    pub total_active_drives: usize,
    pub total_blocked_lines: usize,
    pub total_crafted: i64,
    pub shortages: Vec<AssemblyShortage>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AssemblyWorkshopState {
    pub drives: Vec<AssemblyDriveState>,
    pub total_rounds: u64,
    pub total_crafted: i64,
    pub last_shortages: Vec<AssemblyShortage>,
}

impl AssemblyWorkshopState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_drive(&mut self, drive: AssemblyDriveState) {
        self.drives.push(drive);
    }

    pub fn encode_into_card(
        card: &mut AssemblyCardData,
        craft_type: CraftType,
        grid: &[Option<ItemKey>; 9],
        registry: &RecipeRegistry,
        network: &mut impl CraftingNetworkAccess,
    ) -> Result<CraftingBlueprint, String> {
        let bp = encode_blueprint(craft_type, grid, registry)?;
        if !network.consume_power(BLUEPRINT_ENCODE_POWER_COST) {
            return Err(format!(
                "Insufficient network power: required {BLUEPRINT_ENCODE_POWER_COST}"
            ));
        }
        card.add_blueprint(bp.clone())?;
        Ok(bp)
    }

    pub fn clear_card(card: &mut AssemblyCardData) -> Vec<StoredItemStack> {
        let mut refunds: Vec<StoredItemStack> = Vec::new();
        for bp in &card.blueprints {
            for (key, amount) in bp.aggregated_inputs() {
                refunds.push(StoredItemStack::new(key, amount));
            }
        }
        card.clear();
        refunds
    }

    pub fn compile_drive_order(&self) -> Vec<usize> {
        let n = self.drives.len();
        if n <= 1 {
            return (0..n).collect();
        }
        let mut producers: super::types::FxHashMap<&ItemKey, Vec<usize>> =
            super::types::FxHashMap::default();
        for (di, drive) in self.drives.iter().enumerate() {
            for card in &drive.cards {
                if !card.enabled {
                    continue;
                }
                for bp in &card.blueprints {
                    producers.entry(&bp.output.key).or_default().push(di);
                }
            }
        }
        let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];
        let mut indeg: Vec<usize> = vec![0; n];
        for (di, drive) in self.drives.iter().enumerate() {
            let mut seen_dep = super::types::FxHashSet::default();
            for card in &drive.cards {
                if !card.enabled {
                    continue;
                }
                for bp in &card.blueprints {
                    for slot in bp.inputs.iter().flatten() {
                        if let Some(prods) = producers.get(slot) {
                            for &p in prods {
                                if p != di && seen_dep.insert(p) {
                                    adj[p].push(di);
                                    indeg[di] += 1;
                                }
                            }
                        }
                    }
                }
            }
        }
        let mut queue: std::collections::VecDeque<usize> = std::collections::VecDeque::with_capacity(n);
        for i in 0..n {
            if indeg[i] == 0 {
                queue.push_back(i);
            }
        }
        let mut order = Vec::with_capacity(n);
        let mut visited = vec![false; n];
        while let Some(u) = queue.pop_front() {
            visited[u] = true;
            order.push(u);
            for &v in &adj[u] {
                indeg[v] = indeg[v].saturating_sub(1);
                if indeg[v] == 0 {
                    queue.push_back(v);
                }
            }
        }
        for i in 0..n {
            if !visited[i] {
                order.push(i);
            }
        }
        order
    }

    pub fn tick_all_drives(
        &mut self,
        network: &mut impl CraftingNetworkAccess,
    ) -> Vec<AssemblyRoundReport> {
        self.total_rounds = self.total_rounds.saturating_add(1);
        self.last_shortages.clear();
        let order = self.compile_drive_order();
        let mut reports = Vec::with_capacity(self.drives.len());

        for di in order {
            let report = tick_assembly_drive(&mut self.drives[di], network);
            self.total_crafted = self.total_crafted.saturating_add(report.total_items_produced);
            self.last_shortages.extend(report.shortages.clone());
            reports.push(report);
        }
        reports
    }

    pub fn monitor_snapshot(&self) -> AssemblyMonitorSnapshot {
        let mut snap = AssemblyMonitorSnapshot::default();
        for drive in &self.drives {
            let active_blueprints: usize = drive
                .cards
                .iter()
                .filter(|c| c.enabled)
                .map(|c| c.blueprints.len())
                .sum();
            let blocked_bps: HashSet<&str> = drive
                .last_shortages
                .iter()
                .map(|s| s.blueprint_id.as_str())
                .collect();
            let blocked_count = blocked_bps.len();

            if drive.enabled && active_blueprints > 0 {
                snap.total_active_drives += 1;
            }
            snap.total_blocked_lines += blocked_count;
            snap.total_crafted = snap.total_crafted.saturating_add(drive.total_crafted);
            snap.shortages.extend(drive.last_shortages.clone());

            snap.drives.push(DriveMonitorEntry {
                drive_id: drive.drive_id.clone(),
                name: drive.name.clone(),
                enabled: drive.enabled,
                overclock_cores: drive.overclock_cores,
                speed_multiplier: drive.speed_multiplier(),
                smart_core: drive.smart_core,
                active_blueprints,
                blocked_blueprints: blocked_count,
                total_crafted: drive.total_crafted,
                pending_output_count: drive.pending_outputs.len(),
            });
        }
        snap
    }
}

pub fn craft_expansion_workbench(
    grid: &[Option<ItemKey>; 9],
    registry: &RecipeRegistry,
) -> Result<StoredItemStack, String> {
    let recipe = registry
        .find_match(CraftType::ExpansionWorkbench, grid)
        .ok_or_else(|| "No matching ExpansionWorkbench recipe".to_string())?;
    Ok(recipe.output.clone())
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuantumStorageItem {
    pub custom_item_id: String,
    pub max_amount: i64,
    pub stored_item: Option<ItemKey>,
    pub stored_amount: i64,
    pub void_excess: bool,
}

pub fn craft_quantum_workbench(
    grid: &[Option<ItemKey>; 9],
    center_quantum: Option<&QuantumStorageItem>,
    new_max_amount: Option<i64>,
    registry: &RecipeRegistry,
) -> Result<(StoredItemStack, Option<QuantumStorageItem>), String> {
    let recipe = registry
        .find_match(CraftType::QuantumWorkbench, grid)
        .ok_or_else(|| "No matching QuantumWorkbench recipe".to_string())?;

    let upgraded_quantum = center_quantum.map(|old| QuantumStorageItem {
        custom_item_id: recipe
            .output
            .key
            .custom_item_id
            .as_deref()
            .unwrap_or(recipe.output.key.item_id.as_ref())
            .to_string(),
        max_amount: new_max_amount.unwrap_or(old.max_amount),
        stored_item: old.stored_item.clone(),
        stored_amount: old.stored_amount,
        void_excess: old.void_excess,
    });

    Ok((recipe.output.clone(), upgraded_quantum))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DrawerTier {
    Mini,
    Small,
    Medium,
    Large,
    Huge,
    Super,
}

impl DrawerTier {
    pub fn next(self) -> Option<Self> {
        match self {
            DrawerTier::Mini => Some(DrawerTier::Small),
            DrawerTier::Small => Some(DrawerTier::Medium),
            DrawerTier::Medium => Some(DrawerTier::Large),
            DrawerTier::Large => Some(DrawerTier::Huge),
            DrawerTier::Huge => Some(DrawerTier::Super),
            DrawerTier::Super => None,
        }
    }

    pub fn max_each(self) -> i64 {
        match self {
            DrawerTier::Mini => 2_048,
            DrawerTier::Small => 4_096,
            DrawerTier::Medium => 32_768,
            DrawerTier::Large => 262_144,
            DrawerTier::Huge => 2_097_152,
            DrawerTier::Super => i64::from(i32::MAX),
        }
    }

    pub fn upgrade_material_id(self) -> Option<&'static str> {
        match self {
            DrawerTier::Mini => Some("minecraft:iron_ingot"),
            DrawerTier::Small => Some("minecraft:gold_ingot"),
            DrawerTier::Medium => Some("minecraft:diamond"),
            DrawerTier::Large => Some("minecraft:emerald"),
            DrawerTier::Huge => Some("minecraft:netherite_ingot"),
            DrawerTier::Super => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DrawerData {
    pub drawer_id: u64,
    pub tier: DrawerTier,
    pub locked: bool,
    pub void_excess: bool,
    pub stored_items: Vec<StoredItemStack>,
}

pub fn upgrade_storage_unit(
    drawer: &DrawerData,
    upgrade_grid: &[Option<ItemKey>; 9],
) -> Result<DrawerData, String> {
    let next_tier = drawer
        .tier
        .next()
        .ok_or_else(|| format!("Drawer tier {:?} is already at maximum", drawer.tier))?;
    let required_mat = drawer
        .tier
        .upgrade_material_id()
        .ok_or_else(|| "No upgrade material defined for maximum tier".to_string())?;

    if upgrade_grid[4].is_none() {
        return Err("Center slot (index 4) must contain the drawer to upgrade".to_string());
    }

    let expected_key = ItemKey::vanilla(required_mat);
    for (idx, slot) in upgrade_grid.iter().enumerate() {
        if idx == 4 {
            continue;
        }
        match slot {
            Some(item) if item.matches(&expected_key, MatchOption::MaterialOnly) => {}
            Some(other) => {
                return Err(format!(
                    "Slot {idx} has '{}', expected '{required_mat}' for {:?} -> {next_tier:?} upgrade",
                    other.item_id, drawer.tier
                ));
            }
            None => {
                return Err(format!(
                    "Missing upgrade material '{required_mat}' in slot {idx}"
                ));
            }
        }
    }

    let mut upgraded = drawer.clone();
    upgraded.tier = next_tier;
    Ok(upgraded)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuantumCacheSnapshot {
    pub item: ItemKey,
    pub amount: i64,
    pub max_amount: i64,
    pub void_excess: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConvertedStorageCard {
    pub card_item_id: String,
    pub item: ItemKey,
    pub amount: i64,
}

pub fn convert_quantum_to_storage_card(
    cache: &QuantumCacheSnapshot,
) -> Result<ConvertedStorageCard, String> {
    if cache.amount < STORAGE_CARD_MIN_ITEMS {
        return Err(format!(
            "Quantum storage has {} items; at least {STORAGE_CARD_MIN_ITEMS} required to convert",
            cache.amount
        ));
    }
    Ok(ConvertedStorageCard {
        card_item_id: "FINALTECH_STORAGE_CARD".to_string(),
        item: cache.item.clone(),
        amount: cache.amount,
    })
}

pub fn convert_storage_card_to_quantum(
    card: &ConvertedStorageCard,
    target_max_amount: i64,
) -> Result<QuantumCacheSnapshot, String> {
    if card.amount <= 0 {
        return Err("Storage card contains no items".to_string());
    }
    if target_max_amount < card.amount {
        return Err(format!(
            "Target quantum storage capacity ({target_max_amount}) is smaller than card amount ({})",
            card.amount
        ));
    }
    Ok(QuantumCacheSnapshot {
        item: card.item.clone(),
        amount: card.amount,
        max_amount: target_max_amount,
        void_excess: false,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum FacingPreset {
    North,
    South,
    East,
    West,
    Up,
    Down,
    #[default]
    Auto,
}

impl FacingPreset {
    pub fn as_str(self) -> &'static str {
        match self {
            FacingPreset::North => "NORTH",
            FacingPreset::South => "SOUTH",
            FacingPreset::East => "EAST",
            FacingPreset::West => "WEST",
            FacingPreset::Up => "UP",
            FacingPreset::Down => "DOWN",
            FacingPreset::Auto => "AUTO",
        }
    }

    pub fn from_name(s: &str) -> Option<Self> {
        match s.trim().to_ascii_uppercase().as_str() {
            "NORTH" => Some(FacingPreset::North),
            "SOUTH" => Some(FacingPreset::South),
            "EAST" => Some(FacingPreset::East),
            "WEST" => Some(FacingPreset::West),
            "UP" => Some(FacingPreset::Up),
            "DOWN" => Some(FacingPreset::Down),
            "AUTO" => Some(FacingPreset::Auto),
            _ => None,
        }
    }

    pub fn to_facing(self) -> Option<Facing> {
        match self {
            FacingPreset::North => Some(Facing::North),
            FacingPreset::South => Some(Facing::South),
            FacingPreset::East => Some(Facing::East),
            FacingPreset::West => Some(Facing::West),
            FacingPreset::Up => Some(Facing::Up),
            FacingPreset::Down => Some(Facing::Down),
            FacingPreset::Auto => None,
        }
    }
}

impl From<Facing> for FacingPreset {
    fn from(value: Facing) -> Self {
        match value {
            Facing::North => FacingPreset::North,
            Facing::South => FacingPreset::South,
            Facing::East => FacingPreset::East,
            Facing::West => FacingPreset::West,
            Facing::Up => FacingPreset::Up,
            Facing::Down => FacingPreset::Down,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FacingPresetterState {
    pub preset: FacingPreset,
}

impl FacingPresetterState {
    pub fn new(preset: FacingPreset) -> Self {
        Self { preset }
    }

    pub fn set_preset(&mut self, preset: FacingPreset) {
        self.preset = preset;
    }

    pub fn apply_to_item(&self, item: &mut ItemKey) -> Result<(), String> {
        apply_facing_preset(item, self.preset)
    }
}

pub fn apply_facing_preset(item: &mut ItemKey, preset: FacingPreset) -> Result<(), String> {
    if item.custom_item_id.is_none() {
        return Err("FacingPresetter only applies to custom directional network items".to_string());
    }

    let lore_line = format!("{FACING_PRESET_LORE_PREFIX}{}", preset.as_str());
    if let Some(pos) = item
        .lore
        .iter()
        .position(|line| line.starts_with(FACING_PRESET_LORE_PREFIX))
    {
        item.lore[pos] = lore_line;
    } else {
        item.lore.push(lore_line);
    }

    let tag_bytes = [FACING_PRESET_NBT_PREFIX, preset.as_str().as_bytes()].concat();
    if let Some(pos) = find_subslice(&item.nbt_bytes, FACING_PRESET_NBT_PREFIX) {
        let end = item.nbt_bytes[pos..]
            .iter()
            .position(|&b| b == b';')
            .map(|rel| pos + rel)
            .unwrap_or(item.nbt_bytes.len());
        item.nbt_bytes.splice(pos..end, tag_bytes);
    } else {
        if !item.nbt_bytes.is_empty() && !item.nbt_bytes.ends_with(b";") {
            item.nbt_bytes.push(b';');
        }
        item.nbt_bytes.extend_from_slice(&tag_bytes);
    }

    item.recompute_fingerprint();
    Ok(())
}

pub fn read_facing_preset(item: &ItemKey) -> Option<FacingPreset> {
    if let Some(pos) = find_subslice(&item.nbt_bytes, FACING_PRESET_NBT_PREFIX) {
        let start = pos + FACING_PRESET_NBT_PREFIX.len();
        let end = item.nbt_bytes[start..]
            .iter()
            .position(|&b| b == b';')
            .map(|rel| start + rel)
            .unwrap_or(item.nbt_bytes.len());
        if let Ok(name) = std::str::from_utf8(&item.nbt_bytes[start..end]) {
            if let Some(preset) = FacingPreset::from_name(name) {
                return Some(preset);
            }
        }
    }

    item.lore
        .iter()
        .find_map(|line| line.strip_prefix(FACING_PRESET_LORE_PREFIX))
        .and_then(FacingPreset::from_name)
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemDiffField {
    ItemId,
    CustomItemId,
    DisplayName,
    Lore,
    NbtBytes,
}

impl fmt::Display for ItemDiffField {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ItemDiffField::ItemId => write!(f, "item_id"),
            ItemDiffField::CustomItemId => write!(f, "custom_item_id"),
            ItemDiffField::DisplayName => write!(f, "display_name"),
            ItemDiffField::Lore => write!(f, "lore"),
            ItemDiffField::NbtBytes => write!(f, "nbt_bytes"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemFieldDiff {
    pub field: ItemDiffField,
    pub left: String,
    pub right: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemDiffReport {
    pub identical: bool,
    pub fingerprint_match: bool,
    pub differences: Vec<ItemFieldDiff>,
}

pub fn diff_items(left: &ItemKey, right: &ItemKey) -> ItemDiffReport {
    let mut differences = Vec::new();

    if left.item_id != right.item_id {
        differences.push(ItemFieldDiff {
            field: ItemDiffField::ItemId,
            left: left.item_id.to_string(),
            right: right.item_id.to_string(),
        });
    }
    if left.custom_item_id != right.custom_item_id {
        differences.push(ItemFieldDiff {
            field: ItemDiffField::CustomItemId,
            left: format!("{:?}", left.custom_item_id),
            right: format!("{:?}", right.custom_item_id),
        });
    }
    if left.display_name != right.display_name {
        differences.push(ItemFieldDiff {
            field: ItemDiffField::DisplayName,
            left: format!("{:?}", left.display_name),
            right: format!("{:?}", right.display_name),
        });
    }
    if left.lore != right.lore {
        differences.push(ItemFieldDiff {
            field: ItemDiffField::Lore,
            left: format!("{:?}", left.lore),
            right: format!("{:?}", right.lore),
        });
    }
    if left.nbt_bytes != right.nbt_bytes {
        differences.push(ItemFieldDiff {
            field: ItemDiffField::NbtBytes,
            left: format!("{:?}", left.nbt_bytes),
            right: format!("{:?}", right.nbt_bytes),
        });
    }

    ItemDiffReport {
        identical: differences.is_empty(),
        fingerprint_match: left.fingerprint == right.fingerprint,
        differences,
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SmartCraftingGrid {
    pub registry: RecipeRegistry,
    pub craft_type: CraftType,
}

impl SmartCraftingGrid {
    pub fn new(registry: RecipeRegistry) -> Self {
        Self {
            registry,
            craft_type: CraftType::CraftingTable,
        }
    }

    pub fn with_craft_type(mut self, craft_type: CraftType) -> Self {
        self.craft_type = craft_type;
        self
    }

    pub fn craft_from_grid(
        &self,
        grid: &[Option<ItemKey>; 9],
        network: &mut impl CraftingNetworkAccess,
        max_times: i64,
    ) -> Option<StoredItemStack> {
        craft_from_grid_with_registry(self.craft_type, grid, network, &self.registry, max_times)
    }
}

pub fn craft_from_grid(
    grid: &[Option<ItemKey>; 9],
    network: &mut impl CraftingNetworkAccess,
    max_times: i64,
) -> Option<StoredItemStack> {
    static DEFAULT_REGISTRY: std::sync::OnceLock<RecipeRegistry> = std::sync::OnceLock::new();
    let registry = DEFAULT_REGISTRY.get_or_init(RecipeRegistry::with_vanilla_defaults);
    craft_from_grid_with_registry(CraftType::CraftingTable, grid, network, registry, max_times)
}

pub fn craft_from_grid_with_registry(
    craft_type: CraftType,
    grid: &[Option<ItemKey>; 9],
    network: &mut impl CraftingNetworkAccess,
    registry: &RecipeRegistry,
    max_times: i64,
) -> Option<StoredItemStack> {
    if max_times <= 0 {
        return None;
    }

    let recipe = registry.find_match(craft_type, grid)?;
    let aggregated = aggregate_grid_inputs(grid);
    if aggregated.is_empty() || recipe.output.amount <= 0 {
        return None;
    }

    let mut feasible = max_times;
    for (key, per_craft) in &aggregated {
        let have = network.count_item(key).max(0);
        feasible = feasible.min(have / *per_craft);
        if feasible <= 0 {
            return None;
        }
    }

    let requirements: Vec<(ItemKey, i64)> = aggregated
        .iter()
        .map(|(k, per)| (k.clone(), per.saturating_mul(feasible)))
        .collect();

    atomic_withdraw_all(network, &requirements).ok()?;

    Some(StoredItemStack::new(
        recipe.output.key.clone(),
        recipe.output.amount.saturating_mul(feasible),
    ))
}

#[derive(Clone, Debug, Default)]
pub struct CraftingWatchlist {
    sleeping: super::types::FxHashSet<BlockCoord>,
    by_item_fp: super::types::FxHashMap<u64, Vec<BlockCoord>>,
    waiting_space: Vec<BlockCoord>,
    waiting_power: Vec<BlockCoord>,
}

impl CraftingWatchlist {
    pub fn new() -> Self {
        Self::default()
    }

    #[inline]
    pub fn is_sleeping(&self, coord: &BlockCoord) -> bool {
        self.sleeping.contains(coord)
    }

    #[inline]
    pub fn sleeping_count(&self) -> usize {
        self.sleeping.len()
    }

    pub fn sleep_on_missing_items(&mut self, coord: BlockCoord, missing_fps: &[u64]) {
        if missing_fps.is_empty() {
            return;
        }
        if self.sleeping.insert(coord) {
            for &fp in missing_fps {
                let list = self.by_item_fp.entry(fp).or_default();
                if !list.contains(&coord) {
                    list.push(coord);
                }
            }
        }
    }

    pub fn sleep_on_output_full(&mut self, coord: BlockCoord) {
        if self.sleeping.insert(coord) {
            self.waiting_space.push(coord);
        }
    }

    pub fn sleep_on_power(&mut self, coord: BlockCoord) {
        if self.sleeping.insert(coord) {
            self.waiting_power.push(coord);
        }
    }

    #[inline]
    pub fn notify_item_deposited(&mut self, item_fp: u64) {
        if self.by_item_fp.is_empty() {
            return;
        }
        if let Some(waiters) = self.by_item_fp.remove(&item_fp) {
            for c in waiters {
                self.sleeping.remove(&c);
            }
        }
    }

    #[inline]
    pub fn notify_space_freed(&mut self) {
        if self.waiting_space.is_empty() {
            return;
        }
        for c in self.waiting_space.drain(..) {
            self.sleeping.remove(&c);
        }
    }

    #[inline]
    pub fn notify_power_added(&mut self) {
        if self.waiting_power.is_empty() {
            return;
        }
        for c in self.waiting_power.drain(..) {
            self.sleeping.remove(&c);
        }
    }

    pub fn wake_all(&mut self) {
        self.sleeping.clear();
        self.by_item_fp.clear();
        self.waiting_space.clear();
        self.waiting_power.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct MockNetwork {
        items: HashMap<ItemKey, i64>,
        power: i64,
        capacity_override: Option<i64>,
        fail_withdraw_key: Option<ItemKey>,
    }

    impl MockNetwork {
        fn new(power: i64) -> Self {
            Self {
                items: HashMap::new(),
                power,
                capacity_override: None,
                fail_withdraw_key: None,
            }
        }

        fn insert(&mut self, key: ItemKey, amount: i64) {
            *self.items.entry(key).or_insert(0) += amount;
        }
    }

    impl CraftingNetworkAccess for MockNetwork {
        fn count_item(&self, key: &ItemKey) -> i64 {
            self.items.get(key).copied().unwrap_or(0)
        }

        fn withdraw_item(&mut self, key: &ItemKey, amount: i64) -> i64 {
            if let Some(fail_key) = &self.fail_withdraw_key {
                if fail_key == key {
                    return 0;
                }
            }
            let entry = self.items.entry(key.clone()).or_insert(0);
            let take = (*entry).min(amount.max(0));
            *entry -= take;
            if *entry == 0 {
                self.items.remove(key);
            }
            take
        }

        fn deposit_item(&mut self, stack: StoredItemStack) -> i64 {
            let cap = self.capacity_override.unwrap_or(i64::MAX);
            let accept = stack.amount.max(0).min(cap);
            if accept > 0 {
                *self.items.entry(stack.key).or_insert(0) += accept;
            }
            accept
        }

        fn consume_power(&mut self, amount: i64) -> bool {
            if self.power >= amount {
                self.power -= amount;
                true
            } else {
                false
            }
        }

        fn available_capacity(&self, _key: &ItemKey) -> i64 {
            self.capacity_override.unwrap_or(i64::MAX)
        }
    }

    fn grid_of(names: [&str; 9]) -> [Option<ItemKey>; 9] {
        std::array::from_fn(|i| {
            if names[i].is_empty() {
                None
            } else {
                Some(ItemKey::vanilla(names[i]))
            }
        })
    }

    #[test]
    fn test_shaped_and_shapeless_recipe_matching() {
        let reg = RecipeRegistry::with_vanilla_defaults();

        let log_grid = grid_of(["", "", "", "", "", "", "", "", "oak_log"]);
        let matched = reg
            .find_match(CraftType::CraftingTable, &log_grid)
            .expect("oak_log should match planks");
        assert_eq!(matched.output.key, ItemKey::vanilla("oak_planks"));
        assert_eq!(matched.output.amount, 4);

        let table_grid = grid_of([
            "", "", "", "", "oak_planks", "oak_planks", "", "oak_planks", "oak_planks",
        ]);
        let matched_table = reg
            .find_match(CraftType::CraftingTable, &table_grid)
            .expect("shifted 2x2 planks should match crafting_table");
        assert_eq!(matched_table.output.key, ItemKey::vanilla("crafting_table"));

        let bad_sticks = grid_of(["oak_planks", "oak_planks", "", "", "", "", "", "", ""]);
        assert!(reg.find_match(CraftType::CraftingTable, &bad_sticks).is_none());

        let hopper_grid = grid_of([
            "iron_ingot",
            "",
            "iron_ingot",
            "iron_ingot",
            "chest",
            "iron_ingot",
            "",
            "iron_ingot",
            "",
        ]);
        let hopper = reg
            .find_match(CraftType::CraftingTable, &hopper_grid)
            .expect("hopper recipe should match");
        assert_eq!(hopper.output.key, ItemKey::vanilla("hopper"));

        let mut reg_mut = reg;
        let custom_out = ItemKey::custom("minecraft:beacon", "NTW_CONTROLLER", Some("Controller".into()));
        let custom_grid = grid_of([
            "iron_block",
            "redstone_block",
            "iron_block",
            "redstone_block",
            "diamond_block",
            "redstone_block",
            "iron_block",
            "redstone_block",
            "iron_block",
        ]);
        reg_mut.register_recipe(CraftingRecipe::shaped(
            "netex:controller",
            CraftType::ExpansionWorkbench,
            custom_grid.clone(),
            StoredItemStack::new(custom_out.clone(), 1),
        ));
        let found = reg_mut
            .find_match(CraftType::ExpansionWorkbench, &custom_grid)
            .expect("custom recipe should match");
        assert_eq!(found.output.key, custom_out);
    }

    #[test]
    fn test_blueprint_encode_and_decode() {
        let reg = RecipeRegistry::with_vanilla_defaults();
        let chest_grid = grid_of([
            "oak_planks",
            "oak_planks",
            "oak_planks",
            "oak_planks",
            "",
            "oak_planks",
            "oak_planks",
            "oak_planks",
            "oak_planks",
        ]);

        let bp = encode_blueprint(CraftType::CraftingTable, &chest_grid, &reg)
            .expect("chest blueprint should encode");
        assert_eq!(bp.craft_type, CraftType::CraftingTable);
        assert_eq!(bp.output.key, ItemKey::vanilla("chest"));
        assert_eq!(bp.output.amount, 1);

        let (decoded_grid, decoded_out) = decode_blueprint(&bp);
        assert_eq!(decoded_grid, chest_grid);
        assert_eq!(decoded_out, StoredItemStack::new(ItemKey::vanilla("chest"), 1));

        let empty: [Option<ItemKey>; 9] = std::array::from_fn(|_| None);
        assert!(encode_blueprint(CraftType::CraftingTable, &empty, &reg).is_err());
    }

    #[test]
    fn test_auto_crafter_atomic_zero_loss_when_ingredient_missing() {
        let reg = RecipeRegistry::with_vanilla_defaults();
        let piston_grid = grid_of([
            "oak_planks",
            "oak_planks",
            "oak_planks",
            "cobblestone",
            "iron_ingot",
            "cobblestone",
            "cobblestone",
            "redstone",
            "cobblestone",
        ]);
        let bp = encode_blueprint(CraftType::CraftingTable, &piston_grid, &reg).unwrap();

        let mut net = MockNetwork::new(10_000);
        net.insert(ItemKey::vanilla("oak_planks"), 3);
        net.insert(ItemKey::vanilla("cobblestone"), 4);
        net.insert(ItemKey::vanilla("iron_ingot"), 1);

        let mut crafter = AutoCrafterState::basic(100, false).with_blueprint(bp.clone());
        let outcome = tick_auto_crafter(&mut crafter, &mut net);

        match outcome {
            AutoCraftOutcome::MissingIngredients(missing) => {
                assert_eq!(missing.len(), 1);
                assert_eq!(missing[0].0, ItemKey::vanilla("redstone"));
                assert_eq!(missing[0].1, 1);
            }
            other => panic!("expected MissingIngredients, got {other:?}"),
        }

        assert_eq!(net.count_item(&ItemKey::vanilla("oak_planks")), 3);
        assert_eq!(net.count_item(&ItemKey::vanilla("cobblestone")), 4);
        assert_eq!(net.count_item(&ItemKey::vanilla("iron_ingot")), 1);
        assert_eq!(net.power, 10_000);

        net.insert(ItemKey::vanilla("redstone"), 1);
        net.fail_withdraw_key = Some(ItemKey::vanilla("redstone"));
        let outcome2 = tick_auto_crafter(&mut crafter, &mut net);
        assert!(matches!(outcome2, AutoCraftOutcome::MissingIngredients(_)));
        assert_eq!(net.count_item(&ItemKey::vanilla("oak_planks")), 3);
        assert_eq!(net.count_item(&ItemKey::vanilla("cobblestone")), 4);
        assert_eq!(net.count_item(&ItemKey::vanilla("iron_ingot")), 1);
        assert_eq!(net.count_item(&ItemKey::vanilla("redstone")), 1);
    }

    #[test]
    fn test_auto_crafter_withhold_and_advanced_batching() {
        let reg = RecipeRegistry::with_vanilla_defaults();
        let iron_block_grid = grid_of([
            "iron_ingot",
            "iron_ingot",
            "iron_ingot",
            "iron_ingot",
            "iron_ingot",
            "iron_ingot",
            "iron_ingot",
            "iron_ingot",
            "iron_ingot",
        ]);
        let bp = encode_blueprint(CraftType::CraftingTable, &iron_block_grid, &reg).unwrap();

        let mut net = MockNetwork::new(5_000);
        net.insert(ItemKey::vanilla("iron_ingot"), 27);
        let mut basic = AutoCrafterState::basic(50, true).with_blueprint(bp.clone());

        let r1 = tick_auto_crafter(&mut basic, &mut net);
        assert_eq!(
            r1,
            AutoCraftOutcome::Crafted {
                batches: 1,
                output_amount: 1,
                power_used: 50,
            }
        );
        assert_eq!(net.count_item(&ItemKey::vanilla("iron_ingot")), 18);
        assert_eq!(net.count_item(&ItemKey::vanilla("iron_block")), 0);
        assert_eq!(
            basic.internal_output,
            Some(StoredItemStack::new(ItemKey::vanilla("iron_block"), 1))
        );

        let mut net2 = MockNetwork::new(10_000);
        net2.insert(ItemKey::vanilla("iron_ingot"), 45);
        let mut adv = AutoCrafterState::advanced(25, false, 10, 8).with_blueprint(bp);

        let r2 = tick_auto_crafter(&mut adv, &mut net2);
        assert_eq!(
            r2,
            AutoCraftOutcome::Crafted {
                batches: 5,
                output_amount: 5,
                power_used: 125,
            }
        );
        assert_eq!(net2.count_item(&ItemKey::vanilla("iron_ingot")), 0);
        assert_eq!(net2.count_item(&ItemKey::vanilla("iron_block")), 5);
        assert_eq!(net2.power, 9_875);
    }

    #[test]
    fn test_assembly_drive_overclock_smart_core_and_stock_targets() {
        let reg = RecipeRegistry::with_vanilla_defaults();
        let planks_bp = encode_blueprint(
            CraftType::CraftingTable,
            &grid_of(["oak_log", "", "", "", "", "", "", "", ""]),
            &reg,
        )
        .unwrap();
        let sticks_bp = encode_blueprint(
            CraftType::CraftingTable,
            &grid_of(["oak_planks", "", "", "oak_planks", "", "", "", "", ""]),
            &reg,
        )
        .unwrap();
        let hopper_bp = encode_blueprint(
            CraftType::CraftingTable,
            &grid_of([
                "iron_ingot",
                "",
                "iron_ingot",
                "iron_ingot",
                "chest",
                "iron_ingot",
                "",
                "iron_ingot",
                "",
            ]),
            &reg,
        )
        .unwrap();

        let mut drive = AssemblyDriveState::new("drive-1");
        drive.overclock_cores = 2;
        drive.smart_core = true;
        assert_eq!(drive.speed_multiplier(), 4);

        let card_sticks = AssemblyCardData::new("card-sticks", CraftLimit::StockTarget(16))
            .with_blueprint(sticks_bp)
            .unwrap();
        let card_hopper = AssemblyCardData::new("card-hopper", CraftLimit::ExactBatch(2))
            .with_blueprint(hopper_bp)
            .unwrap();
        let card_planks = AssemblyCardData::new("card-planks", CraftLimit::ExactBatch(8))
            .with_blueprint(planks_bp)
            .unwrap();

        drive.install_card(card_sticks);
        drive.install_card(card_hopper);
        drive.install_card(card_planks);

        let mut net = MockNetwork::new(10_000);
        net.insert(ItemKey::vanilla("oak_log"), 10);

        let mut workshop = AssemblyWorkshopState::new();
        workshop.add_drive(drive);

        let reports = workshop.tick_all_drives(&mut net);
        assert_eq!(reports.len(), 1);
        let rep = &reports[0];
        assert!(rep.active);
        assert_eq!(net.count_item(&ItemKey::vanilla("oak_log")), 8);
        assert_eq!(net.count_item(&ItemKey::vanilla("oak_planks")), 0);
        assert_eq!(net.count_item(&ItemKey::vanilla("stick")), 16);
        assert!(rep.skipped_blueprints.iter().any(|id| id.contains("hopper")));
        assert!(!rep.shortages.is_empty());

        assert_eq!(workshop.drives[0].cards[2].craft_limit, CraftLimit::ExactBatch(0));

        let reports2 = workshop.tick_all_drives(&mut net);
        assert!(!reports2[0].active);
        assert_eq!(net.count_item(&ItemKey::vanilla("stick")), 16);

        let snap = workshop.monitor_snapshot();
        assert_eq!(snap.total_active_drives, 1);
        assert_eq!(snap.total_blocked_lines, 1);
        assert_eq!(snap.total_crafted, 24);
    }

    #[test]
    fn test_assembly_drive_batch_fetch_shared_ingredient() {
        let reg = RecipeRegistry::with_vanilla_defaults();
        let bucket_bp = encode_blueprint(
            CraftType::CraftingTable,
            &grid_of(["iron_ingot", "", "iron_ingot", "", "iron_ingot", "", "", "", ""]),
            &reg,
        )
        .unwrap();
        let bars_bp = encode_blueprint(
            CraftType::CraftingTable,
            &grid_of([
                "iron_ingot",
                "iron_ingot",
                "iron_ingot",
                "iron_ingot",
                "iron_ingot",
                "iron_ingot",
                "",
                "",
                "",
            ]),
            &reg,
        )
        .unwrap();

        let mut drive = AssemblyDriveState::new("drive-batch");
        drive.overclock_cores = 4;
        assert_eq!(drive.speed_multiplier(), 16);
        drive.install_card(
            AssemblyCardData::new("c1", CraftLimit::ExactBatch(2))
                .with_blueprint(bucket_bp)
                .unwrap(),
        );
        drive.install_card(
            AssemblyCardData::new("c2", CraftLimit::ExactBatch(16))
                .with_blueprint(bars_bp)
                .unwrap(),
        );

        let mut net = MockNetwork::new(10_000);
        net.insert(ItemKey::vanilla("iron_ingot"), 12);

        let rep = tick_assembly_drive(&mut drive, &mut net);
        assert!(rep.active);
        assert_eq!(net.count_item(&ItemKey::vanilla("iron_ingot")), 0);
        assert_eq!(net.count_item(&ItemKey::vanilla("bucket")), 2);
        assert_eq!(net.count_item(&ItemKey::vanilla("iron_bars")), 16);
    }

    #[test]
    fn test_manual_utility_machines_and_item_differenter() {
        let a = ItemKey::custom("minecraft:diamond", "NTW_CORE", Some("Core A".into()))
            .with_lore(vec!["Line 1".into()])
            .with_nbt(vec![1, 2, 3]);
        let b = ItemKey::custom("minecraft:emerald", "NTW_CORE_2", Some("Core B".into()))
            .with_lore(vec!["Line 2".into()])
            .with_nbt(vec![4, 5]);

        let same = diff_items(&a, &a);
        assert!(same.identical);
        assert!(same.fingerprint_match);
        assert!(same.differences.is_empty());

        let report = diff_items(&a, &b);
        assert!(!report.identical);
        assert_eq!(report.differences.len(), 5);
        let fields: Vec<ItemDiffField> = report.differences.iter().map(|d| d.field).collect();
        assert_eq!(
            fields,
            vec![
                ItemDiffField::ItemId,
                ItemDiffField::CustomItemId,
                ItemDiffField::DisplayName,
                ItemDiffField::Lore,
                ItemDiffField::NbtBytes,
            ]
        );

        let mut pusher = ItemKey::custom("minecraft:dispenser", "NTW_PUSHER", Some("Pusher".into()));
        let mut presetter = FacingPresetterState::new(FacingPreset::East);
        presetter.apply_to_item(&mut pusher).unwrap();
        assert_eq!(read_facing_preset(&pusher), Some(FacingPreset::East));
        presetter.set_preset(FacingPreset::Down);
        presetter.apply_to_item(&mut pusher).unwrap();
        assert_eq!(read_facing_preset(&pusher), Some(FacingPreset::Down));
        assert_eq!(pusher.lore.len(), 1);

        let drawer = DrawerData {
            drawer_id: 42,
            tier: DrawerTier::Mini,
            locked: true,
            void_excess: true,
            stored_items: vec![StoredItemStack::new(ItemKey::vanilla("diamond"), 1_500)],
        };
        let upgrade_grid = grid_of([
            "iron_ingot",
            "iron_ingot",
            "iron_ingot",
            "iron_ingot",
            "chest",
            "iron_ingot",
            "iron_ingot",
            "iron_ingot",
            "iron_ingot",
        ]);
        let upgraded = upgrade_storage_unit(&drawer, &upgrade_grid).expect("upgrade should succeed");
        assert_eq!(upgraded.tier, DrawerTier::Small);
        assert_eq!(upgraded.drawer_id, 42);
        assert!(upgraded.locked);
        assert!(upgraded.void_excess);
        assert_eq!(upgraded.stored_items, drawer.stored_items);

        let bad_grid = grid_of([
            "gold_ingot",
            "iron_ingot",
            "iron_ingot",
            "iron_ingot",
            "chest",
            "iron_ingot",
            "iron_ingot",
            "iron_ingot",
            "iron_ingot",
        ]);
        assert!(upgrade_storage_unit(&drawer, &bad_grid).is_err());

        let too_small = QuantumCacheSnapshot {
            item: ItemKey::vanilla("cobblestone"),
            amount: 100,
            max_amount: 65_536,
            void_excess: false,
        };
        assert!(convert_quantum_to_storage_card(&too_small).is_err());

        let valid_cache = QuantumCacheSnapshot {
            item: ItemKey::vanilla("cobblestone"),
            amount: 8_192,
            max_amount: 65_536,
            void_excess: false,
        };
        let card = convert_quantum_to_storage_card(&valid_cache).unwrap();
        assert_eq!(card.amount, 8_192);
        let back = convert_storage_card_to_quantum(&card, 65_536).unwrap();
        assert_eq!(back.amount, 8_192);
        assert_eq!(back.item, ItemKey::vanilla("cobblestone"));

        let mut reg = RecipeRegistry::with_vanilla_defaults();
        let q1 = ItemKey::custom("minecraft:chest", "NTW_QUANTUM_STORAGE_1", None);
        let q2 = ItemKey::custom("minecraft:chest", "NTW_QUANTUM_STORAGE_2", None);
        let q_grid = [
            Some(ItemKey::vanilla("iron_ingot")),
            Some(ItemKey::vanilla("iron_ingot")),
            Some(ItemKey::vanilla("iron_ingot")),
            Some(ItemKey::vanilla("iron_ingot")),
            Some(q1.clone()),
            Some(ItemKey::vanilla("iron_ingot")),
            Some(ItemKey::vanilla("iron_ingot")),
            Some(ItemKey::vanilla("iron_ingot")),
            Some(ItemKey::vanilla("iron_ingot")),
        ];
        reg.register_recipe(CraftingRecipe::shaped(
            "netex:quantum_2",
            CraftType::QuantumWorkbench,
            q_grid.clone(),
            StoredItemStack::new(q2.clone(), 1),
        ));
        let old_q = QuantumStorageItem {
            custom_item_id: "NTW_QUANTUM_STORAGE_1".into(),
            max_amount: 4_096,
            stored_item: Some(ItemKey::vanilla("diamond")),
            stored_amount: 2_000,
            void_excess: true,
        };
        let (out_stack, new_q) =
            craft_quantum_workbench(&q_grid, Some(&old_q), Some(32_768), &reg).unwrap();
        assert_eq!(out_stack.key, q2);
        let new_q = new_q.unwrap();
        assert_eq!(new_q.max_amount, 32_768);
        assert_eq!(new_q.stored_amount, 2_000);
        assert_eq!(new_q.stored_item, Some(ItemKey::vanilla("diamond")));
        assert!(new_q.void_excess);

        let mut net = MockNetwork::new(0);
        net.insert(ItemKey::vanilla("oak_log"), 5);
        let crafted = craft_from_grid(
            &grid_of(["oak_log", "", "", "", "", "", "", "", ""]),
            &mut net,
            3,
        )
        .expect("should craft 3 batches of oak_planks");
        assert_eq!(crafted.key, ItemKey::vanilla("oak_planks"));
        assert_eq!(crafted.amount, 12);
        assert_eq!(net.count_item(&ItemKey::vanilla("oak_log")), 2);
    }
}
