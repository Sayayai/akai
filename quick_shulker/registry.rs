use mod_api::{Host, ItemStack};

use crate::config::QuickShulkerConfig;

pub const ALL_SHULKER_BOX_IDS: &[&str] = &[
    "minecraft:shulker_box",
    "minecraft:white_shulker_box",
    "minecraft:orange_shulker_box",
    "minecraft:magenta_shulker_box",
    "minecraft:light_blue_shulker_box",
    "minecraft:yellow_shulker_box",
    "minecraft:lime_shulker_box",
    "minecraft:pink_shulker_box",
    "minecraft:gray_shulker_box",
    "minecraft:light_gray_shulker_box",
    "minecraft:cyan_shulker_box",
    "minecraft:purple_shulker_box",
    "minecraft:blue_shulker_box",
    "minecraft:brown_shulker_box",
    "minecraft:green_shulker_box",
    "minecraft:red_shulker_box",
    "minecraft:black_shulker_box",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QuickTarget {
    ShulkerBox {
        title_key: &'static str,
    },
    EnderChest {
        title_key: &'static str,
    },
    Station {
        menu_id: &'static str,
        keep_ids: &'static [&'static str],
        input_slots: usize,
        is_anvil: bool,
    },
}

pub fn is_shulker_box_id(item_id: &str) -> bool {
    let trimmed = item_id.trim();
    let suffix = match trimmed.split_once(':') {
        Some((ns, path)) if ns.eq_ignore_ascii_case("minecraft") => path,
        Some(_) => return false,
        None => trimmed,
    };
    if suffix.len() < "shulker_box".len()
        || !suffix.as_bytes()[suffix.len() - "shulker_box".len()..].eq_ignore_ascii_case(b"shulker_box")
    {
        return false;
    }
    ALL_SHULKER_BOX_IDS
        .iter()
        .any(|&known| known["minecraft:".len()..].eq_ignore_ascii_case(suffix))
}

pub fn has_unopened_loot_table(stack: &ItemStack) -> bool {
    let Some(comps) = stack.components() else {
        return false;
    };
    let nbt = comps.as_nbt();
    if nbt.contains_key(&"minecraft:container_loot".into()) {
        return true;
    }
    if let Some(mod_api::Tag::Compound(be)) = nbt.get(&"minecraft:block_entity_data".into()) {
        return be.contains_key(&"LootTable".into());
    }
    false
}

pub fn degraded_anvil_id(item_id: &str) -> Option<Option<&'static str>> {
    match item_id {
        "minecraft:anvil" => Some(Some("minecraft:chipped_anvil")),
        "minecraft:chipped_anvil" => Some(Some("minecraft:damaged_anvil")),
        "minecraft:damaged_anvil" => Some(None),
        _ => None,
    }
}

pub fn classify_item(
    host: &dyn Host,
    stack: &ItemStack,
    cfg: &QuickShulkerConfig,
) -> Option<QuickTarget> {
    if !cfg.enabled {
        return None;
    }
    let item_id = stack.item().id(host);
    classify_item_id(&item_id, stack, cfg)
}

pub fn classify_item_id(
    item_id: &str,
    stack: &ItemStack,
    cfg: &QuickShulkerConfig,
) -> Option<QuickTarget> {
    if !cfg.enabled {
        return None;
    }

    if is_shulker_box_id(item_id) {
        if !cfg.shulker_box || stack.count() != 1 || has_unopened_loot_table(stack) {
            return None;
        }
        return Some(QuickTarget::ShulkerBox {
            title_key: "container.shulkerBox",
        });
    }

    match item_id {
        "minecraft:ender_chest" if cfg.ender_chest => Some(QuickTarget::EnderChest {
            title_key: "container.enderchest",
        }),
        "minecraft:crafting_table" if cfg.crafting_table => Some(QuickTarget::Station {
            menu_id: "minecraft:crafting",
            keep_ids: &["minecraft:crafting_table"],
            input_slots: 9,
            is_anvil: false,
        }),
        "minecraft:stonecutter" if cfg.stonecutter => Some(QuickTarget::Station {
            menu_id: "minecraft:stonecutter",
            keep_ids: &["minecraft:stonecutter"],
            input_slots: 1,
            is_anvil: false,
        }),
        "minecraft:grindstone" if cfg.grindstone => Some(QuickTarget::Station {
            menu_id: "minecraft:grindstone",
            keep_ids: &["minecraft:grindstone"],
            input_slots: 2,
            is_anvil: false,
        }),
        "minecraft:smithing_table" if cfg.smithing_table => Some(QuickTarget::Station {
            menu_id: "minecraft:smithing",
            keep_ids: &["minecraft:smithing_table"],
            input_slots: 3,
            is_anvil: false,
        }),
        "minecraft:cartography_table" if cfg.cartography_table => Some(QuickTarget::Station {
            menu_id: "minecraft:cartography_table",
            keep_ids: &["minecraft:cartography_table"],
            input_slots: 2,
            is_anvil: false,
        }),
        "minecraft:loom" if cfg.loom => Some(QuickTarget::Station {
            menu_id: "minecraft:loom",
            keep_ids: &["minecraft:loom"],
            input_slots: 3,
            is_anvil: false,
        }),
        "minecraft:anvil" | "minecraft:chipped_anvil" | "minecraft:damaged_anvil" if cfg.anvil && stack.count() == 1 => {
            Some(QuickTarget::Station {
                menu_id: "minecraft:anvil",
                keep_ids: &[
                    "minecraft:anvil",
                    "minecraft:chipped_anvil",
                    "minecraft:damaged_anvil",
                ],
                input_slots: 2,
                is_anvil: true,
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::prelude::ItemsHost;
    use mod_api::{Identifier, testing::FakeHost};

    fn resolve_test_items(host: &mut FakeHost, extra: &[&str]) {
        let mut ids: Vec<Identifier> = ALL_SHULKER_BOX_IDS
            .iter()
            .chain(extra.iter())
            .map(|s| Identifier::parse(s).unwrap())
            .collect();
        ids.sort_by(|a, b| a.to_string().cmp(&b.to_string()));
        ids.dedup();
        let keys = host.registries.resolve_items(ids);
        let _ = keys;
    }

    fn test_host_item(host: &FakeHost, id: &str, count: u32) -> ItemStack {
        let key = host.item_key(&Identifier::parse(id).unwrap()).unwrap();
        ItemStack::new(key, count).unwrap()
    }

    #[test]
    fn shulker_colors_and_workstations_classify_correctly() {
        let mut host = FakeHost::new();
        resolve_test_items(
            &mut host,
            &[
                "minecraft:ender_chest",
                "minecraft:crafting_table",
                "minecraft:stonecutter",
                "minecraft:grindstone",
                "minecraft:smithing_table",
                "minecraft:cartography_table",
                "minecraft:loom",
                "minecraft:anvil",
                "minecraft:chipped_anvil",
                "minecraft:damaged_anvil",
            ],
        );
        let cfg = QuickShulkerConfig::default();

        for &id in ALL_SHULKER_BOX_IDS {
            let stack = test_host_item(&host, id, 1);
            assert!(matches!(
                classify_item(&host, &stack, &cfg),
                Some(QuickTarget::ShulkerBox { .. })
            ));
            // Stacked shulkers are rejected.
            let stacked = test_host_item(&host, id, 2);
            assert!(classify_item(&host, &stacked, &cfg).is_none());
        }

        let ec = test_host_item(&host, "minecraft:ender_chest", 1);
        assert!(matches!(
            classify_item(&host, &ec, &cfg),
            Some(QuickTarget::EnderChest { .. })
        ));

        for (id, expected_menu) in [
            ("minecraft:crafting_table", "minecraft:crafting"),
            ("minecraft:stonecutter", "minecraft:stonecutter"),
            ("minecraft:grindstone", "minecraft:grindstone"),
            ("minecraft:smithing_table", "minecraft:smithing"),
            ("minecraft:cartography_table", "minecraft:cartography_table"),
            ("minecraft:loom", "minecraft:loom"),
            ("minecraft:anvil", "minecraft:anvil"),
            ("minecraft:chipped_anvil", "minecraft:anvil"),
            ("minecraft:damaged_anvil", "minecraft:anvil"),
        ] {
            let st = test_host_item(&host, id, 1);
            match classify_item(&host, &st, &cfg) {
                Some(QuickTarget::Station { menu_id, .. }) => assert_eq!(menu_id, expected_menu),
                other => panic!("expected Station({expected_menu}) for {id}, got {other:?}"),
            }
        }
    }

    #[test]
    fn virtual_gui_portable_containers_are_excluded_and_loot_table_shulkers_blocked() {
        let mut host = FakeHost::new();
        let excluded = [
            "minecraft:chest",
            "minecraft:trapped_chest",
            "minecraft:barrel",
            "minecraft:hopper",
            "minecraft:dropper",
            "minecraft:dispenser",
            "minecraft:furnace",
            "minecraft:smoker",
            "minecraft:blast_furnace",
            "minecraft:brewing_stand",
            "minecraft:crafter",
        ];
        resolve_test_items(&mut host, &excluded);
        let cfg = QuickShulkerConfig::default();

        for &id in &excluded {
            let stack = test_host_item(&host, id, 1);
            assert!(
                classify_item(&host, &stack, &cfg).is_none(),
                "expected {id} to be excluded from QuickShulker"
            );
        }

        // Unopened loot-table shulker box must be blocked.
        let mut loot_shulker = test_host_item(&host, "minecraft:shulker_box", 1);
        let mut nbt = mod_api::Compound::new();
        nbt.insert(
            "minecraft:container_loot".into(),
            mod_api::Tag::Compound(mod_api::Compound::new()),
        );
        loot_shulker.set_components(nbt).unwrap();
        assert!(classify_item(&host, &loot_shulker, &cfg).is_none());
    }

    #[test]
    fn anvil_degradation_sequence() {
        assert_eq!(
            degraded_anvil_id("minecraft:anvil"),
            Some(Some("minecraft:chipped_anvil"))
        );
        assert_eq!(
            degraded_anvil_id("minecraft:chipped_anvil"),
            Some(Some("minecraft:damaged_anvil"))
        );
        assert_eq!(degraded_anvil_id("minecraft:damaged_anvil"), Some(None));
        assert_eq!(degraded_anvil_id("minecraft:stone"), None);
    }

    #[test]
    fn shulker_id_normalizes_namespace_and_case() {
        assert!(is_shulker_box_id("minecraft:shulker_box"));
        assert!(is_shulker_box_id("shulker_box"));
        assert!(is_shulker_box_id("RED_SHULKER_BOX"));
        assert!(is_shulker_box_id("Minecraft:Blue_Shulker_Box"));
        assert!(!is_shulker_box_id("modid:red_shulker_box"));
        assert!(!is_shulker_box_id("minecraft:chest"));
    }
}
