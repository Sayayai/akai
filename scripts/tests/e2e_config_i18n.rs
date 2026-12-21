
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use akai::AkaiMod;
use akai::commands::{CommandFeedback, execute_akai_subcommand, register_node_commands};
use akai::config::{AkaiConfig, ConfigManager};
use akai::db::PositionCache;
use akai::modules::syncmatica::SyncmaticaModule;
use akai::util::i18n;
use mod_api::{
    ChatVisibility, ClientInfo, ClientInformationUpdatedEvent, CommandInvocation, CommandSource,
    DimensionKey, Hooks, MainHand, ParticleStatus, PermissionLevel, PlayerRef,
    RegisterNodeCommandsEvent, Text, testing::FakeHost,
};

fn fresh_temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::env::temp_dir().join(format!("akai-cfg-{label}-{}-{nanos}", std::process::id()));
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
fn config_chinese_comments_roundtrip_legacy_compat_and_rollback() {
    let dir = fresh_temp_dir("comments");
    let cfg_path = dir.join("config").join("akai.toml");

    let mgr = ConfigManager::load_or_create(cfg_path.clone()).expect("load_or_create");
    assert!(cfg_path.is_file());
    let snap = mgr.snapshot();
    assert!(!snap.realm.enabled);
    assert_eq!(snap.realm.rendezvous_url, "realm://public@realm.hy2.io");
    assert!(snap.realm.room.starts_with("akai-"));
    assert_eq!(snap.realm.fingerprint.len(), 64);

    let mut expected_default = AkaiConfig::default();
    expected_default.realm.room = snap.realm.room.clone();
    expected_default.realm.fingerprint = snap.realm.fingerprint.clone();
    assert_eq!(*snap, expected_default);

    let raw = fs::read_to_string(&cfg_path).expect("read akai.toml");
    for expected in [
        "Akai 服务端综合模组 - 统一配置文件",
        "玩家界面与提示文本自动跟随各自 Minecraft 客户端语言",
        "快捷盒子（QuickShulker）",
        "快捷村民（QuickVillager）",
        "传送套件通用设置",
        "Tab 状态信息显示（info/）",
        "Servux 协议支持",
        "Syncmatica 协议支持",
        "Realm 远程联机",
        "【独立总开关】",
        "【传送总开关】",
        "是否允许在箱子/木桶/末影箱等容器界面内直接右键打开潜影盒",
    ] {
        assert!(raw.contains(expected), "missing Chinese config comment: {expected}");
    }
    assert!(!raw.contains("language ="), "static general.language should not be emitted");

    let reparsed: AkaiConfig = toml::from_str(&raw).expect("reparse default toml");
    assert_eq!(reparsed, expected_default);

    fs::write(&cfg_path, "[general]\nlanguage = \"en_us\"\nmessage_prefix = \"[Test] \"\n").unwrap();
    let legacy = mgr.reload().expect("legacy reload");
    assert_eq!(legacy.general.message_prefix, "[Test] ");

    fs::write(&cfg_path, "[[broken toml =\n").unwrap();
    assert!(mgr.reload().is_err());
    assert_eq!(mgr.snapshot().general.message_prefix, "[Test] ");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn config_sanitization_bounds_all_invalid_values() {
    let mut cfg = AkaiConfig::default();
    cfg.quick_villager.max_pickup_distance = -3.0;
    cfg.quick_villager.max_nbt_bytes = 128;
    cfg.teleport_common.move_cancel_distance = f64::NAN;
    cfg.rtp.min_radius = 1000;
    cfg.rtp.max_radius = 500;
    cfg.rtp.max_attempts = 0;
    cfg.info.update_interval_ticks = 0;
    cfg.servux.structures_update_interval = 0;
    cfg.servux.structures_timeout = 5;
    cfg.servux.hud_update_interval = 0;
    cfg.servux.hud_logger_interval = 0;
    cfg.servux.tweaks_update_interval = 0;
    cfg.servux.tweaks_stackable_shulkers_max = 999;

    let clean = cfg.sanitized();
    assert_eq!(clean.quick_villager.max_pickup_distance, 5.0);
    assert_eq!(clean.quick_villager.max_nbt_bytes, 65_536);
    assert_eq!(clean.teleport_common.move_cancel_distance, 0.2);
    assert_eq!(clean.rtp.max_radius, 1100);
    assert_eq!(clean.rtp.max_attempts, 16);
    assert_eq!(clean.info.update_interval_ticks, 20);
    assert_eq!(clean.servux.structures_update_interval, 40);
    assert_eq!(clean.servux.structures_timeout, 40);
    assert_eq!(clean.servux.hud_update_interval, 40);
    assert_eq!(clean.servux.hud_logger_interval, 15);
    assert_eq!(clean.servux.tweaks_update_interval, 120);
    assert_eq!(clean.servux.tweaks_stackable_shulkers_max, 99);
}

#[test]
fn independent_module_toggles_control_commands_and_status() {
    let mut qs_only = AkaiConfig::default();
    qs_only.quick_shulker.enabled = true;
    qs_only.quick_villager.enabled = false;
    qs_only.teleport_common.enabled = false;
    qs_only.info.enabled = false;
    qs_only.servux.enabled = false;
    qs_only.syncmatica.enabled = false;

    let mut cmds = Vec::new();
    let mut ev = RegisterNodeCommandsEvent { commands: &mut cmds };
    register_node_commands(&mut ev, &qs_only);
    let usages: Vec<&str> = cmds.iter().map(|c| c.command.usage.as_str()).collect();
    assert_eq!(usages, vec!["akai status", "akai reload", "akai realm"]);

    let console = CommandSource::Console {
        permission: PermissionLevel::Owners,
    };
    let status_cmd = CommandInvocation::new(
        vec!["akai".to_string(), "status".to_string()],
        Vec::new(),
        DimensionKey::OVERWORLD,
        [0.0, 64.0, 0.0],
    );
    let cache = PositionCache::new();
    let sync = SyncmaticaModule::new();
    let mut fb = CaptureFeedback::default();
    execute_akai_subcommand(
        &console,
        &status_cmd,
        true,
        None,
        None,
        &cache,
        &sync,
        &qs_only,
        &mut fb,
    );
    assert!(fb.lines[0].contains("快捷盒子=ON"));
    assert!(fb.lines[0].contains("快捷村民=OFF"));
    assert!(fb.lines[0].contains("TPA=OFF"));
    assert!(fb.lines[0].contains("家=OFF"));
    assert!(fb.lines[0].contains("地标=OFF"));
    assert!(fb.lines[0].contains("RTP=OFF"));
    assert!(fb.lines[0].contains("Tab信息=OFF"));
    assert!(fb.lines[0].contains("Servux=OFF"));
    assert!(fb.lines[0].contains("共享投影=OFF"));

    let mut home_only = AkaiConfig::default();
    home_only.tpa.enabled = false;
    home_only.warp.enabled = false;
    home_only.rtp.enabled = false;
    home_only.teleport_common.enable_back = false;
    home_only.syncmatica.enabled = false;

    cmds.clear();
    let mut ev2 = RegisterNodeCommandsEvent { commands: &mut cmds };
    register_node_commands(&mut ev2, &home_only);
    let usages2: Vec<&str> = cmds.iter().map(|c| c.command.usage.as_str()).collect();
    assert!(usages2.contains(&"home [name:akai:home_name]"));
    assert!(!usages2.iter().any(|u| u.starts_with("tpa")));
    assert!(!usages2.iter().any(|u| u.starts_with("warp")));
    assert!(!usages2.iter().any(|u| u.starts_with("rtp")));
    assert!(!usages2.contains(&"back"));
}

#[test]
fn per_player_client_language_hook_live_switch_and_overrides() {
    let dir = fresh_temp_dir("i18n");
    let cfg_path = dir.join("config").join("akai.toml");
    let lang_dir = dir.join("config").join("akai").join("lang");
    fs::create_dir_all(&lang_dir).unwrap();

    let akai = AkaiMod::default();
    let mut host = FakeHost::new();

    let alice = 0xaaaa_0001u128;
    let bob = 0xbbbb_0002u128;
    let charlie = 0xcccc_0003u128;

    let make_info = |lang: &str| ClientInfo {
        language: lang.to_string(),
        view_distance: 10,
        chat_visibility: ChatVisibility::Full,
        chat_colors: true,
        model_customisation: 0x7f,
        main_hand: MainHand::Right,
        text_filtering: false,
        allows_listing: true,
        particle_status: ParticleStatus::All,
    };

    let def = make_info("en_us");
    let zh = make_info("zh_cn");
    let en = make_info("en_us");
    let tw = make_info("zh_tw");

    Hooks::client_information_updated(
        &akai,
        &mut host,
        &mut ClientInformationUpdatedEvent {
            player: alice,
            player_entity_id: 1,
            name: "Alice",
            old: &def,
            new: &zh,
        },
    );
    Hooks::client_information_updated(
        &akai,
        &mut host,
        &mut ClientInformationUpdatedEvent {
            player: bob,
            player_entity_id: 2,
            name: "Bob",
            old: &def,
            new: &en,
        },
    );
    Hooks::client_information_updated(
        &akai,
        &mut host,
        &mut ClientInformationUpdatedEvent {
            player: charlie,
            player_entity_id: 3,
            name: "Charlie",
            old: &def,
            new: &tw,
        },
    );

    assert_eq!(i18n::get_for_player(alice, "teleport.home.disabled"), "家（Home）功能已禁用。");
    assert_eq!(i18n::get_for_player(bob, "teleport.home.disabled"), "Homes are disabled.");
    assert_eq!(i18n::get_for_player(charlie, "teleport.home.disabled"), "家（Home）功能已禁用。");

    Hooks::client_information_updated(
        &akai,
        &mut host,
        &mut ClientInformationUpdatedEvent {
            player: bob,
            player_entity_id: 2,
            name: "Bob",
            old: &en,
            new: &zh,
        },
    );
    assert_eq!(i18n::get_for_player(bob, "teleport.home.disabled"), "家（Home）功能已禁用。");

    fs::write(lang_dir.join("zh_cn.toml"), "[teleport.home]\ndisabled = \"自定义中文禁用\"\n").unwrap();
    fs::write(lang_dir.join("en_us.toml"), "[teleport.home]\ndisabled = \"Custom EN disabled\"\n").unwrap();
    i18n::reload_overrides(&cfg_path);
    assert_eq!(i18n::get_for_player(alice, "teleport.home.disabled"), "自定义中文禁用");
    assert_eq!(i18n::get_for("en_us", "teleport.home.disabled"), "Custom EN disabled");

    i18n::remove_player_language(alice);
    i18n::remove_player_language(bob);
    i18n::remove_player_language(charlie);
    let _ = fs::remove_dir_all(&dir);
    i18n::reload_overrides(&cfg_path);
}
