use crate::util::i18n::{is_zh, tr};
use mod_api::{
    Command, CommandArgumentValue, CommandInvocation, CommandSource, Flow, PermissionLevel,
    PlayerRef, RegisterNodeCommandsEvent, RunModCommandEvent, ServerHost, Suggestion,
    TabCompleteEvent, Text,
};

use crate::config::{AkaiConfig, ConfigManager};
use crate::db::{Database, PositionCache};
use crate::modules::syncmatica::SyncmaticaModule;
use crate::modules::teleport::TeleportModule;
use crate::permissions::{
    self, ADMIN, BACK_DEATH, BACK_USE, HOME_DELETE, HOME_LIST, HOME_SET, HOME_TP, RELOAD,
    RTP_USE, SYNCMATICA_DELETE_ANY, TPACANCEL_USE, TPACCEPT_USE, TPAHERE_USE, TPA_USE,
    TPDENY_USE, TPTOGGLE_USE, WARP_DELETE_ANY, WARP_DELETE_OWN, WARP_EDIT_ANY, WARP_EDIT_OWN,
    WARP_LIST, WARP_SET, WARP_TP,
};
use crate::util::text;

const TELEPORT_ROOTS: &[&str] = &[
    "tpa",
    "tpahere",
    "tpaccept",
    "tpyes",
    "tpdeny",
    "tpno",
    "tpacancel",
    "tptoggle",
    "home",
    "sethome",
    "delhome",
    "homes",
    "warp",
    "setwarp",
    "delwarp",
    "warps",
    "rtp",
    "back",
    "deathback",
];

pub trait CommandFeedback {
    fn tell_player(&mut self, player: PlayerRef, line: Text);
    fn feedback_console(&mut self, line: Text);
}

struct ServerFeedback<'a>(&'a mut dyn ServerHost);

impl CommandFeedback for ServerFeedback<'_> {
    fn tell_player(&mut self, player: PlayerRef, line: Text) {
        let _ = player.tell(self.0, line);
    }

    fn feedback_console(&mut self, line: Text) {
        let _ = self.0.commands().feedback(line);
    }
}

pub fn register_node_commands(event: &mut RegisterNodeCommandsEvent<'_>, _cfg: &AkaiConfig) {
    event.commands.extend([
        // Suite admin
        Command::op("akai status", 2).with_node(&ADMIN),
        Command::op("akai reload", 2).with_node(&RELOAD),
        Command::op("akai syncmatica list", 2).with_node(&ADMIN),
        Command::op("akai syncmatica delete <id:word>", 2).with_node(&SYNCMATICA_DELETE_ANY),
        // TPA
        Command::new("tpa <player:player>").with_node(&TPA_USE),
        Command::new("tpahere <player:player>").with_node(&TPAHERE_USE),
        Command::new("tpaccept [player:word]").with_node(&TPACCEPT_USE),
        Command::new("tpyes [player:word]").with_node(&TPACCEPT_USE),
        Command::new("tpdeny [player:word]").with_node(&TPDENY_USE),
        Command::new("tpno [player:word]").with_node(&TPDENY_USE),
        Command::new("tpacancel [player:word]").with_node(&TPACANCEL_USE),
        Command::new("tptoggle").with_node(&TPTOGGLE_USE),
        // Homes
        Command::new("home [name:word]").with_node(&HOME_TP),
        Command::new("home tp [name:word]").with_node(&HOME_TP),
        Command::new("home set [name:word]").with_node(&HOME_SET),
        Command::new("home delete <name:word>").with_node(&HOME_DELETE),
        Command::new("home list [player:word]").with_node(&HOME_LIST),
        Command::new("sethome [name:word]").with_node(&HOME_SET),
        Command::new("delhome <name:word>").with_node(&HOME_DELETE),
        Command::new("homes [player:word]").with_node(&HOME_LIST),
        // Warps
        Command::new("warp <name:word>").with_node(&WARP_TP),
        Command::new("warp tp <name:word>").with_node(&WARP_TP),
        Command::new("warp set <name:word> [description:text]").with_node(&WARP_SET),
        Command::new("warp delete <name:word>").with_node(&WARP_DELETE_OWN),
        Command::new("warp edit <name:word> <description:text>").with_node(&WARP_EDIT_OWN),
        Command::new("warp list").with_node(&WARP_LIST),
        Command::new("setwarp <name:word> [description:text]").with_node(&WARP_SET),
        Command::new("delwarp <name:word>").with_node(&WARP_DELETE_OWN),
        Command::new("warps").with_node(&WARP_LIST),
        // RTP & Back
        Command::new("rtp [world:id] [player:player]").with_node(&RTP_USE),
        Command::new("back").with_node(&BACK_USE),
        Command::new("deathback").with_node(&BACK_DEATH),
    ]);
}

#[allow(clippy::too_many_arguments)]
pub fn run_mod_command(
    host: &mut dyn ServerHost,
    config_mgr: Option<&ConfigManager>,
    db: Option<&Database>,
    cache: &PositionCache,
    teleport: &TeleportModule,
    syncmatica: &SyncmaticaModule,
    event: &mut RunModCommandEvent<'_>,
) -> Flow {
    let Some(root_raw) = event.command.literals.first() else {
        return Flow::Continue;
    };
    let root = root_raw.trim_start_matches('/').to_ascii_lowercase();

    if root == "akai" {
        let cfg = config_mgr.map(|c| c.snapshot()).unwrap_or_default();
        let has_admin_perm = match event.source {
            CommandSource::Player { player, .. } => {
                let sub = event
                    .command
                    .literals
                    .get(1)
                    .map(|s| s.to_ascii_lowercase())
                    .unwrap_or_default();
                let node = if sub == "reload" {
                    &RELOAD
                } else if sub == "syncmatica"
                    && event
                        .command
                        .literals
                        .get(2)
                        .is_some_and(|s| s.eq_ignore_ascii_case("delete"))
                {
                    &SYNCMATICA_DELETE_ANY
                } else {
                    &ADMIN
                };
                permissions::is_op(host, *player, 2) || permissions::has_perm(host, *player, node)
            }
            _ => event.source.permission() >= PermissionLevel::Gamemasters,
        };

        let delete_target = if event
            .command
            .literals
            .get(1)
            .is_some_and(|s| s.eq_ignore_ascii_case("syncmatica"))
            && event
                .command
                .literals
                .get(2)
                .is_some_and(|s| s.eq_ignore_ascii_case("delete"))
        {
            event
                .command
                .argument("id")
                .and_then(|val| match val {
                    CommandArgumentValue::String(s) => Some(s.clone()),
                    _ => None,
                })
        } else {
            None
        };

        // Pre-resolve Syncmatica delete target before taking feedback sink so host stays unaliased.
        if let Some(ref target) = delete_target
            && has_admin_perm
        {
            let matched = resolve_placement_id(syncmatica, target);
            let mut fb = ServerFeedback(host);
            let prefix = &cfg.general.message_prefix;
            if let Some(full_id) = matched {
                let deleted = syncmatica.delete_placement(fb.0, &full_id);
                let msg = if deleted {
                    text::success(prefix, if is_zh() { format!("已删除共享投影 {full_id}。") } else { format!("Deleted shared placement {full_id}.") })
                } else {
                    text::error(prefix, if is_zh() { format!("删除投影 {full_id} 失败。") } else { format!("Failed deleting placement {full_id}.") })
                };
                send_source_feedback(&mut fb, event.source, msg);
            } else {
                send_source_feedback(
                    &mut fb,
                    event.source,
                    text::error(prefix, if is_zh() { format!("未找到匹配 '{target}' 的共享投影。") } else { format!("No placement matching '{target}'.") }),
                );
            }
            event.cancelled = true;
            return Flow::Cancel;
        }

        let mut fb = ServerFeedback(host);
        execute_akai_subcommand(
            event.source,
            event.command,
            has_admin_perm,
            config_mgr,
            db,
            cache,
            syncmatica,
            &cfg,
            &mut fb,
        );
        event.cancelled = true;
        return Flow::Cancel;
    }

    if !TELEPORT_ROOTS.contains(&root.as_str()) {
        return Flow::Continue;
    }

    let cfg = config_mgr.map(|c| c.snapshot()).unwrap_or_default();
    let prefix = &cfg.general.message_prefix;

    let caller = event.command.player().or_else(|| match event.source {
        CommandSource::Player { player, .. } => Some(*player),
        _ => None,
    });
    let Some(caller) = caller else {
        let _ = host
            .commands()
            .feedback(text::error(prefix, tr("该指令只能由玩家执行。", "This command can only be executed by a player.")));
        event.cancelled = true;
        return Flow::Cancel;
    };

    let Some(db) = db else {
        let _ = caller.tell(
            host,
            text::error(prefix, tr("Akai 数据库尚未初始化。", "Akai database is not initialized yet.")),
        );
        event.cancelled = true;
        return Flow::Cancel;
    };

    let owned_args = collect_command_args(host, event.command);
    let arg_refs: Vec<&str> = owned_args.iter().map(|s| s.as_str()).collect();
    if teleport.dispatch_command(host, db, cache, &cfg, caller, &root, &arg_refs) {
        event.cancelled = true;
        return Flow::Cancel;
    }
    Flow::Continue
}

#[allow(clippy::too_many_arguments)]
pub fn execute_akai_subcommand(
    source: &CommandSource,
    cmd: &CommandInvocation,
    has_permission: bool,
    config_mgr: Option<&ConfigManager>,
    db: Option<&Database>,
    cache: &PositionCache,
    syncmatica: &SyncmaticaModule,
    cfg: &AkaiConfig,
    feedback: &mut dyn CommandFeedback,
) {
    let prefix = &cfg.general.message_prefix;
    if !has_permission {
        send_source_feedback(
            feedback,
            source,
            text::error(prefix, tr("你没有权限执行此指令。", "You do not have permission to run this command.")),
        );
        return;
    }

    let sub1 = cmd
        .literals
        .get(1)
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_else(|| "status".to_string());
    let sub2 = cmd.literals.get(2).map(|s| s.to_ascii_lowercase());

    match sub1.as_str() {
        "status" => {
            let schema = db
                .and_then(|d| d.schema_version().ok())
                .map_or_else(|| tr("未初始化", "uninitialized").to_string(), |v| format!("v{v}"));
            let warp_count = cache.all_warp_names().len();
            let sync_count = syncmatica.placement_count();
            let summary = if is_zh() {
                format!(
                    "Akai 状态 | 快捷盒子={} 快捷村民={} TPA={} 家={} 地标={} RTP={} Servux={} 共享投影={} | 数据库={} 地标数={} 投影数={}",
                    on_off(cfg.quick_shulker.enabled),
                    on_off(cfg.quick_villager.enabled),
                    on_off(cfg.tpa.enabled),
                    on_off(cfg.home.enabled),
                    on_off(cfg.warp.enabled),
                    on_off(cfg.rtp.enabled),
                    on_off(cfg.servux.enabled),
                    on_off(cfg.syncmatica.enabled),
                    schema,
                    warp_count,
                    sync_count,
                )
            } else {
                format!(
                    "Akai status | QS={} QV={} TPA={} Home={} Warp={} RTP={} Servux={} Syncmatica={} | DB={} Warps={} Placements={}",
                    on_off(cfg.quick_shulker.enabled),
                    on_off(cfg.quick_villager.enabled),
                    on_off(cfg.tpa.enabled),
                    on_off(cfg.home.enabled),
                    on_off(cfg.warp.enabled),
                    on_off(cfg.rtp.enabled),
                    on_off(cfg.servux.enabled),
                    on_off(cfg.syncmatica.enabled),
                    schema,
                    warp_count,
                    sync_count,
                )
            };
            send_source_feedback(feedback, source, text::info(prefix, summary));
        }
        "reload" => {
            let Some(mgr) = config_mgr else {
                send_source_feedback(
                    feedback,
                    source,
                    text::error(prefix, tr("配置管理器尚未初始化。", "Config manager is not initialized yet.")),
                );
                return;
            };
            match mgr.reload() {
                Ok(_new_cfg) => {
                    if let Some(d) = db {
                        cache.reload_warps(d);
                    }
                    send_source_feedback(
                        feedback,
                        source,
                        text::success(prefix, tr("已重新加载 akai.toml 配置文件。", "Reloaded akai.toml configuration.")),
                    );
                }
                Err(err) => {
                    send_source_feedback(
                        feedback,
                        source,
                        text::error(prefix, if is_zh() { format!("重载失败（已保留原配置）：{err}") } else { format!("Reload failed (previous config kept): {err}") }),
                    );
                }
            }
        }
        "syncmatica" if sub2.as_deref() == Some("list") => {
            let list = syncmatica.list_placements();
            if list.is_empty() {
                send_source_feedback(feedback, source, text::info(prefix, tr("当前没有共享投影。", "No shared placements.")));
                return;
            }
            send_source_feedback(
                feedback,
                source,
                text::info(prefix, if is_zh() { format!("Syncmatica 共享投影列表（共 {} 个）：", list.len()) } else { format!("Shared Syncmatica placements ({}):", list.len()) }),
            );
            for p in list.iter().take(25) {
                let short_id: String = p.id.chars().take(8).collect();
                let line = format!(
                    " - [{short_id}] '{}' by {} @ {} [{},{},{}] ({} B)",
                    p.display_name,
                    p.owner_name,
                    p.dimension,
                    p.position[0],
                    p.position[1],
                    p.position[2],
                    p.file_size_bytes
                );
                send_source_feedback(feedback, source, text::info(prefix, line));
            }
        }
        _ => {
            send_source_feedback(
                feedback,
                source,
                text::warn(
                    prefix,
                    tr("用法：/akai <status|reload|syncmatica list|syncmatica delete <id>>", "Usage: /akai <status|reload|syncmatica list|syncmatica delete <id>>"),
                ),
            );
        }
    }
}

pub fn tab_complete(
    host: &mut dyn ServerHost,
    cache: &PositionCache,
    syncmatica: &SyncmaticaModule,
    event: &mut TabCompleteEvent<'_>,
) {
    let [start, end] = event.range;
    if start > end || end > event.command.len() || !event.command.is_char_boundary(start) || !event.command.is_char_boundary(end) {
        return;
    }

    let prefix = &event.command[start..end];
    let prefix_lower = prefix.to_ascii_lowercase();
    let before = event.command[..start].trim_start_matches('/');
    let tokens: Vec<String> = before
        .split_whitespace()
        .map(|t| t.to_ascii_lowercase())
        .collect();
    if tokens.is_empty() {
        return;
    }

    let root = tokens[0].as_str();
    let candidates: Vec<String> = match (root, tokens.get(1).map(|s| s.as_str()), tokens.get(2).map(|s| s.as_str())) {
        ("home", None, _)
        | ("delhome", None, _)
        | ("home", Some("tp"), None)
        | ("home", Some("delete"), None) => cache.home_names(event.player),
        ("warp", None, _) | ("warp", Some("tp"), None) => cache.all_warp_names(),
        ("delwarp", None, _) | ("warp", Some("delete"), None) | ("warp", Some("edit"), None) => {
            let can_manage_any = host.player(event.player).is_some_and(|p| {
                permissions::is_op(host, p, 2)
                    || permissions::has_perm(host, p, &WARP_DELETE_ANY)
                    || permissions::has_perm(host, p, &WARP_EDIT_ANY)
            });
            if can_manage_any {
                cache.all_warp_names()
            } else {
                cache.owned_warp_names(event.player)
            }
        }
        ("rtp", None, _) => host
            .levels()
            .list_levels()
            .into_iter()
            .filter_map(|lvl| lvl.dimension().id(host))
            .collect(),
        ("tpaccept" | "tpyes" | "tpdeny" | "tpno" | "tpacancel", None, _) => host
            .players()
            .server_players()
            .into_iter()
            .filter_map(|p| p.name(host))
            .collect(),
        ("akai", Some("syncmatica"), Some("delete")) => syncmatica
            .list_placements()
            .into_iter()
            .map(|p| p.id)
            .collect(),
        _ => Vec::new(),
    };

    for candidate in candidates {
        if candidate.to_ascii_lowercase().starts_with(&prefix_lower)
            && !event.suggestions.iter().any(|s| s.text == candidate)
        {
            event.suggestions.push(Suggestion::new((start, end), candidate));
        }
    }
}

fn collect_command_args(host: &dyn ServerHost, cmd: &CommandInvocation) -> Vec<String> {
    let mut out = Vec::with_capacity(cmd.literals.len().saturating_sub(1) + cmd.arguments.len());
    for lit in cmd.literals.iter().skip(1) {
        out.push(lit.clone());
    }
    for arg in &cmd.arguments {
        match &arg.value {
            CommandArgumentValue::String(s) => out.push(s.clone()),
            CommandArgumentValue::Id(id) => out.push(id.to_string()),
            CommandArgumentValue::Integer(v) => out.push(v.to_string()),
            CommandArgumentValue::Number(v) => out.push(v.to_string()),
            CommandArgumentValue::Boolean(b) => out.push(b.to_string()),
            CommandArgumentValue::Player(p) => {
                if let Some(name) = p.name(host) {
                    out.push(name);
                }
            }
            _ => {}
        }
    }
    out
}

fn resolve_placement_id(syncmatica: &SyncmaticaModule, query: &str) -> Option<String> {
    let placements = syncmatica.list_placements();
    if let Some(exact) = placements.iter().find(|p| p.id.eq_ignore_ascii_case(query)) {
        return Some(exact.id.clone());
    }
    let mut prefix_matches = placements
        .iter()
        .filter(|p| p.id.to_ascii_lowercase().starts_with(&query.to_ascii_lowercase()));
    let first = prefix_matches.next()?;
    if prefix_matches.next().is_some() {
        return None;
    }
    Some(first.id.clone())
}

fn send_source_feedback(fb: &mut dyn CommandFeedback, source: &CommandSource, line: Text) {
    match source {
        CommandSource::Player { player, .. } => fb.tell_player(*player, line),
        _ => fb.feedback_console(line),
    }
}

fn on_off(enabled: bool) -> &'static str {
    if enabled { "ON" } else { "OFF" }
}
