//! Module E2E: NetworksExpansion Survival Progression & Vanilla Workbench GUI.
//!
//! Covers:
//! 1. Full item catalog, recipe ingredient/output integrity, vanilla block/item ID validation,
//!    and transitive vanilla-only craftability reachability across all survival items.
//! 2. End-to-end survival tech-tree progression starting strictly from vanilla items in
//!    `MockPlayerInventory`, crafting step-by-step across `EnhancedCraftingTable`,
//!    `QuantumWorkbench`, and `ExpansionWorkbench` up to `NTW_QUANTUM_STORAGE_0` and
//!    `NTW_EXPANSION_GRID_NEW_STYLE` with exact inventory consumption/output verification.
//! 3. 54-slot (6-row) vanilla chest Workbench GUI layout, full pagination across all
//!    `ExpansionWorkbench` recipes, one-click auto-fill, Craft ×1, Craft ×64 (partial & capped),
//!    and atomic `MissingIngredients` rejection with zero item loss.

use std::collections::{HashMap, HashSet};

use akai::modules::networks::gui::{ClickType, SlotTag};
use akai::modules::networks::items::{
    all_items, all_recipes, find_item, match_recipe, recipes_for_output, to_item_key,
};
use akai::modules::networks::types::{CraftType, ItemKey, StoredItemStack};
use akai::modules::networks::workbench_gui::{
    CLEAR_MATRIX_SLOT, CLOSE_SLOT, CRAFT_X1_SLOT, CRAFT_X64_SLOT, INFO_BADGE_SLOT, MATRIX_SLOTS,
    MockPlayerInventory, NEXT_RECIPE_PAGE_SLOT, OUTPUT_SLOT, PREV_RECIPE_PAGE_SLOT,
    PlayerInventoryAccess, RECIPE_SLOTS, STATUS_ARROW_SLOT, WorkbenchClickOutcome,
    WorkbenchSession, build_full_recipe_registry, handle_workbench_click,
    recipes_for_workbench, render_storage_upgrade_table_gui, render_workbench_gui,
    required_ingredients_for_recipe,
};

/// Admin/debug-only tools that are intentionally not survival-craftable.
const ADMIN_ONLY_ITEMS: &[&str] = &["NTW_DEBUG_STICK", "NTW_EXPANSION_INFO_TOOL"];

fn is_valid_minecraft_id(id: &str) -> bool {
    let Some(path) = id.strip_prefix("minecraft:") else {
        return false;
    };
    !path.is_empty()
        && path
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'/' | b'.' | b'-'))
}

fn custom_key(id: &str, zh: bool) -> ItemKey {
    let def = find_item(id).unwrap_or_else(|| panic!("unknown Networks item ID: {id}"));
    to_item_key(def, zh)
}

fn vanilla_key(id: &str) -> ItemKey {
    assert!(
        is_valid_minecraft_id(id),
        "expected valid minecraft:* ID, got {id}"
    );
    ItemKey::vanilla(id)
}

#[test]
fn test_all_159_items_recipe_and_vanilla_block_integrity() {
    let items = all_items();
    assert!(
        items.len() >= 159,
        "expected at least 159 registered Networks items, found {}",
        items.len()
    );

    let mut seen_ids: HashSet<&str> = HashSet::with_capacity(items.len());
    let admin_set: HashSet<&str> = ADMIN_ONLY_ITEMS.iter().copied().collect();

    // 1. Validate every item definition: unique IDs, valid minecraft:* item & block IDs,
    //    and survival recipe presence.
    for def in items {
        assert!(
            seen_ids.insert(def.id),
            "duplicate item ID in all_items(): {}",
            def.id
        );
        assert!(
            is_valid_minecraft_id(def.vanilla_item),
            "item {} has invalid vanilla_item '{}'",
            def.id,
            def.vanilla_item
        );
        if def.node_type.is_some() {
            assert!(
                is_valid_minecraft_id(def.vanilla_block),
                "placeable node {} ({:?}) has invalid vanilla_block '{}'",
                def.id,
                def.node_type,
                def.vanilla_block
            );
        }

        if !admin_set.contains(def.id) {
            let item_recipes = recipes_for_output(def.id);
            assert!(
                !item_recipes.is_empty(),
                "survival item {} has no registered recipe in all_recipes()",
                def.id
            );
        }
    }

    // 2. Validate every static recipe: valid output, positive count, non-empty matrix,
    //    and every ingredient exists in all_items() or is a valid minecraft:* item.
    let recipes = all_recipes();
    assert!(!recipes.is_empty(), "all_recipes() must not be empty");

    for recipe in recipes {
        assert!(
            find_item(recipe.output_id).is_some(),
            "recipe output '{}' does not exist in all_items()",
            recipe.output_id
        );
        assert!(
            recipe.output_amount > 0,
            "recipe for '{}' must have positive output_amount, got {}",
            recipe.output_id,
            recipe.output_amount
        );
        assert!(
            recipe.ingredients.iter().any(|ing| !ing.is_empty()),
            "recipe for '{}' has an empty 3x3 ingredient matrix",
            recipe.output_id
        );

        let mut grid: [Option<ItemKey>; 9] = Default::default();
        for (slot_idx, ing) in recipe.ingredients.iter().enumerate() {
            if ing.is_empty() {
                continue;
            }
            if ing.starts_with("minecraft:") {
                assert!(
                    is_valid_minecraft_id(ing),
                    "recipe for '{}' has malformed vanilla ingredient '{}'",
                    recipe.output_id,
                    ing
                );
                grid[slot_idx] = Some(ItemKey::vanilla(*ing));
            } else {
                let ing_def = find_item(ing).unwrap_or_else(|| {
                    panic!(
                        "recipe for '{}' references unknown custom ingredient '{}'",
                        recipe.output_id, ing
                    )
                });
                grid[slot_idx] = Some(to_item_key(ing_def, false));
            }
        }

        // Verify `match_recipe` recognizes the exact 3x3 matrix for this recipe's workbench.
        let matched = match_recipe(recipe.craft_type, &grid).unwrap_or_else(|| {
            panic!(
                "match_recipe failed to match registered recipe '{}' on {:?}",
                recipe.output_id, recipe.craft_type
            )
        });
        assert_eq!(
            matched.craft_type, recipe.craft_type,
            "matched craft_type mismatch for '{}'",
            recipe.output_id
        );
    }

    // 3. Fixed-point reachability check: every recipe in all_recipes() must be transitively
    //    craftable starting strictly from vanilla `minecraft:*` items (no cycles / dead ends).
    let mut reachable: HashSet<&str> = HashSet::new();
    loop {
        let mut progressed = false;
        for recipe in recipes {
            if reachable.contains(recipe.output_id) {
                continue;
            }
            let can_craft = recipe.ingredients.iter().all(|ing| {
                ing.is_empty() || ing.starts_with("minecraft:") || reachable.contains(*ing)
            });
            if can_craft {
                reachable.insert(recipe.output_id);
                progressed = true;
            }
        }
        if !progressed {
            break;
        }
    }

    let unreachable: Vec<&str> = recipes
        .iter()
        .map(|r| r.output_id)
        .filter(|oid| !reachable.contains(*oid))
        .collect();
    assert!(
        unreachable.is_empty(),
        "found recipes not reachable from vanilla items: {unreachable:?}"
    );

    // 4. Verify `build_full_recipe_registry` loads all Networks recipes cleanly in both languages.
    let reg_zh = build_full_recipe_registry(true);
    let reg_en = build_full_recipe_registry(false);
    let total_wb_zh = recipes_for_workbench(&reg_zh, CraftType::EnhancedCraftingTable).len()
        + recipes_for_workbench(&reg_zh, CraftType::ExpansionWorkbench).len()
        + recipes_for_workbench(&reg_zh, CraftType::QuantumWorkbench).len();
    let total_wb_en = recipes_for_workbench(&reg_en, CraftType::EnhancedCraftingTable).len()
        + recipes_for_workbench(&reg_en, CraftType::ExpansionWorkbench).len()
        + recipes_for_workbench(&reg_en, CraftType::QuantumWorkbench).len();
    assert_eq!(total_wb_zh, recipes.len());
    assert_eq!(total_wb_en, recipes.len());
}

#[test]
fn test_full_survival_tech_tree_from_vanilla_only() {
    let zh = true;
    let recipes = build_full_recipe_registry(zh);

    // Seed MockPlayerInventory strictly with vanilla Minecraft items.
    let mut inv = MockPlayerInventory::new()
        .with_item(vanilla_key("minecraft:cobblestone"), 3)
        .with_item(vanilla_key("minecraft:emerald"), 6)
        .with_item(vanilla_key("minecraft:glass"), 40)
        .with_item(vanilla_key("minecraft:copper_ingot"), 4)
        .with_item(vanilla_key("minecraft:nether_star"), 2)
        .with_item(vanilla_key("minecraft:hopper"), 2)
        .with_item(vanilla_key("minecraft:ender_chest"), 1)
        .with_item(vanilla_key("minecraft:piston"), 1)
        .with_item(vanilla_key("minecraft:crafting_table"), 1)
        .with_item(vanilla_key("minecraft:comparator"), 2)
        .with_item(vanilla_key("minecraft:oak_planks"), 8)
        .with_item(vanilla_key("minecraft:chest"), 1)
        // Extra vanilla progression supplies (verified untouched at the end).
        .with_item(vanilla_key("minecraft:iron_ingot"), 16)
        .with_item(vanilla_key("minecraft:gold_ingot"), 8)
        .with_item(vanilla_key("minecraft:netherite_scrap"), 4)
        .with_item(vanilla_key("minecraft:dispenser"), 2)
        .with_item(vanilla_key("minecraft:beacon"), 1)
        .with_item(vanilla_key("minecraft:repeater"), 4)
        .with_item(vanilla_key("minecraft:observer"), 2);

    // Sanity check: inventory starts with ONLY vanilla items (zero custom items).
    assert!(
        inv.items
            .keys()
            .all(|k| k.custom_item_id.is_none() && k.item_id.starts_with("minecraft:")),
        "initial inventory must contain only vanilla items"
    );

    // Helper: open a workbench of `craft_type`, load recipe for `item_id`, verify preview is
    // craftable, click CRAFT_X1_SLOT `times` times (or CRAFT_X64_SLOT when `batch` is true),
    // and assert exact `WorkbenchClickOutcome::Crafted`.
    let craft_step = |craft_type: CraftType,
                      item_id: &str,
                      expected_times: i32,
                      use_batch_64: bool,
                      inv: &mut MockPlayerInventory| {
        let recipe_id = format!("ne:{}", item_id.to_ascii_lowercase());
        let recipe = recipes
            .get_recipe(&recipe_id)
            .unwrap_or_else(|| panic!("missing recipe {recipe_id}"));
        assert_eq!(
            recipe.craft_type, craft_type,
            "unexpected craft_type for {item_id}"
        );

        let mut session = WorkbenchSession::new(None, craft_type, zh);
        session.load_recipe(recipe);

        let view = render_workbench_gui(&session, &recipes, inv);
        assert_eq!(view.rows, 6);
        assert_eq!(view.slot_count(), 54);
        let out_slot = view.slots[OUTPUT_SLOT]
            .as_ref()
            .expect("output preview slot must be populated");
        assert!(
            out_slot.glint,
            "recipe {item_id} should be ready to craft before clicking"
        );

        if use_batch_64 {
            let outcome = handle_workbench_click(
                &mut session,
                CRAFT_X64_SLOT,
                ClickType::Left,
                &recipes,
                inv,
            );
            assert_eq!(
                outcome,
                WorkbenchClickOutcome::Crafted {
                    output: StoredItemStack::new(
                        recipe.output.key.clone(),
                        recipe.output.amount * i64::from(expected_times),
                    ),
                    times: expected_times,
                },
                "batch craft mismatch for {item_id}"
            );
        } else {
            for i in 0..expected_times {
                let outcome = handle_workbench_click(
                    &mut session,
                    CRAFT_X1_SLOT,
                    ClickType::Left,
                    &recipes,
                    inv,
                );
                assert_eq!(
                    outcome,
                    WorkbenchClickOutcome::Crafted {
                        output: recipe.output.clone(),
                        times: 1,
                    },
                    "single craft #{i} mismatch for {item_id}"
                );
            }
        }
    };

    // ------------------------------------------------------------------------
    // Stage 1: EnhancedCraftingTable — Base Materials & Core Network Blocks
    // ------------------------------------------------------------------------

    // Step 1: 3× NTW_SYNTHETIC_EMERALD_SHARD (uses 3 cobblestone + 6 emerald -> +9 shards)
    craft_step(
        CraftType::EnhancedCraftingTable,
        "NTW_SYNTHETIC_EMERALD_SHARD",
        3,
        true,
        &mut inv,
    );
    assert_eq!(inv.count_item(&vanilla_key("minecraft:cobblestone")), 0);
    assert_eq!(inv.count_item(&vanilla_key("minecraft:emerald")), 0);
    assert_eq!(
        inv.count_item(&custom_key("NTW_SYNTHETIC_EMERALD_SHARD", zh)),
        9
    );

    // Step 2: 5× NTW_OPTIC_GLASS (uses 40 glass + 5 shards -> +40 optic glass, 4 shards left)
    craft_step(
        CraftType::EnhancedCraftingTable,
        "NTW_OPTIC_GLASS",
        5,
        true,
        &mut inv,
    );
    assert_eq!(inv.count_item(&vanilla_key("minecraft:glass")), 0);
    assert_eq!(
        inv.count_item(&custom_key("NTW_SYNTHETIC_EMERALD_SHARD", zh)),
        4
    );
    assert_eq!(inv.count_item(&custom_key("NTW_OPTIC_GLASS", zh)), 40);

    // Step 3: 2× NTW_OPTIC_CABLE (uses 12 optic glass + 4 copper_ingot + 2 shards -> +32 optic cable)
    craft_step(
        CraftType::EnhancedCraftingTable,
        "NTW_OPTIC_CABLE",
        2,
        true,
        &mut inv,
    );
    assert_eq!(inv.count_item(&vanilla_key("minecraft:copper_ingot")), 0);
    assert_eq!(
        inv.count_item(&custom_key("NTW_SYNTHETIC_EMERALD_SHARD", zh)),
        2
    );
    assert_eq!(inv.count_item(&custom_key("NTW_OPTIC_GLASS", zh)), 28);
    assert_eq!(inv.count_item(&custom_key("NTW_OPTIC_CABLE", zh)), 32);

    // Step 4: 1× NTW_OPTIC_STAR (uses 4 optic glass + 4 optic cable + 1 nether_star -> +1 optic star)
    craft_step(
        CraftType::EnhancedCraftingTable,
        "NTW_OPTIC_STAR",
        1,
        false,
        &mut inv,
    );
    assert_eq!(inv.count_item(&vanilla_key("minecraft:nether_star")), 1);
    assert_eq!(inv.count_item(&custom_key("NTW_OPTIC_GLASS", zh)), 24);
    assert_eq!(inv.count_item(&custom_key("NTW_OPTIC_CABLE", zh)), 28);
    assert_eq!(inv.count_item(&custom_key("NTW_OPTIC_STAR", zh)), 1);

    // Step 5: 2× NTW_BRIDGE (uses 8 optic glass + 8 optic cable + 2 hopper -> +16 bridges)
    craft_step(
        CraftType::EnhancedCraftingTable,
        "NTW_BRIDGE",
        2,
        true,
        &mut inv,
    );
    assert_eq!(inv.count_item(&vanilla_key("minecraft:hopper")), 0);
    assert_eq!(inv.count_item(&custom_key("NTW_OPTIC_GLASS", zh)), 16);
    assert_eq!(inv.count_item(&custom_key("NTW_OPTIC_CABLE", zh)), 20);
    assert_eq!(inv.count_item(&custom_key("NTW_BRIDGE", zh)), 16);

    // Step 6: 1× NTW_MONITOR (uses 4 bridge + 4 optic cable + 1 piston -> +1 monitor)
    craft_step(
        CraftType::EnhancedCraftingTable,
        "NTW_MONITOR",
        1,
        false,
        &mut inv,
    );
    assert_eq!(inv.count_item(&vanilla_key("minecraft:piston")), 0);
    assert_eq!(inv.count_item(&custom_key("NTW_BRIDGE", zh)), 12);
    assert_eq!(inv.count_item(&custom_key("NTW_OPTIC_CABLE", zh)), 16);
    assert_eq!(inv.count_item(&custom_key("NTW_MONITOR", zh)), 1);

    // Step 7: 1× NTW_CONTROLLER (uses 4 optic glass + 4 optic cable + 1 ender_chest -> +1 controller)
    craft_step(
        CraftType::EnhancedCraftingTable,
        "NTW_CONTROLLER",
        1,
        false,
        &mut inv,
    );
    assert_eq!(inv.count_item(&vanilla_key("minecraft:ender_chest")), 0);
    assert_eq!(inv.count_item(&custom_key("NTW_OPTIC_GLASS", zh)), 12);
    assert_eq!(inv.count_item(&custom_key("NTW_OPTIC_CABLE", zh)), 12);
    assert_eq!(inv.count_item(&custom_key("NTW_CONTROLLER", zh)), 1);

    // Step 8: 1× NTW_GRID (uses 4 bridge + 4 optic cable + 1 nether_star -> +1 grid)
    craft_step(
        CraftType::EnhancedCraftingTable,
        "NTW_GRID",
        1,
        false,
        &mut inv,
    );
    assert_eq!(inv.count_item(&vanilla_key("minecraft:nether_star")), 0);
    assert_eq!(inv.count_item(&custom_key("NTW_BRIDGE", zh)), 8);
    assert_eq!(inv.count_item(&custom_key("NTW_OPTIC_CABLE", zh)), 8);
    assert_eq!(inv.count_item(&custom_key("NTW_GRID", zh)), 1);

    // Step 9: 1× NTW_EXPANSION_WORKBENCH (uses 8 optic glass + 1 crafting_table -> +1 expansion workbench)
    craft_step(
        CraftType::EnhancedCraftingTable,
        "NTW_EXPANSION_WORKBENCH",
        1,
        false,
        &mut inv,
    );
    assert_eq!(inv.count_item(&vanilla_key("minecraft:crafting_table")), 0);
    assert_eq!(inv.count_item(&custom_key("NTW_OPTIC_GLASS", zh)), 4);
    assert_eq!(
        inv.count_item(&custom_key("NTW_EXPANSION_WORKBENCH", zh)),
        1
    );

    // Step 10: 1× NTW_QUANTUM_WORKBENCH (uses 4 optic glass + 2 comparator + 2 optic cable + 1 bridge)
    craft_step(
        CraftType::EnhancedCraftingTable,
        "NTW_QUANTUM_WORKBENCH",
        1,
        false,
        &mut inv,
    );
    assert_eq!(inv.count_item(&vanilla_key("minecraft:comparator")), 0);
    assert_eq!(inv.count_item(&custom_key("NTW_OPTIC_GLASS", zh)), 0);
    assert_eq!(inv.count_item(&custom_key("NTW_OPTIC_CABLE", zh)), 6);
    assert_eq!(inv.count_item(&custom_key("NTW_BRIDGE", zh)), 7);
    assert_eq!(inv.count_item(&custom_key("NTW_QUANTUM_WORKBENCH", zh)), 1);

    // ------------------------------------------------------------------------
    // Stage 2: QuantumWorkbench -> NTW_QUANTUM_STORAGE_0
    // ------------------------------------------------------------------------

    // Step 11: 1× NTW_QUANTUM_STORAGE_0 (uses 8 oak_planks + 1 chest -> +1 quantum storage 0)
    craft_step(
        CraftType::QuantumWorkbench,
        "NTW_QUANTUM_STORAGE_0",
        1,
        false,
        &mut inv,
    );
    assert_eq!(inv.count_item(&vanilla_key("minecraft:oak_planks")), 0);
    assert_eq!(inv.count_item(&vanilla_key("minecraft:chest")), 0);
    assert_eq!(inv.count_item(&custom_key("NTW_QUANTUM_STORAGE_0", zh)), 1);

    // ------------------------------------------------------------------------
    // Stage 3: ExpansionWorkbench -> NTW_EXPANSION_GRID_NEW_STYLE
    // ------------------------------------------------------------------------

    // Step 12: 1× NTW_EXPANSION_GRID_NEW_STYLE (uses 4 bridge + 4 optic cable + 1 grid -> +1 new-style grid)
    craft_step(
        CraftType::ExpansionWorkbench,
        "NTW_EXPANSION_GRID_NEW_STYLE",
        1,
        false,
        &mut inv,
    );
    assert_eq!(inv.count_item(&custom_key("NTW_GRID", zh)), 0);
    assert_eq!(inv.count_item(&custom_key("NTW_BRIDGE", zh)), 3);
    assert_eq!(inv.count_item(&custom_key("NTW_OPTIC_CABLE", zh)), 2);
    assert_eq!(
        inv.count_item(&custom_key("NTW_EXPANSION_GRID_NEW_STYLE", zh)),
        1
    );

    // Final milestone verification: all unlocked survival items & untouched reserve supplies.
    assert_eq!(inv.count_item(&custom_key("NTW_OPTIC_STAR", zh)), 1);
    assert_eq!(inv.count_item(&custom_key("NTW_MONITOR", zh)), 1);
    assert_eq!(inv.count_item(&custom_key("NTW_CONTROLLER", zh)), 1);
    assert_eq!(
        inv.count_item(&custom_key("NTW_EXPANSION_WORKBENCH", zh)),
        1
    );
    assert_eq!(inv.count_item(&custom_key("NTW_QUANTUM_WORKBENCH", zh)), 1);
    assert_eq!(inv.count_item(&custom_key("NTW_QUANTUM_STORAGE_0", zh)), 1);
    assert_eq!(
        inv.count_item(&custom_key("NTW_EXPANSION_GRID_NEW_STYLE", zh)),
        1
    );
    assert_eq!(inv.count_item(&vanilla_key("minecraft:iron_ingot")), 16);
    assert_eq!(inv.count_item(&vanilla_key("minecraft:gold_ingot")), 8);
    assert_eq!(inv.count_item(&vanilla_key("minecraft:netherite_scrap")), 4);
    assert_eq!(inv.count_item(&vanilla_key("minecraft:dispenser")), 2);
    assert_eq!(inv.count_item(&vanilla_key("minecraft:beacon")), 1);
    assert_eq!(inv.count_item(&vanilla_key("minecraft:repeater")), 4);
    assert_eq!(inv.count_item(&vanilla_key("minecraft:observer")), 2);
}

#[test]
fn test_workbench_gui_54_slots_autofill_pagination_and_batch64() {
    let recipes = build_full_recipe_registry(true);
    let mut inv = MockPlayerInventory::new();

    // ------------------------------------------------------------------------
    // 1. Verify strictly 54-slot (6-row) vanilla layout across all 4 workbenches
    // ------------------------------------------------------------------------
    for (craft_type, expected_zh, expected_en) in [
        (
            CraftType::EnhancedCraftingTable,
            "增强型工作台",
            "Enhanced Crafting Table",
        ),
        (
            CraftType::ExpansionWorkbench,
            "网络拓展工作台",
            "Expansion Workbench",
        ),
        (
            CraftType::QuantumWorkbench,
            "网络量子工作台",
            "Quantum Workbench",
        ),
    ] {
        let s_zh = WorkbenchSession::new(None, craft_type, true);
        let v_zh = render_workbench_gui(&s_zh, &recipes, &inv);
        assert_eq!(v_zh.rows, 6);
        assert_eq!(v_zh.slot_count(), 54);
        assert!(v_zh.title.contains(expected_zh));
        assert!(v_zh.slots.iter().all(Option::is_some));
        for (idx, slot) in v_zh.slots.iter().enumerate() {
            let item = slot.as_ref().unwrap();
            assert!(
                is_valid_minecraft_id(&item.material),
                "slot {idx} has invalid vanilla material '{}'",
                item.material
            );
        }

        // Verify semantic tags on control slots
        for (m_idx, &pos) in MATRIX_SLOTS.iter().enumerate() {
            assert_eq!(
                v_zh.slots[pos].as_ref().unwrap().tag,
                Some(SlotTag::CraftMatrix {
                    matrix_index: m_idx
                })
            );
        }
        assert_eq!(
            v_zh.slots[OUTPUT_SLOT].as_ref().unwrap().tag,
            Some(SlotTag::CraftOutput)
        );
        assert_eq!(
            v_zh.slots[CRAFT_X1_SLOT].as_ref().unwrap().tag,
            Some(SlotTag::CraftX1)
        );
        assert_eq!(
            v_zh.slots[CRAFT_X64_SLOT].as_ref().unwrap().tag,
            Some(SlotTag::CraftX64)
        );
        assert_eq!(
            v_zh.slots[CLEAR_MATRIX_SLOT].as_ref().unwrap().tag,
            Some(SlotTag::ClearCraftingGrid)
        );
        assert_eq!(
            v_zh.slots[PREV_RECIPE_PAGE_SLOT].as_ref().unwrap().tag,
            Some(SlotTag::PrevPage)
        );
        assert_eq!(
            v_zh.slots[NEXT_RECIPE_PAGE_SLOT].as_ref().unwrap().tag,
            Some(SlotTag::NextPage)
        );
        assert_eq!(
            v_zh.slots[CLOSE_SLOT].as_ref().unwrap().tag,
            Some(SlotTag::Close)
        );
        assert!(v_zh.slots[INFO_BADGE_SLOT].is_some());
        assert!(v_zh.slots[STATUS_ARROW_SLOT].is_some());

        let s_en = WorkbenchSession::new(None, craft_type, false);
        let v_en = render_workbench_gui(&s_en, &recipes, &inv);
        assert_eq!(v_en.slot_count(), 54);
        assert!(v_en.title.contains(expected_en));
    }

    let s_upgrade = WorkbenchSession::new(None, CraftType::ExpansionWorkbench, true);
    let v_upgrade = render_storage_upgrade_table_gui(&s_upgrade, &recipes, &inv);
    assert_eq!(v_upgrade.rows, 6);
    assert_eq!(v_upgrade.slot_count(), 54);
    assert!(v_upgrade.title.contains("存储单元升级台"));

    // ------------------------------------------------------------------------
    // 2. Full pagination across all ExpansionWorkbench recipes (>= 175 recipes)
    // ------------------------------------------------------------------------
    let exp_recipes = recipes_for_workbench(&recipes, CraftType::ExpansionWorkbench);
    assert!(
        exp_recipes.len() >= 175,
        "expected at least 175 ExpansionWorkbench recipes, found {}",
        exp_recipes.len()
    );
    let per_page = RECIPE_SLOTS.len();
    assert_eq!(per_page, 6);
    let total_pages = exp_recipes.len().div_ceil(per_page);
    assert!(total_pages >= 30);

    let mut session = WorkbenchSession::new(None, CraftType::ExpansionWorkbench, true);

    // Page 0: PrevPage is NoOp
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
    assert_eq!(session.recipe_page, 0);

    // Walk every single page from 0..total_pages and verify every recipe appears exactly once.
    let mut seen_recipe_ids: Vec<String> = Vec::with_capacity(exp_recipes.len());
    for expected_page in 0..total_pages {
        assert_eq!(session.recipe_page, expected_page);
        let view = render_workbench_gui(&session, &recipes, &inv);
        assert!(
            view.title
                .contains(&format!("({}/{})", expected_page + 1, total_pages)),
            "page title '{}' should show ({}/{})",
            view.title,
            expected_page + 1,
            total_pages
        );

        let expected_on_page = (exp_recipes.len() - expected_page * per_page).min(per_page);
        let mut found_on_page = 0usize;
        for &slot_pos in &RECIPE_SLOTS {
            if let Some(SlotTag::GuideEntry { item_id }) =
                view.slots[slot_pos].as_ref().and_then(|s| s.tag.as_ref())
            {
                seen_recipe_ids.push(item_id.clone());
                found_on_page += 1;
            }
        }
        assert_eq!(
            found_on_page, expected_on_page,
            "page {expected_page} recipe slot count mismatch"
        );

        if expected_page + 1 < total_pages {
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
        }
    }

    // Last page: NextPage is NoOp
    assert_eq!(
        handle_workbench_click(
            &mut session,
            NEXT_RECIPE_PAGE_SLOT,
            ClickType::Left,
            &recipes,
            &mut inv
        ),
        WorkbenchClickOutcome::NoOp
    );
    assert_eq!(seen_recipe_ids.len(), exp_recipes.len());
    let unique_seen: HashSet<&str> = seen_recipe_ids.iter().map(String::as_str).collect();
    assert_eq!(unique_seen.len(), exp_recipes.len());

    // PrevPage decrements cleanly from last page
    assert_eq!(
        handle_workbench_click(
            &mut session,
            PREV_RECIPE_PAGE_SLOT,
            ClickType::Left,
            &recipes,
            &mut inv
        ),
        WorkbenchClickOutcome::Redraw
    );
    assert_eq!(session.recipe_page, total_pages - 2);

    // ------------------------------------------------------------------------
    // 3. One-click auto-fill from RECIPE_SLOTS, right-click clear, Clear Matrix, Close
    // ------------------------------------------------------------------------
    let target_idx = session.recipe_page * per_page + 2;
    let expected_auto_recipe = exp_recipes[target_idx];
    assert_eq!(
        handle_workbench_click(
            &mut session,
            RECIPE_SLOTS[2],
            ClickType::Left,
            &recipes,
            &mut inv
        ),
        WorkbenchClickOutcome::Redraw
    );
    assert_eq!(session.matrix, expected_auto_recipe.inputs);

    // Verify rendered OUTPUT_SLOT previews the auto-filled recipe output
    let view_filled = render_workbench_gui(&session, &recipes, &inv);
    assert_eq!(
        view_filled.slots[OUTPUT_SLOT]
            .as_ref()
            .and_then(|s| s.item_key.as_ref()),
        Some(&expected_auto_recipe.output.key)
    );

    // Clear matrix -> empty matrix -> Craft x1 returns NoMatchingRecipe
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

    // Close slot returns WorkbenchClickOutcome::Close
    assert_eq!(
        handle_workbench_click(&mut session, CLOSE_SLOT, ClickType::Left, &recipes, &mut inv),
        WorkbenchClickOutcome::Close
    );

    // ------------------------------------------------------------------------
    // 4. Craft ×1, Craft ×64 (capped at 64 & partial), and atomic MissingIngredients
    // ------------------------------------------------------------------------
    let shard_recipe = recipes
        .get_recipe("ne:ntw_synthetic_emerald_shard")
        .expect("NTW_SYNTHETIC_EMERALD_SHARD recipe must exist");
    let shard_reqs = required_ingredients_for_recipe(shard_recipe);
    assert_eq!(shard_reqs.len(), 2);

    let mut craft_session = WorkbenchSession::new(None, CraftType::EnhancedCraftingTable, true);
    craft_session.load_recipe(shard_recipe);

    // Partial ingredients: 1 cobblestone + 1 emerald (needs 2 emerald -> missing 1 emerald)
    let mut partial_inv = MockPlayerInventory::new()
        .with_item(vanilla_key("minecraft:cobblestone"), 1)
        .with_item(vanilla_key("minecraft:emerald"), 1);
    let snapshot_before: HashMap<ItemKey, i64> = partial_inv.items.clone();

    let reject_x1 = handle_workbench_click(
        &mut craft_session,
        CRAFT_X1_SLOT,
        ClickType::Left,
        &recipes,
        &mut partial_inv,
    );
    assert_eq!(
        reject_x1,
        WorkbenchClickOutcome::MissingIngredients {
            missing: vec![(vanilla_key("minecraft:emerald"), 1)],
        }
    );
    // Zero item loss on rejection!
    assert_eq!(partial_inv.items, snapshot_before);

    let reject_x64 = handle_workbench_click(
        &mut craft_session,
        CRAFT_X64_SLOT,
        ClickType::Left,
        &recipes,
        &mut partial_inv,
    );
    assert_eq!(
        reject_x64,
        WorkbenchClickOutcome::MissingIngredients {
            missing: vec![(vanilla_key("minecraft:emerald"), 1)],
        }
    );
    assert_eq!(partial_inv.items, snapshot_before);

    // Seed enough ingredients for 70 crafts (70 cobblestone, 140 emerald)
    let mut batch_inv = MockPlayerInventory::new()
        .with_item(vanilla_key("minecraft:cobblestone"), 70)
        .with_item(vanilla_key("minecraft:emerald"), 140);

    // Craft ×1 via CRAFT_X1_SLOT -> 69 crafts left, +3 shards
    let res_x1 = handle_workbench_click(
        &mut craft_session,
        CRAFT_X1_SLOT,
        ClickType::Left,
        &recipes,
        &mut batch_inv,
    );
    assert_eq!(
        res_x1,
        WorkbenchClickOutcome::Crafted {
            output: StoredItemStack::new(shard_recipe.output.key.clone(), 3),
            times: 1,
        }
    );
    assert_eq!(batch_inv.count_item(&vanilla_key("minecraft:cobblestone")), 69);
    assert_eq!(batch_inv.count_item(&vanilla_key("minecraft:emerald")), 138);
    assert_eq!(batch_inv.count_item(&shard_recipe.output.key), 3);

    // Craft ×64 via CRAFT_X64_SLOT -> capped strictly at 64 crafts (+192 shards), leaving 5 crafts
    let res_x64_cap = handle_workbench_click(
        &mut craft_session,
        CRAFT_X64_SLOT,
        ClickType::Left,
        &recipes,
        &mut batch_inv,
    );
    assert_eq!(
        res_x64_cap,
        WorkbenchClickOutcome::Crafted {
            output: StoredItemStack::new(shard_recipe.output.key.clone(), 3 * 64),
            times: 64,
        }
    );
    assert_eq!(batch_inv.count_item(&vanilla_key("minecraft:cobblestone")), 5);
    assert_eq!(batch_inv.count_item(&vanilla_key("minecraft:emerald")), 10);
    assert_eq!(batch_inv.count_item(&shard_recipe.output.key), 3 * 65);

    // Shift+Left on OUTPUT_SLOT -> crafts remaining 5× (+15 shards), depleting ingredients cleanly
    let res_rem = handle_workbench_click(
        &mut craft_session,
        OUTPUT_SLOT,
        ClickType::ShiftLeft,
        &recipes,
        &mut batch_inv,
    );
    assert_eq!(
        res_rem,
        WorkbenchClickOutcome::Crafted {
            output: StoredItemStack::new(shard_recipe.output.key.clone(), 3 * 5),
            times: 5,
        }
    );
    assert_eq!(batch_inv.count_item(&vanilla_key("minecraft:cobblestone")), 0);
    assert_eq!(batch_inv.count_item(&vanilla_key("minecraft:emerald")), 0);
    assert_eq!(batch_inv.count_item(&shard_recipe.output.key), 3 * 70);

    // Now inventory has 0 ingredients -> MissingIngredients without losing crafted shards
    let res_empty = handle_workbench_click(
        &mut craft_session,
        CRAFT_X64_SLOT,
        ClickType::Left,
        &recipes,
        &mut batch_inv,
    );
    assert!(matches!(
        res_empty,
        WorkbenchClickOutcome::MissingIngredients { .. }
    ));
    assert_eq!(batch_inv.count_item(&shard_recipe.output.key), 3 * 70);
}
