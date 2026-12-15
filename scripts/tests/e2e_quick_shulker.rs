//! Module E2E: QuickShulker (17 colors, Ender Chest, 7 workstations, 11 excluded blocks,
//! NBT bundling overflow, inventory & container right-click deferred queue, anti-nesting).

use akai::config::QuickShulkerConfig;
use akai::modules::quick_shulker::bundling::{
    PendingContainerActionKind, PendingContainerQueue, bundle_into_shulker,
    handle_container_click_with_perm,
};
use akai::modules::quick_shulker::container_nbt::{read_container_slots, write_container_slots};
use akai::modules::quick_shulker::menu_engine::MenuManager;
use akai::modules::quick_shulker::registry::{
    QuickTarget, classify_item_id, degraded_anvil_id, is_shulker_box_id,
};
use mod_api::prelude::ItemsHost;
use mod_api::{ContainerClickEvent, Flow, Identifier, ItemStack, testing::FakeHost};

fn setup_host() -> FakeHost {
    let mut host = FakeHost::new();
    let _ = host.registries.resolve_items([
        Identifier::parse("minecraft:stone").unwrap(),
        Identifier::parse("minecraft:cobblestone").unwrap(),
        Identifier::parse("minecraft:diamond").unwrap(),
        Identifier::parse("minecraft:shulker_box").unwrap(),
        Identifier::parse("minecraft:cyan_shulker_box").unwrap(),
        Identifier::parse("minecraft:ender_chest").unwrap(),
        Identifier::parse("minecraft:crafting_table").unwrap(),
        Identifier::parse("minecraft:furnace").unwrap(),
    ]);
    host
}

#[test]
fn registry_whitelist_sub_toggles_and_excluded_blocks() {
    let host = setup_host();
    let stone_key = host.item_key(&Identifier::parse("minecraft:stone").unwrap()).unwrap();
    let cfg = QuickShulkerConfig::default();
    let single = ItemStack::new(stone_key, 1).unwrap();

    for id in [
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
    ] {
        assert!(is_shulker_box_id(id));
        assert_eq!(
            classify_item_id(id, &single, &cfg),
            Some(QuickTarget::ShulkerBox {
                title_key: "container.shulkerBox"
            })
        );
    }

    assert_eq!(
        classify_item_id("minecraft:ender_chest", &single, &cfg),
        Some(QuickTarget::EnderChest {
            title_key: "container.enderchest"
        })
    );

    // Individual sub-toggles isolate cleanly
    let mut only_shulker = QuickShulkerConfig::default();
    only_shulker.ender_chest = false;
    only_shulker.crafting_table = false;
    only_shulker.anvil = false;
    assert!(classify_item_id("minecraft:shulker_box", &single, &only_shulker).is_some());
    assert!(classify_item_id("minecraft:ender_chest", &single, &only_shulker).is_none());
    assert!(classify_item_id("minecraft:crafting_table", &single, &only_shulker).is_none());
    assert!(classify_item_id("minecraft:anvil", &single, &only_shulker).is_none());

    // All 7 native workstation blocks + 3 anvil states
    for station in [
        "minecraft:crafting_table",
        "minecraft:stonecutter",
        "minecraft:grindstone",
        "minecraft:cartography_table",
        "minecraft:loom",
        "minecraft:smithing_table",
        "minecraft:anvil",
        "minecraft:chipped_anvil",
        "minecraft:damaged_anvil",
    ] {
        assert!(matches!(
            classify_item_id(station, &single, &cfg),
            Some(QuickTarget::Station { .. })
        ));
    }

    // All 11 excluded blocks must NOT open
    for removed in [
        "minecraft:furnace",
        "minecraft:smoker",
        "minecraft:blast_furnace",
        "minecraft:brewing_stand",
        "minecraft:crafter",
        "minecraft:hopper",
        "minecraft:chest",
        "minecraft:trapped_chest",
        "minecraft:barrel",
        "minecraft:dropper",
        "minecraft:dispenser",
    ] {
        assert!(classify_item_id(removed, &single, &cfg).is_none());
    }

    assert_eq!(degraded_anvil_id("minecraft:anvil"), Some(Some("minecraft:chipped_anvil")));
    assert_eq!(degraded_anvil_id("minecraft:chipped_anvil"), Some(Some("minecraft:damaged_anvil")));
    assert_eq!(degraded_anvil_id("minecraft:damaged_anvil"), Some(None));
}

#[test]
fn bundling_overflow_and_inventory_and_container_right_click_queue() {
    let mut host = setup_host();
    let shulker_key = host.item_key(&Identifier::parse("minecraft:cyan_shulker_box").unwrap()).unwrap();
    let cobble_key = host.item_key(&Identifier::parse("minecraft:cobblestone").unwrap()).unwrap();
    let diamond_key = host.item_key(&Identifier::parse("minecraft:diamond").unwrap()).unwrap();

    // 1. Bundling overflow conservation across 27 slots
    let mut shulker = ItemStack::new(shulker_key, 1).unwrap();
    let mut full_slots: Vec<Option<ItemStack>> = (0..27)
        .map(|i| Some(ItemStack::new(cobble_key, if i == 26 { 60 } else { 64 }).unwrap()))
        .collect();
    write_container_slots(&mut shulker, &host, &full_slots, 27).unwrap();

    let (changed, rem) = bundle_into_shulker(&mut shulker, &ItemStack::new(cobble_key, 10).unwrap(), &host);
    assert!(changed);
    assert_eq!(rem.as_ref().map(|s| s.count()), Some(6));
    assert_eq!(read_container_slots(&shulker, &host, 27)[26].as_ref().map(|s| s.count()), Some(64));

    full_slots[26] = Some(ItemStack::new(cobble_key, 64).unwrap());
    write_container_slots(&mut shulker, &host, &full_slots, 27).unwrap();
    let (changed2, rem2) = bundle_into_shulker(&mut shulker, &ItemStack::new(diamond_key, 3).unwrap(), &host);
    assert!(!changed2);
    assert_eq!(rem2.as_ref().map(|s| s.count()), Some(3));

    // 2. Inventory (window 0) & Container (window != 0) right-click deferred queue
    let player_uuid = 0x5555_6666u128;
    host.join(player_uuid, 10);
    let cfg = QuickShulkerConfig::default();
    let menus = MenuManager::default();
    let queue = PendingContainerQueue::default();

    // Right-click shulker in player inventory (window 0, empty cursor)
    let mut ev_inv = ContainerClickEvent {
        player: player_uuid,
        window: 0,
        slot: 36,
        button: 1,
        mode: 0,
        carried: None,
        clicked: Some(&shulker),
        cancelled: false,
    };
    assert_eq!(handle_container_click_with_perm(&mut host, &mut ev_inv, &cfg, &menus, &queue, true), Flow::Cancel);
    assert!(ev_inv.cancelled);
    let drained = queue.drain();
    assert_eq!(drained.len(), 1);
    assert_eq!(drained[0].window, 0);
    assert_eq!(drained[0].slot, 36);
    assert_eq!(drained[0].kind, PendingContainerActionKind::Open);

    // Right-click shulker inside open chest (window 2, empty cursor)
    let mut ev_chest = ContainerClickEvent {
        player: player_uuid,
        window: 2,
        slot: 13,
        button: 1,
        mode: 0,
        carried: None,
        clicked: Some(&shulker),
        cancelled: false,
    };
    assert_eq!(handle_container_click_with_perm(&mut host, &mut ev_chest, &cfg, &menus, &queue, true), Flow::Cancel);
    let drained2 = queue.drain();
    assert_eq!(drained2[0].window, 2);
    assert_eq!(drained2[0].slot, 13);
    assert_eq!(drained2[0].kind, PendingContainerActionKind::Open);

    // Right-click shulker inside chest with diamonds on cursor -> Bundle queued
    let diamonds = ItemStack::new(diamond_key, 5).unwrap();
    let mut ev_bundle = ContainerClickEvent {
        player: player_uuid,
        window: 2,
        slot: 13,
        button: 1,
        mode: 0,
        carried: Some(&diamonds),
        clicked: Some(&shulker),
        cancelled: false,
    };
    assert_eq!(handle_container_click_with_perm(&mut host, &mut ev_bundle, &cfg, &menus, &queue, true), Flow::Cancel);
    assert_eq!(queue.drain()[0].kind, PendingContainerActionKind::Bundle);

    // Anti-nesting: shulker on cursor clicking shulker is ignored
    let mut ev_nest = ContainerClickEvent {
        player: player_uuid,
        window: 2,
        slot: 13,
        button: 1,
        mode: 0,
        carried: Some(&shulker),
        clicked: Some(&shulker),
        cancelled: false,
    };
    assert_eq!(handle_container_click_with_perm(&mut host, &mut ev_nest, &cfg, &menus, &queue, true), Flow::Continue);
    assert!(queue.is_empty());

    // Permission denied or disabled module passes through cleanly
    let mut ev_noperm = ContainerClickEvent {
        player: player_uuid,
        window: 0,
        slot: 36,
        button: 1,
        mode: 0,
        carried: None,
        clicked: Some(&shulker),
        cancelled: false,
    };
    assert_eq!(handle_container_click_with_perm(&mut host, &mut ev_noperm, &cfg, &menus, &queue, false), Flow::Continue);

    let mut disabled = cfg.clone();
    disabled.enabled = false;
    assert_eq!(handle_container_click_with_perm(&mut host, &mut ev_noperm, &disabled, &menus, &queue, true), Flow::Continue);
}

#[test]
fn quickshulkermore_protocol_channels_and_wire_roundtrip() {
    use akai::modules::quick_shulker::protocol::{
        ALL_QUICKSHULKER_CHANNELS, CHANNEL_CONTAINER_POLICY, CHANNEL_CONTAINER_POLICY_V3,
        CHANNEL_OPEN_CONTAINER_SHULKER, CHANNEL_OPEN_INV, CHANNEL_OPEN_SHULKER,
        decode_open_container_shulker, decode_open_shulker, encode_container_policy,
        encode_container_policy_v3,
    };

    assert!(ALL_QUICKSHULKER_CHANNELS.contains(&CHANNEL_OPEN_SHULKER));
    assert!(ALL_QUICKSHULKER_CHANNELS.contains(&CHANNEL_OPEN_CONTAINER_SHULKER));
    assert!(ALL_QUICKSHULKER_CHANNELS.contains(&CHANNEL_CONTAINER_POLICY));
    assert!(ALL_QUICKSHULKER_CHANNELS.contains(&CHANNEL_CONTAINER_POLICY_V3));
    assert!(ALL_QUICKSHULKER_CHANNELS.contains(&CHANNEL_OPEN_INV));

    assert_eq!(decode_open_shulker(&40i32.to_be_bytes()).unwrap(), 40);
    let mut payload = Vec::new();
    payload.extend_from_slice(&3i32.to_be_bytes());
    payload.extend_from_slice(&14i32.to_be_bytes());
    assert_eq!(decode_open_container_shulker(&payload).unwrap(), (3, 14));
    assert_eq!(encode_container_policy(false, false), vec![0, 0]);
    assert_eq!(
        encode_container_policy_v3(false, false, 0, 0),
        vec![0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
    );
}
