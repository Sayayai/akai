//! Disk-backed & multi-module integration tests for `akai`.
//!
//! Exercises real on-disk `akai.toml` hot-reload/rollback, real SQLite WAL
//! `data.db` persistence across reopen (simulated server restart), QuickShulker
//! whitelist & removed-block regression, QuickVillager NBT + bilingual trade lore,
//! Servux `PacketSplitter` large-payload chunking, and Syncmatica atomic storage
//! + quota enforcement.

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use akai::config::{AkaiConfig, ConfigManager, QuickShulkerConfig};
use akai::db::{
    Database, DeleteWarpResult, PositionCache, SavedPosition, UpsertHomeResult, UpsertWarpResult,
};
use akai::modules::quick_shulker::registry::{
    QuickTarget, classify_item_id, degraded_anvil_id, is_shulker_box_id,
};
use akai::modules::quick_villager::nbt_codec::{
    contains_nested_quick_villager, decode_villager_item, encode_villager_item_core,
    sanitize_entity_nbt,
};
use akai::modules::quick_villager::trade_lore::{build_display_name, build_lore, is_baby};
use akai::modules::servux::packet_splitter::PacketSplitter;
use akai::modules::syncmatica::protocol::{
    BlockPosition, Feature, FeatureSet, Mirror, PacketType, PlayerIdentity, Rotation,
    ServerPlacement, clean_file_name, decode_envelope, encode_envelope,
};
use akai::modules::syncmatica::quota::{
    check_can_register_placement, check_upload_bytes, player_placement_count, player_used_bytes,
};
use akai::modules::syncmatica::storage::PlacementStorage;
use akai::util::crypto::format_uuid;
use akai::util::i18n;
use akai::util::wire::WireReader;
use mod_api::prelude::ItemsHost;
use mod_api::{Compound, Identifier, ItemStack, Tag, testing::FakeHost};

fn fresh_temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("akai-int-{label}-{}-{nanos}", std::process::id()));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn setup_fake_host() -> FakeHost {
    let mut host = FakeHost::new();
    let _ = host.registries.resolve_items([
        Identifier::parse("minecraft:stone").unwrap(),
        Identifier::parse("minecraft:player_head").unwrap(),
    ]);
    host
}

#[test]
fn e2e_config_lifecycle_i18n_and_broken_toml_rollback() {
    let dir = fresh_temp_dir("config");
    let cfg_path = dir.join("config").join("akai.toml");

    // 1. Auto-create with zh_cn default
    let mgr = ConfigManager::load_or_create(cfg_path.clone()).expect("load_or_create");
    assert!(cfg_path.is_file(), "akai.toml should be created on disk");
    assert_eq!(mgr.snapshot().general.language, "zh_cn");
    assert!(i18n::is_zh(), "default runtime language should be zh_cn");

    // 2. Hot-reload switch to en_us
    let raw = fs::read_to_string(&cfg_path).expect("read akai.toml");
    assert!(raw.contains("language = \"zh_cn\""));
    fs::write(&cfg_path, raw.replace("language = \"zh_cn\"", "language = \"en_us\""))
        .expect("write en_us");
    let reloaded = mgr.reload().expect("reload en_us");
    assert_eq!(reloaded.general.language, "en_us");
    assert!(!i18n::is_zh(), "runtime language should switch to en_us");

    // 3. Inject corrupted TOML and verify reload fails safely without overwriting active config
    fs::write(&cfg_path, "[[broken toml =\n").expect("write broken toml");
    let err = mgr.reload().expect_err("broken TOML must return Err");
    assert!(!err.is_empty());
    assert_eq!(
        mgr.snapshot().general.language,
        "en_us",
        "active config must be preserved after failed reload"
    );

    // 4. Restore zh_cn and reload cleanly
    fs::write(&cfg_path, raw).expect("restore akai.toml");
    let restored = mgr.reload().expect("reload zh_cn");
    assert_eq!(restored.general.language, "zh_cn");
    assert!(i18n::is_zh());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn e2e_sqlite_wal_persistence_and_restart_recovery() {
    let dir = fresh_temp_dir("sqlite");
    let db_path = dir.join("world").join("data.db");

    let alice: u128 = 0x1111_2222_3333_4444_5555_6666_7777_8888;
    let bob: u128 = 0x9999_aaaa_bbbb_cccc_dddd_eeee_ffff_0001;

    let pos_base = SavedPosition {
        world: "minecraft:overworld".to_string(),
        x: 120.5,
        y: 64.0,
        z: -42.25,
        yaw: 90.0,
        pitch: 0.0,
    };
    let pos_nether = SavedPosition {
        world: "minecraft:the_nether".to_string(),
        x: 15.0,
        y: 80.0,
        z: -5.0,
        yaw: 180.0,
        pitch: 10.0,
    };

    // --- Boot 1: write players, homes, warps, TPA toggle, last_position, cooldowns ---
    {
        let db = Database::open(&db_path, true).expect("open WAL db");
        assert_eq!(db.schema_version().expect("schema_version"), 1);

        db.upsert_player(alice, "BotAlice").expect("upsert alice");
        db.upsert_player(bob, "BotBob").expect("upsert bob");
        db.set_ignoring_tpa(alice, true).expect("tptoggle on");
        db.set_last_position(alice, &pos_nether)
            .expect("set last_position");

        // Homes: create, enforce max=1 limit, overwrite existing
        assert!(matches!(
            db.upsert_home(alice, "base", &pos_base, Some(1), true, true)
                .expect("create home"),
            UpsertHomeResult::Created
        ));
        assert!(matches!(
            db.upsert_home(alice, "farm", &pos_nether, Some(1), true, true)
                .expect("home limit"),
            UpsertHomeResult::LimitReached { max: 1 }
        ));
        assert!(matches!(
            db.upsert_home(alice, "BASE", &pos_nether, Some(1), true, true)
                .expect("overwrite case-insensitive"),
            UpsertHomeResult::Updated
        ));

        // Warps: Alice creates, Bob cannot overwrite or delete, OP (can_delete_any) can
        assert!(matches!(
            db.upsert_warp(alice, "plaza", &pos_base, Some("Main hub"), Some(5), true, false, true)
                .expect("create warp"),
            UpsertWarpResult::Created
        ));
        assert!(matches!(
            db.upsert_warp(bob, "PLAZA", &pos_nether, None, Some(5), true, false, true)
                .expect("bob overwrite denied"),
            UpsertWarpResult::NotOwner
        ));
        assert!(matches!(
            db.delete_warp(bob, "plaza", false, true)
                .expect("bob delete denied"),
            DeleteWarpResult::NotOwner
        ));

        // Persistent cooldown (60 seconds)
        db.set_cooldown(alice, "rtp", 60).expect("set rtp cd");

        // PositionCache synchronization
        let cache = PositionCache::new();
        cache.reload_warps(&db);
        cache.refresh_player_homes(&db, alice);
        assert_eq!(cache.all_warp_names(), vec!["plaza".to_string()]);
        assert_eq!(cache.owned_warp_names(alice), vec!["plaza".to_string()]);
        assert!(cache.owned_warp_names(bob).is_empty());
        assert_eq!(cache.home_names(alice), vec!["BASE".to_string()]);

        db.checkpoint_wal();
    }

    // --- Boot 2: reopen from disk (simulated server restart) ---
    {
        let db = Database::open(&db_path, true).expect("reopen WAL db");
        assert_eq!(db.schema_version().expect("schema_version"), 1);
        assert!(db.is_ignoring_tpa(alice).expect("tptoggle persisted"));
        assert_eq!(
            db.get_last_position(alice).expect("last_pos"),
            Some(pos_nether.clone())
        );

        let home = db
            .get_home(alice, "base", true)
            .expect("get_home")
            .expect("home persisted");
        assert_eq!(home.pos, pos_nether);

        let warp = db
            .get_warp("plaza", true)
            .expect("get_warp")
            .expect("warp persisted");
        assert_eq!(warp.creator_uuid, format_uuid(alice));
        assert_eq!(warp.description, "Main hub");

        let remaining = db
            .get_cooldown_remaining_ms(alice, "rtp")
            .expect("cooldown persisted");
        assert!(
            remaining > 45_000 && remaining <= 60_000,
            "expected cooldown to survive restart, got {remaining}ms"
        );

        // OP (can_delete_any = true) can delete Alice's warp
        assert!(matches!(
            db.delete_warp(bob, "plaza", true, true)
                .expect("admin delete"),
            DeleteWarpResult::Deleted
        ));
        assert!(db.list_warps().expect("list_warps").is_empty());
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn e2e_quick_shulker_registry_whitelist_and_removed_containers() {
    let host = setup_fake_host();
    let stone_key = host
        .item_key(&Identifier::parse("minecraft:stone").unwrap())
        .unwrap();
    let cfg = QuickShulkerConfig::default();
    let single = ItemStack::new(stone_key, 1).unwrap();

    // Shulker boxes (plain + colored)
    for id in [
        "minecraft:shulker_box",
        "minecraft:white_shulker_box",
        "minecraft:cyan_shulker_box",
        "minecraft:black_shulker_box",
    ] {
        assert!(is_shulker_box_id(id));
        assert!(matches!(
            classify_item_id(id, &single, &cfg),
            Some(QuickTarget::ShulkerBox { .. })
        ));
    }

    // Ender chest
    assert!(matches!(
        classify_item_id("minecraft:ender_chest", &single, &cfg),
        Some(QuickTarget::EnderChest { .. })
    ));

    // All 7 native workstation blocks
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
        assert!(
            matches!(
                classify_item_id(station, &single, &cfg),
                Some(QuickTarget::Station { .. })
            ),
            "expected workstation {station} to be supported"
        );
    }

    // All 11 removed virtual-GUI blocks MUST return None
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
        assert!(
            classify_item_id(removed, &single, &cfg).is_none(),
            "removed virtual-GUI block {removed} must NOT open"
        );
    }

    // Anvil 3-stage degradation chain
    assert_eq!(
        degraded_anvil_id("minecraft:anvil"),
        Some(Some("minecraft:chipped_anvil"))
    );
    assert_eq!(
        degraded_anvil_id("minecraft:chipped_anvil"),
        Some(Some("minecraft:damaged_anvil"))
    );
    assert_eq!(degraded_anvil_id("minecraft:damaged_anvil"), Some(None));
    assert_eq!(degraded_anvil_id("minecraft:crafting_table"), None);
}

#[test]
fn e2e_quick_villager_nbt_and_localized_trade_lore() {
    let host = setup_fake_host();
    let head_key = host
        .item_key(&Identifier::parse("minecraft:player_head").unwrap())
        .unwrap();

    let mut cfg = AkaiConfig::default();
    cfg.quick_villager.show_trade_lore = true;

    // Construct a librarian villager NBT with a Mending enchanted book offer
    let mut villager_data = Compound::new();
    villager_data.insert("profession".into(), Tag::String("minecraft:librarian".into()));
    villager_data.insert("level".into(), Tag::Int(2));
    villager_data.insert("type".into(), Tag::String("minecraft:plains".into()));

    let mut ench_levels = Compound::new();
    ench_levels.insert("minecraft:mending".into(), Tag::Int(1));
    let mut stored_ench = Compound::new();
    stored_ench.insert("levels".into(), Tag::Compound(ench_levels));
    let mut sell_components = Compound::new();
    sell_components.insert("minecraft:stored_enchantments".into(), Tag::Compound(stored_ench));

    let mut sell = Compound::new();
    sell.insert("id".into(), Tag::String("minecraft:enchanted_book".into()));
    sell.insert("count".into(), Tag::Int(1));
    sell.insert("components".into(), Tag::Compound(sell_components));

    let mut buy = Compound::new();
    buy.insert("id".into(), Tag::String("minecraft:emerald".into()));
    buy.insert("count".into(), Tag::Int(14));

    let mut offer = Compound::new();
    offer.insert("buy".into(), Tag::Compound(buy));
    offer.insert("sell".into(), Tag::Compound(sell));

    let mut offers = Compound::new();
    offers.insert("Recipes".into(), Tag::List(vec![Tag::Compound(offer)]));

    let mut raw_entity = Compound::new();
    raw_entity.insert("VillagerData".into(), Tag::Compound(villager_data));
    raw_entity.insert("Offers".into(), Tag::Compound(offers));
    raw_entity.insert(
        "Pos".into(),
        Tag::List(vec![
            Tag::Double(1.0_f64.to_bits()),
            Tag::Double(64.0_f64.to_bits()),
            Tag::Double(2.0_f64.to_bits()),
        ]),
    );
    raw_entity.insert("Age".into(), Tag::Int(-12000));

    let sanitized = sanitize_entity_nbt(&raw_entity);
    assert!(
        sanitized.get(&"Pos".into()).is_none(),
        "Pos must be stripped on sanitize"
    );
    assert!(is_baby(&sanitized), "negative Age must be detected as baby");

    // Verify zh_cn vs en_us display name & lore
    i18n::set_language("zh_cn");
    let zh_name = build_display_name("minecraft:villager", &sanitized);
    let zh_lore = build_lore("minecraft:villager", &sanitized, &cfg.quick_villager);
    assert!(zh_name.plain().contains("幼年") || zh_name.plain().contains("村民"));
    assert!(!zh_lore.is_empty());

    i18n::set_language("en_us");
    let en_name = build_display_name("minecraft:villager", &sanitized);
    assert!(en_name.plain().contains("Baby") || en_name.plain().contains("Villager"));
    i18n::set_language("zh_cn");

    // Encode -> decode round-trip & nested QuickVillager detection
    let (stack, _name, _lore) = encode_villager_item_core(
        head_key,
        "minecraft:villager",
        &sanitized,
        "uid-test-001",
        &cfg.quick_villager,
    )
    .expect("encode villager item");
    let decoded = decode_villager_item(&stack).expect("decode villager item");
    assert_eq!(decoded.entity_type, "minecraft:villager");
    assert!(is_baby(&decoded.entity_nbt));

    // Verify nested QuickVillager tag triggers anti-nesting detector
    let mut nested = Compound::new();
    nested.insert("akai_quick_villager".into(), Tag::Byte(1));
    assert!(contains_nested_quick_villager(&Tag::Compound(nested), 0));
}

#[test]
fn e2e_servux_packet_splitter_large_nbt_roundtrip() {
    let splitter = PacketSplitter::new();
    let player_uuid: u128 = 0xabcd_ef01_2345_6789_0000_1111_2222_3333;
    let channel = "servux:litematics";

    // Build an 80 KiB synthetic payload (exceeds 32 KiB vanilla S2C/C2S chunk boundary)
    let payload: Vec<u8> = (0..80 * 1024).map(|i| ((i * 31 + 7) & 0xff) as u8).collect();
    let chunks = PacketSplitter::encode_split_chunks(5, &payload, 16 * 1024);
    assert!(chunks.len() >= 5, "80 KiB payload should split into >= 5 chunks");

    let mut reassembled: Option<Vec<u8>> = None;
    for chunk in &chunks {
        // Strip leading packet_type varint (5), matching how Servux play_raw handler dispatches
        let mut r = WireReader::new(chunk);
        let pkt_type = r.read_varint().expect("packet type varint");
        assert_eq!(pkt_type, 5);
        let res = splitter
            .receive_chunk(player_uuid, channel, r.read_rest())
            .expect("receive_chunk");
        if let Some(full) = res {
            reassembled = Some(full);
        }
    }
    assert_eq!(
        reassembled.as_deref(),
        Some(payload.as_slice()),
        "reassembled payload must match original 80 KiB byte-for-byte"
    );

    // Verify failure tracking & blocking
    assert!(!splitter.is_blocked(player_uuid, channel));
    for _ in 0..3 {
        splitter.record_failure(player_uuid, channel);
    }
    assert!(splitter.is_blocked(player_uuid, channel));
    splitter.reset_failures(player_uuid, channel);
    assert!(!splitter.is_blocked(player_uuid, channel));
}

#[test]
fn e2e_syncmatica_disk_storage_atomic_backup_and_quotas() {
    let dir = fresh_temp_dir("syncmatica");
    let placements_path = dir.join("world").join("syncmatica").join("placements.json");
    let alice: u128 = 0xaaaa_bbbb_cccc_dddd_1111_2222_3333_4444;

    let mut storage = PlacementStorage::load(&placements_path).expect("load empty storage");
    assert!(storage.is_empty());

    let p1 = ServerPlacement {
        id: "11111111-2222-3333-4444-555555555555".to_string(),
        file_name: clean_file_name("iron_farm.litematic").expect("clean file name"),
        display_name: "刷铁机".to_string(),
        hash: "aaaaaaaa-bbbb-3ccc-8ddd-eeeeeeeeeeee".to_string(),
        owner: PlayerIdentity {
            uuid: format_uuid(alice),
            name: "BotAlice".to_string(),
        },
        last_modified_by: PlayerIdentity {
            uuid: format_uuid(alice),
            name: "BotAlice".to_string(),
        },
        litematic_version: Some(7),
        data_version: Some(4189),
        origin: BlockPosition {
            dimension: "minecraft:overworld".to_string(),
            position: [100, 64, -200],
        },
        rotation: Rotation::None,
        mirror: Mirror::None,
        sub_region_data: Vec::new(),
        file_size_bytes: 512 * 1024, // 512 KiB
        created_at_ms: 1_700_000_000_000,
    };

    // Quota check before inserting
    let mut cfg = AkaiConfig::default();
    cfg.syncmatica.quota_enabled = true;
    cfg.syncmatica.quota_limit_bytes = 1024 * 1024; // 1 MiB
    cfg.syncmatica.max_placements_per_player = 2;
    assert!(check_can_register_placement(&cfg, &storage, &p1, alice, false).is_ok());
    assert!(check_upload_bytes(&cfg, &storage, alice, 512 * 1024, false).is_ok());

    storage.insert(p1.clone());
    storage.save(&placements_path).expect("save 1");
    // Second save generates .bak atomic backup
    storage.save(&placements_path).expect("save 2");
    assert!(placements_path.is_file());
    assert!(placements_path.with_extension("json.bak").is_file());

    // Reload from disk and verify full fidelity + quota enforcement
    let reloaded = PlacementStorage::load(&placements_path).expect("reload storage");
    assert_eq!(reloaded.len(), 1);
    assert_eq!(player_placement_count(&reloaded, alice), 1);
    assert_eq!(player_used_bytes(&reloaded, alice), 512 * 1024);
    assert_eq!(
        reloaded.get(&p1.id).expect("p1 present").display_name,
        "刷铁机"
    );
    // Uploading 600 KiB more exceeds 1 MiB quota
    assert!(check_upload_bytes(&cfg, &reloaded, alice, 600 * 1024, false).is_err());
    // Bypass permission allows exceeding quota
    assert!(check_upload_bytes(&cfg, &reloaded, alice, 600 * 1024, true).is_ok());

    // Protocol envelope + feature negotiation round-trip
    let env_bytes = encode_envelope(PacketType::RegisterVersion, b"0.3.14");
    let (decoded_type, decoded_body) = decode_envelope(&env_bytes).expect("decode envelope");
    assert_eq!(decoded_type, PacketType::RegisterVersion);
    assert_eq!(decoded_body, b"0.3.14");

    let server_features = FeatureSet::server_supported();
    let legacy_features = FeatureSet::from_version_string("0.1.0").expect("parse legacy 0.1.0");
    assert!(server_features.intersect(&legacy_features).has(Feature::Core));
    let wire = server_features.to_wire_string();
    let parsed_wire = FeatureSet::from_wire_string(&wire);
    assert_eq!(server_features.intersect(&parsed_wire).to_wire_string(), wire);

    let _ = fs::remove_dir_all(&dir);
}
