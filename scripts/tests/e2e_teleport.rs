//! Module E2E: Teleport Suite & SQLite WAL Persistence (homes, warps, cooldowns, restart recovery, RTP, move cancel).

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use akai::config::AkaiConfig;
use akai::db::{
    Database, DeleteWarpResult, PositionCache, SavedPosition, UpsertHomeResult, UpsertWarpResult,
};
use akai::modules::teleport::engine::exceeds_move_threshold;
use akai::modules::teleport::homes::validate_point_name_for_lang;
use akai::modules::teleport::rtp::{normalize_world_id, sample_xz};
use akai::util::crypto::{SplitMix64, format_uuid};

fn fresh_temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::env::temp_dir().join(format!("akai-tp-{label}-{}-{nanos}", std::process::id()));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

#[test]
fn sqlite_wal_homes_warps_cooldowns_and_restart_recovery() {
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

    // Bilingual point name validation
    assert!(validate_point_name_for_lang("zh_cn", "set", 32, true).unwrap_err().contains("保留"));
    assert!(validate_point_name_for_lang("en_us", "set", 32, true).unwrap_err().contains("reserved"));
    assert!(validate_point_name_for_lang("zh_cn", "bad name!", 32, true).is_err());
    assert!(validate_point_name_for_lang("zh_cn", "h", 32, true).is_ok());

    // Boot 1
    {
        let db = Database::open(&db_path, true).expect("open WAL db");
        assert_eq!(db.schema_version().expect("schema_version"), 1);
        db.upsert_player(alice, "BotAlice").unwrap();
        db.upsert_player(bob, "BotBob").unwrap();
        db.set_ignoring_tpa(alice, true).unwrap();
        db.set_last_position(alice, &pos_nether).unwrap();

        assert!(matches!(
            db.upsert_home(alice, "base", &pos_base, Some(1), true, true).unwrap(),
            UpsertHomeResult::Created
        ));
        assert!(matches!(
            db.upsert_home(alice, "farm", &pos_nether, Some(1), true, true).unwrap(),
            UpsertHomeResult::LimitReached { max: 1 }
        ));
        assert!(matches!(
            db.upsert_home(alice, "BASE", &pos_nether, Some(1), false, true).unwrap(),
            UpsertHomeResult::AlreadyExists
        ));
        assert!(matches!(
            db.upsert_home(alice, "BASE", &pos_nether, Some(1), true, true).unwrap(),
            UpsertHomeResult::Updated
        ));

        assert!(matches!(
            db.upsert_warp(alice, "plaza", &pos_base, Some("Main hub"), Some(5), true, false, true).unwrap(),
            UpsertWarpResult::Created
        ));
        assert!(matches!(
            db.upsert_warp(bob, "PLAZA", &pos_nether, None, Some(5), true, false, true).unwrap(),
            UpsertWarpResult::NotOwner
        ));
        assert!(matches!(
            db.delete_warp(bob, "plaza", false, true).unwrap(),
            DeleteWarpResult::NotOwner
        ));
        assert!(matches!(
            db.update_warp_description(alice, "plaza", "Updated hub", false, true).unwrap(),
            DeleteWarpResult::Deleted
        ));

        let cache = PositionCache::new();
        cache.reload_warps(&db);
        cache.refresh_player_homes(&db, alice);
        assert_eq!(cache.all_warp_names(), vec!["plaza".to_string()]);
        assert_eq!(cache.owned_warp_names(alice), vec!["plaza".to_string()]);
        assert!(cache.owned_warp_names(bob).is_empty());
        assert_eq!(cache.home_names(alice), vec!["BASE".to_string()]);

        db.set_cooldown(alice, "rtp", 60).unwrap();
        db.checkpoint_wal();
    }

    // Boot 2: verify full persistence after simulated server restart
    {
        let db = Database::open(&db_path, true).expect("reopen WAL db");
        assert!(db.is_ignoring_tpa(alice).unwrap());
        assert_eq!(db.get_last_position(alice).unwrap(), Some(pos_nether.clone()));
        assert_eq!(db.get_home(alice, "base", true).unwrap().unwrap().pos, pos_nether);
        let warp = db.get_warp("plaza", true).unwrap().unwrap();
        assert_eq!(warp.creator_uuid, format_uuid(alice));
        assert_eq!(warp.description, "Updated hub");

        let remaining = db.get_cooldown_remaining_ms(alice, "rtp").unwrap();
        assert!(remaining > 45_000 && remaining <= 60_000);

        assert!(matches!(db.delete_warp(bob, "plaza", true, true).unwrap(), DeleteWarpResult::Deleted));
        assert!(db.list_warps().unwrap().is_empty());
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn rtp_distributions_and_move_cancel_geometry() {
    let mut rng = SplitMix64::new(42);
    let mut rtp_cfg = AkaiConfig::default().rtp;
    let border = [-2000.0, -2000.0, 2000.0, 2000.0];

    for dist in ["uniform_area", "normal"] {
        rtp_cfg.distribution = dist.to_string();
        for _ in 0..30 {
            let [x, z] = sample_xz(&rtp_cfg, [0.0, 0.0], border, &mut rng);
            assert!((-1984..=1984).contains(&x));
            assert!((-1984..=1984).contains(&z));
        }
    }

    assert_eq!(normalize_world_id("overworld"), "minecraft:overworld");
    assert_eq!(normalize_world_id("minecraft:the_nether"), "minecraft:the_nether");
    assert!(!exceeds_move_threshold([0.0, 64.0, 0.0], [0.1, 64.0, 0.1], 0.2));
    assert!(exceeds_move_threshold([0.0, 64.0, 0.0], [0.5, 64.0, 0.0], 0.2));
}
