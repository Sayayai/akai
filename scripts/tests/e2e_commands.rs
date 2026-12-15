//! Module E2E: Commands, Custom `ask_server` Brigadier Arguments (`/home h`), Tab Completion & Admin Feedback.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use akai::commands::{
    CommandFeedback, HomeNameArgument, ManagedWarpNameArgument, SyncmaticaIdArgument,
    WarpNameArgument, collect_command_args, execute_akai_subcommand,
};
use akai::config::AkaiConfig;
use akai::db::{Database, PositionCache, SavedPosition};
use akai::modules::syncmatica::SyncmaticaModule;
use akai::util::i18n;
use mod_api::{
    CommandArgument, CommandArgumentType, CommandArgumentValue, CommandInvocation, CommandSource,
    DimensionKey, PermissionLevel, PlayerRef, Text, testing::FakeHost,
};

fn fresh_temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::env::temp_dir().join(format!("akai-cmd-{label}-{}-{nanos}", std::process::id()));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

#[derive(Default)]
struct CaptureFeedback {
    lines: Vec<String>,
}

impl CommandFeedback for CaptureFeedback {
    fn tell_player(&mut self, _player: PlayerRef, line: Text) {
        self.lines.push(line.plain());
    }
    fn feedback_console(&mut self, line: Text) {
        self.lines.push(line.plain());
    }
}

#[test]
fn custom_arguments_complete_home_h_warps_and_syncmatica_ids() {
    let dir = fresh_temp_dir("tab");
    let db = Database::open(&dir.join("data.db"), true).unwrap();

    let alice = 0x1111_aaaau128;
    let bob = 0x2222_bbbbu128;
    let pos = SavedPosition {
        world: "minecraft:overworld".to_string(),
        x: 0.0,
        y: 64.0,
        z: 0.0,
        yaw: 0.0,
        pitch: 0.0,
    };

    db.upsert_player(alice, "Alice").unwrap();
    db.upsert_player(bob, "Bob").unwrap();
    db.upsert_home(alice, "h", &pos, Some(10), true, true).unwrap();
    db.upsert_home(alice, "house", &pos, Some(10), true, true).unwrap();
    db.upsert_home(alice, "base", &pos, Some(10), true, true).unwrap();
    db.upsert_home(bob, "hideout", &pos, Some(10), true, true).unwrap();
    db.upsert_warp(alice, "hub", &pos, None, Some(5), true, true, true).unwrap();
    db.upsert_warp(bob, "market", &pos, None, Some(5), true, true, true).unwrap();

    let cache = Arc::new(PositionCache::new());
    cache.reload_warps(&db);
    cache.refresh_player_homes(&db, alice);
    cache.refresh_player_homes(&db, bob);

    let home_arg = HomeNameArgument::new(Arc::clone(&cache));
    let warp_arg = WarpNameArgument::new(Arc::clone(&cache));
    let managed_warp_arg = ManagedWarpNameArgument::new(Arc::clone(&cache));

    let alice_sender =
        mod_api::__private::game::command_sender(alice, "Alice".to_string(), PermissionLevel::All);
    let op_sender = mod_api::__private::game::command_sender(
        alice,
        "Alice".to_string(),
        PermissionLevel::Gamemasters,
    );

    // Regression: setting home `h` and typing `/home h` completes `h` & `house` (never Bob's `hideout`)
    let sug_h: Vec<String> = home_arg.suggest(Some(&alice_sender), "h").into_iter().map(|s| s.text).collect();
    assert_eq!(sug_h, vec!["h", "house"]);

    let sug_upper: Vec<String> = home_arg.suggest(Some(&alice_sender), "H").into_iter().map(|s| s.text).collect();
    assert_eq!(sug_upper, vec!["h", "house"]);

    let sug_all: Vec<String> = home_arg.suggest(Some(&alice_sender), "").into_iter().map(|s| s.text).collect();
    assert_eq!(sug_all.len(), 3);
    assert!(!sug_all.contains(&"hideout".to_string()));

    // Public warps vs ownership-filtered managed warps
    let all_warps: Vec<String> = warp_arg.suggest(Some(&alice_sender), "").into_iter().map(|s| s.text).collect();
    assert_eq!(all_warps, vec!["hub", "market"]);

    let own_warps: Vec<String> = managed_warp_arg.suggest(Some(&alice_sender), "").into_iter().map(|s| s.text).collect();
    assert_eq!(own_warps, vec!["hub"]);

    let op_warps: Vec<String> = managed_warp_arg.suggest(Some(&op_sender), "").into_iter().map(|s| s.text).collect();
    assert_eq!(op_warps, vec!["hub", "market"]);

    // Parse & Syncmatica ID argument
    assert_eq!(home_arg.parse("h"), Ok("h".to_string()));
    assert!(home_arg.parse("").is_err());
    let sync = Arc::new(SyncmaticaModule::new());
    let sync_arg = SyncmaticaIdArgument::new(sync);
    assert!(sync_arg.suggest(Some(&op_sender), "").is_empty());

    // collect_command_args extracts CommandArgumentValue::Custom
    let host = FakeHost::new();
    let inv = CommandInvocation::new(
        vec!["home".to_string()],
        vec![CommandArgument::new(
            "name".to_string(),
            CommandArgumentValue::Custom {
                kind: "akai:home_name".to_string(),
                value: "h".to_string(),
            },
        )],
        DimensionKey::OVERWORLD,
        [0.0, 64.0, 0.0],
    );
    assert_eq!(collect_command_args(&host, &inv), vec!["h".to_string()]);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn admin_commands_respect_permissions_and_player_client_language() {
    let mut host = FakeHost::new();
    let alice = 0x7001u128;
    let bob = 0x7002u128;
    host.join(alice, 101);
    host.join(bob, 102);
    let players = mod_api::Players::server_players(&host.players);
    let p_alice = players.iter().copied().find(|p| p.uuid() == alice).unwrap();
    let p_bob = players.iter().copied().find(|p| p.uuid() == bob).unwrap();

    i18n::set_player_language(alice, "zh_cn");
    i18n::set_player_language(bob, "en_us");

    let cfg = AkaiConfig::default();
    let cache = PositionCache::new();
    let sync = SyncmaticaModule::new();
    let cmd = CommandInvocation::new(
        vec!["akai".to_string(), "status".to_string()],
        Vec::new(),
        DimensionKey::OVERWORLD,
        [0.0, 64.0, 0.0],
    );

    let mut fb_a = CaptureFeedback::default();
    execute_akai_subcommand(
        &CommandSource::Player {
            player: p_alice,
            permission: PermissionLevel::All,
        },
        &cmd,
        false,
        None,
        None,
        &cache,
        &sync,
        &cfg,
        &mut fb_a,
    );
    assert!(fb_a.lines[0].contains("你没有权限"));

    let mut fb_b = CaptureFeedback::default();
    execute_akai_subcommand(
        &CommandSource::Player {
            player: p_bob,
            permission: PermissionLevel::All,
        },
        &cmd,
        false,
        None,
        None,
        &cache,
        &sync,
        &cfg,
        &mut fb_b,
    );
    assert!(fb_b.lines[0].contains("You do not have permission"));

    i18n::remove_player_language(alice);
    i18n::remove_player_language(bob);
}
