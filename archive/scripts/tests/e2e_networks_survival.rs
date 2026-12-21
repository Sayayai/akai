
use std::collections::{HashMap, HashSet};

use akai::modules::networks::NetworksModule;
use akai::modules::networks::config::NetworksConfig;
use akai::modules::networks::gui::{ClickType, GuiKind, GuiSessionManager, SlotTag};
use akai::modules::networks::items::{
    all_items, all_recipes, find_item, match_recipe, recipes_for_output, to_item_key,
};
use akai::modules::networks::types::{BlockCoord, CraftType, ItemKey, StoredItemStack};
use mod_api::DataPackFilesEvent;
use akai::modules::networks::workbench_gui::{
    CLEAR_MATRIX_SLOT, CLOSE_SLOT, CRAFT_X1_SLOT, CRAFT_X64_SLOT, INFO_BADGE_SLOT, MATRIX_SLOTS,
    MockPlayerInventory, NEXT_RECIPE_PAGE_SLOT, OUTPUT_SLOT, PREV_RECIPE_PAGE_SLOT,
    PlayerInventoryAccess, RECIPE_SLOTS, STATUS_ARROW_SLOT, WorkbenchClickOutcome,
    WorkbenchSession, build_full_recipe_registry, handle_workbench_click,
    recipes_for_workbench, render_storage_upgrade_table_gui, render_workbench_gui,
    required_ingredients_for_recipe,
};

const ADMIN_ONLY_ITEMS: &[&str] = &["NTW_DEBUG_STICK"];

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

    let reg_zh = build_full_recipe_registry(true);
    let reg_en = build_full_recipe_registry(false);
    let total_wb_zh = recipes_for_workbench(&reg_zh, CraftType::EnhancedCraftingTable).len()
        + recipes_for_workbench(&reg_zh, CraftType::ExpansionWorkbench).len()
        + recipes_for_workbench(&reg_zh, CraftType::QuantumWorkbench).len()
        + recipes_for_workbench(&reg_zh, CraftType::CraftingTable)
            .iter()
            .filter(|r| r.id.starts_with("ne:"))
            .count();
    let total_wb_en = recipes_for_workbench(&reg_en, CraftType::EnhancedCraftingTable).len()
        + recipes_for_workbench(&reg_en, CraftType::ExpansionWorkbench).len()
        + recipes_for_workbench(&reg_en, CraftType::QuantumWorkbench).len()
        + recipes_for_workbench(&reg_en, CraftType::CraftingTable)
            .iter()
            .filter(|r| r.id.starts_with("ne:"))
            .count();
    assert_eq!(total_wb_zh, recipes.len());
    assert_eq!(total_wb_en, recipes.len());
}

#[test]
fn test_full_survival_tech_tree_from_vanilla_only() {
    let zh = true;
    let recipes = build_full_recipe_registry(zh);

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
        .with_item(vanilla_key("minecraft:iron_ingot"), 16)
        .with_item(vanilla_key("minecraft:gold_ingot"), 8)
        .with_item(vanilla_key("minecraft:netherite_scrap"), 4)
        .with_item(vanilla_key("minecraft:dispenser"), 2)
        .with_item(vanilla_key("minecraft:beacon"), 1)
        .with_item(vanilla_key("minecraft:repeater"), 4)
        .with_item(vanilla_key("minecraft:observer"), 2);

    assert!(
        inv.items
            .keys()
            .all(|k| k.custom_item_id.is_none() && k.item_id.starts_with("minecraft:")),
        "initial inventory must contain only vanilla items"
    );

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

    let view_filled = render_workbench_gui(&session, &recipes, &inv);
    assert_eq!(
        view_filled.slots[OUTPUT_SLOT]
            .as_ref()
            .and_then(|s| s.item_key.as_ref()),
        Some(&expected_auto_recipe.output.key)
    );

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

    assert_eq!(
        handle_workbench_click(&mut session, CLOSE_SLOT, ClickType::Left, &recipes, &mut inv),
        WorkbenchClickOutcome::Close
    );

    let shard_recipe = recipes
        .get_recipe("ne:ntw_synthetic_emerald_shard")
        .expect("NTW_SYNTHETIC_EMERALD_SHARD recipe must exist");
    let shard_reqs = required_ingredients_for_recipe(shard_recipe);
    assert_eq!(shard_reqs.len(), 2);

    let mut craft_session = WorkbenchSession::new(None, CraftType::EnhancedCraftingTable, true);
    craft_session.load_recipe(shard_recipe);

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

    let mut batch_inv = MockPlayerInventory::new()
        .with_item(vanilla_key("minecraft:cobblestone"), 70)
        .with_item(vanilla_key("minecraft:emerald"), 140);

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

#[test]
fn test_network_crafting_table_datapack_recipe_4_planks_5_emeralds() {
    let module = NetworksModule::new();
    let cfg = NetworksConfig::default();
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    let mut event = DataPackFilesEvent { files: &mut files };

    module.on_data_pack_files(&mut event, &cfg);

    let (_, bytes) = files
        .iter()
        .find(|(path, _)| path == "recipe/akai:network_crafting_table")
        .expect("expected datapack recipe 'recipe/akai:network_crafting_table' to be emitted");

    let json: serde_json::Value =
        serde_json::from_slice(bytes).expect("datapack recipe JSON must be valid");

    assert_eq!(json["type"], "minecraft:crafting_shaped");
    assert_eq!(
        json["pattern"],
        serde_json::json!(["EPE", "PEP", "EPE"])
    );
    assert_eq!(json["key"]["E"], "minecraft:emerald");
    assert_eq!(json["key"]["P"], "#minecraft:planks");
    assert_eq!(
        json["result"]["components"]["minecraft:custom_data"]["akai_network_item"],
        "NTW_CRAFTING_TABLE"
    );
}

#[test]
fn test_craft_every_single_survival_item_from_vanilla_in_topological_order() {
    let zh = true;
    let recipes = build_full_recipe_registry(zh);

    let expected_survival_items: HashSet<&str> = all_items()
        .iter()
        .map(|d| d.id)
        .filter(|id| *id != "NTW_DEBUG_STICK" && *id != "NTW_CRAFTING_TABLE")
        .collect();
    assert!(
        expected_survival_items.len() >= 316,
        "expected at least 316 survival-craftable items, found {}",
        expected_survival_items.len()
    );

    let mut recipe_by_output: HashMap<&str, &akai::modules::networks::items::NetworkRecipeDef> =
        HashMap::with_capacity(expected_survival_items.len());
    for rec in all_recipes() {
        if rec.output_id == "NTW_CRAFTING_TABLE" {
            continue;
        }
        assert!(
            matches!(
                rec.craft_type,
                CraftType::EnhancedCraftingTable
                    | CraftType::ExpansionWorkbench
                    | CraftType::QuantumWorkbench
            ),
            "unexpected workbench craft_type {:?} for {}",
            rec.craft_type,
            rec.output_id
        );
        recipe_by_output.entry(rec.output_id).or_insert(rec);
    }

    let missing_recipes: Vec<&str> = expected_survival_items
        .iter()
        .copied()
        .filter(|id| !recipe_by_output.contains_key(id))
        .collect();
    assert!(
        missing_recipes.is_empty(),
        "survival items missing workbench recipes: {missing_recipes:?}"
    );

    let mut topo_order: Vec<&akai::modules::networks::items::NetworkRecipeDef> =
        Vec::with_capacity(recipe_by_output.len());
    let mut resolved: HashSet<&str> = HashSet::with_capacity(recipe_by_output.len());
    let mut remaining: Vec<&akai::modules::networks::items::NetworkRecipeDef> =
        recipe_by_output.values().copied().collect();
    remaining.sort_by_key(|r| r.output_id);

    while !remaining.is_empty() {
        let mut next_remaining = Vec::new();
        let mut progressed = false;
        for rec in remaining {
            let deps_ready = rec.ingredients.iter().all(|ing| {
                ing.is_empty() || ing.starts_with("minecraft:") || resolved.contains(*ing)
            });
            if deps_ready {
                resolved.insert(rec.output_id);
                topo_order.push(rec);
                progressed = true;
            } else {
                next_remaining.push(rec);
            }
        }
        assert!(
            progressed,
            "cycle or unresolved dependency detected in survival recipes: {:?}",
            next_remaining.iter().map(|r| r.output_id).collect::<Vec<_>>()
        );
        remaining = next_remaining;
    }

    assert_eq!(topo_order.len(), expected_survival_items.len());

    let mut custom_demand: HashMap<&str, i64> = HashMap::new();
    let mut vanilla_demand: HashMap<&str, i64> = HashMap::new();
    let mut craft_counts: Vec<i64> = vec![0; topo_order.len()];

    for (idx, rec) in topo_order.iter().enumerate().rev() {
        let needed_units = custom_demand.get(rec.output_id).copied().unwrap_or(0).max(1);
        let out_per_craft = i64::from(rec.output_amount);
        let times = (needed_units + out_per_craft - 1) / out_per_craft;
        craft_counts[idx] = times;

        for ing in rec.ingredients {
            if ing.is_empty() {
                continue;
            }
            if ing.starts_with("minecraft:") {
                *vanilla_demand.entry(ing).or_insert(0) += times;
            } else {
                *custom_demand.entry(ing).or_insert(0) += times;
            }
        }
    }

    let mut inv = MockPlayerInventory::new();
    for (&vanilla_id, &amount) in &vanilla_demand {
        inv = inv.with_item(vanilla_key(vanilla_id), amount);
    }
    assert!(
        inv.items
            .keys()
            .all(|k| k.custom_item_id.is_none() && k.item_id.starts_with("minecraft:")),
        "initial inventory must contain strictly vanilla raw materials"
    );

    let mut wb_recipe_positions: HashMap<CraftType, HashMap<String, (usize, usize)>> =
        HashMap::new();
    for ct in [
        CraftType::EnhancedCraftingTable,
        CraftType::ExpansionWorkbench,
        CraftType::QuantumWorkbench,
    ] {
        let list = recipes_for_workbench(&recipes, ct);
        let mut map = HashMap::with_capacity(list.len());
        for (i, r) in list.iter().enumerate() {
            if let Some(cid) = r.output.key.custom_item_id.as_deref() {
                let page = i / RECIPE_SLOTS.len();
                let slot_offset = i % RECIPE_SLOTS.len();
                map.entry(cid.to_string()).or_insert((page, slot_offset));
            }
        }
        wb_recipe_positions.insert(ct, map);
    }

    let mut crafted_items: HashSet<&str> = HashSet::with_capacity(topo_order.len());
    for (idx, rec) in topo_order.iter().enumerate() {
        let total_times = craft_counts[idx];
        assert!(total_times >= 1);

        let (page, slot_offset) = wb_recipe_positions
            .get(&rec.craft_type)
            .and_then(|m| m.get(rec.output_id))
            .copied()
            .unwrap_or_else(|| {
                panic!(
                    "recipe for {} not found in {:?} workbench recipe strip",
                    rec.output_id, rec.craft_type
                )
            });

        let mut session = WorkbenchSession::new(None, rec.craft_type, zh);
        session.recipe_page = page;

        let select_outcome = handle_workbench_click(
            &mut session,
            RECIPE_SLOTS[slot_offset],
            ClickType::Left,
            &recipes,
            &mut inv,
        );
        assert_eq!(
            select_outcome,
            WorkbenchClickOutcome::Redraw,
            "failed to select {} from RECIPE_SLOTS[{}] on page {} of {:?}",
            rec.output_id,
            slot_offset,
            page,
            rec.craft_type
        );

        let first_craft = handle_workbench_click(
            &mut session,
            CRAFT_X1_SLOT,
            ClickType::Left,
            &recipes,
            &mut inv,
        );
        match first_craft {
            WorkbenchClickOutcome::Crafted { output, times } => {
                assert_eq!(times, 1, "expected times=1 for CRAFT_X1_SLOT on {}", rec.output_id);
                assert_eq!(
                    output.key.custom_item_id.as_deref(),
                    Some(rec.output_id),
                    "crafted item ID mismatch"
                );
                assert_eq!(output.amount, i64::from(rec.output_amount));
            }
            other => panic!(
                "failed to craft {} on {:?} via CRAFT_X1_SLOT: {:?}",
                rec.output_id, rec.craft_type, other
            ),
        }

        let mut rem = total_times - 1;
        while rem >= 64 {
            let batch = handle_workbench_click(
                &mut session,
                CRAFT_X64_SLOT,
                ClickType::Left,
                &recipes,
                &mut inv,
            );
            match batch {
                WorkbenchClickOutcome::Crafted { output, times } => {
                    assert_eq!(times, 64, "expected exact 64x batch craft for {}", rec.output_id);
                    assert_eq!(output.key.custom_item_id.as_deref(), Some(rec.output_id));
                }
                other => panic!(
                    "failed 64x intermediate craft for {}: {:?}",
                    rec.output_id, other
                ),
            }
            rem -= 64;
        }
        for _ in 0..rem {
            let extra = handle_workbench_click(
                &mut session,
                CRAFT_X1_SLOT,
                ClickType::Left,
                &recipes,
                &mut inv,
            );
            match extra {
                WorkbenchClickOutcome::Crafted { output, times } => {
                    assert_eq!(times, 1);
                    assert_eq!(output.key.custom_item_id.as_deref(), Some(rec.output_id));
                }
                other => panic!(
                    "failed extra 1x intermediate craft for {}: {:?}",
                    rec.output_id, other
                ),
            }
        }

        crafted_items.insert(rec.output_id);
    }

    let uncrafted: Vec<&str> = expected_survival_items
        .difference(&crafted_items)
        .copied()
        .collect();
    assert!(
        uncrafted.is_empty(),
        "uncrafted survival items remain: {uncrafted:?}"
    );
    assert_eq!(crafted_items.len(), expected_survival_items.len());

    for &vanilla_id in vanilla_demand.keys() {
        assert_eq!(
            inv.count_item(&vanilla_key(vanilla_id)),
            0,
            "unexpected leftover vanilla material {vanilla_id}"
        );
    }
}

#[test]
fn test_workbench_all_pages_and_stale_window_close_no_freeze() {
    let recipes = build_full_recipe_registry(true);
    let mut inv = MockPlayerInventory::new();

    for craft_type in [
        CraftType::EnhancedCraftingTable,
        CraftType::ExpansionWorkbench,
        CraftType::QuantumWorkbench,
    ] {
        let wb_recipes = recipes_for_workbench(&recipes, craft_type);
        assert!(
            !wb_recipes.is_empty(),
            "{:?} must have at least one registered recipe",
            craft_type
        );
        let per_page = RECIPE_SLOTS.len();
        let total_pages = wb_recipes.len().div_ceil(per_page);
        let mut session = WorkbenchSession::new(None, craft_type, true);

        for page in 0..total_pages {
            assert_eq!(session.recipe_page, page);
            let view = render_workbench_gui(&session, &recipes, &inv);
            assert_eq!(view.rows, 6);
            assert_eq!(view.slot_count(), 54);
            assert!(
                view.title
                    .contains(&format!("({}/{})", page + 1, total_pages)),
                "{:?} title '{}' missing page indicator ({}/{})",
                craft_type,
                view.title,
                page + 1,
                total_pages
            );

            for (offset, &slot_pos) in RECIPE_SLOTS.iter().enumerate() {
                let recipe_idx = page * per_page + offset;
                let outcome = handle_workbench_click(
                    &mut session,
                    slot_pos,
                    ClickType::Left,
                    &recipes,
                    &mut inv,
                );
                if let Some(expected_recipe) = wb_recipes.get(recipe_idx) {
                    assert_eq!(
                        outcome,
                        WorkbenchClickOutcome::Redraw,
                        "{:?} page {} slot {} should auto-fill recipe {}",
                        craft_type,
                        page + 1,
                        offset,
                        expected_recipe.id
                    );
                    assert_eq!(session.matrix, expected_recipe.inputs);
                    let preview = render_workbench_gui(&session, &recipes, &inv);
                    assert_eq!(
                        preview.slots[OUTPUT_SLOT]
                            .as_ref()
                            .and_then(|s| s.item_key.as_ref()),
                        Some(&expected_recipe.output.key),
                        "{:?} OUTPUT_SLOT preview mismatch for {}",
                        craft_type,
                        expected_recipe.id
                    );
                } else {
                    assert_eq!(
                        outcome,
                        WorkbenchClickOutcome::NoOp,
                        "{:?} trailing empty recipe slot {} on last page must be NoOp",
                        craft_type,
                        offset
                    );
                }
            }

            if page + 1 < total_pages {
                assert_eq!(
                    handle_workbench_click(
                        &mut session,
                        NEXT_RECIPE_PAGE_SLOT,
                        ClickType::Left,
                        &recipes,
                        &mut inv,
                    ),
                    WorkbenchClickOutcome::Redraw
                );
                assert_eq!(session.recipe_page, page + 1);
            } else {
                assert_eq!(
                    handle_workbench_click(
                        &mut session,
                        NEXT_RECIPE_PAGE_SLOT,
                        ClickType::Left,
                        &recipes,
                        &mut inv,
                    ),
                    WorkbenchClickOutcome::NoOp
                );
                assert_eq!(session.recipe_page, total_pages - 1);
            }
        }

        for expected_page in (0..total_pages.saturating_sub(1)).rev() {
            assert_eq!(
                handle_workbench_click(
                    &mut session,
                    PREV_RECIPE_PAGE_SLOT,
                    ClickType::Left,
                    &recipes,
                    &mut inv,
                ),
                WorkbenchClickOutcome::Redraw
            );
            assert_eq!(session.recipe_page, expected_page);
            let view = render_workbench_gui(&session, &recipes, &inv);
            assert!(
                view.title
                    .contains(&format!("({}/{})", expected_page + 1, total_pages)),
                "{:?} backward title '{}' missing ({}/{})",
                craft_type,
                view.title,
                expected_page + 1,
                total_pages
            );
        }

        assert_eq!(session.recipe_page, 0);
        assert_eq!(
            handle_workbench_click(
                &mut session,
                PREV_RECIPE_PAGE_SLOT,
                ClickType::Left,
                &recipes,
                &mut inv,
            ),
            WorkbenchClickOutcome::NoOp
        );
        assert_eq!(session.recipe_page, 0);
    }

    let mut gui_mgr = GuiSessionManager::new();
    let player_uuid: u128 = 0x5A7A_0001;
    let coord = BlockCoord::new("minecraft:overworld", 10, 64, -20);

    gui_mgr.open_session(player_uuid, GuiKind::QuantumStorage { coord: coord.clone() });
    gui_mgr.set_session_window(player_uuid, 1);
    assert_eq!(gui_mgr.session_window(player_uuid), Some(1));

    gui_mgr.open_session(player_uuid, GuiKind::QuantumStorage { coord: coord.clone() });
    gui_mgr.set_session_window(player_uuid, 2);
    assert_eq!(gui_mgr.session_window(player_uuid), Some(2));

    assert!(
        gui_mgr.close_session_if_window(player_uuid, 1).is_none(),
        "stale MenuClosedEvent for window 1 must be ignored"
    );
    assert!(
        gui_mgr.get_session(player_uuid).is_some(),
        "active session for window 2 must remain open"
    );
    assert_eq!(gui_mgr.session_window(player_uuid), Some(2));

    for next_win in 3..=5 {
        gui_mgr.open_session(player_uuid, GuiKind::QuantumStorage { coord: coord.clone() });
        gui_mgr.set_session_window(player_uuid, next_win);
        for stale_win in 1..next_win {
            assert!(
                gui_mgr.close_session_if_window(player_uuid, stale_win).is_none(),
                "stale close for window {stale_win} must not evict window {next_win}"
            );
            assert_eq!(gui_mgr.session_window(player_uuid), Some(next_win));
        }
    }

    let closed = gui_mgr
        .close_session_if_window(player_uuid, 5)
        .expect("matching window 5 close must evict the session");
    assert_eq!(closed.window, Some(5));
    assert!(gui_mgr.get_session(player_uuid).is_none());
    assert_eq!(gui_mgr.active_session_count(), 0);
}
