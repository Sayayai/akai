use std::sync::Arc;

use mod_api::{
    Command, CommandArgumentError, CommandArgumentKind, CommandArgumentType, CommandArgumentValue,
    CommandInvocation, CommandSender, CommandSource, CommandSuggestion, Flow, PermissionLevel,
    PlayerRef, RegisterNodeCommandsEvent, Registrar, RunModCommandEvent, ServerHost, Suggestion,
    TabCompleteEvent, Text,
};

use crate::config::{AkaiConfig, ConfigManager};
use crate::db::{Database, PositionCache};
use crate::modules::networks::NetworksModule;
use crate::modules::syncmatica::SyncmaticaModule;
use crate::modules::teleport::TeleportModule;
use crate::permissions::{
    self, ADMIN, BACK_DEATH, BACK_USE, HOME_DELETE, HOME_LIST, HOME_SET, HOME_TP, RELOAD,
    RTP_USE, NETWORKS_ADMIN, NETWORKS_USE, SYNCMATICA_DELETE_ANY, TPACANCEL_USE, TPACCEPT_USE, TPAHERE_USE, TPA_USE,
    TPDENY_USE, TPTOGGLE_USE, WARP_DELETE_ANY, WARP_DELETE_OWN, WARP_EDIT_ANY, WARP_EDIT_OWN,
    WARP_LIST, WARP_SET, WARP_TP,
};
use crate::util::{i18n, text};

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

/// Custom Brigadier argument type for a player's home names.
/// Registering it causes Horizon to send `minecraft:ask_server` in the client's command tree so
/// typing `/home h` immediately requests and displays completions from the server.
pub struct HomeNameArgument {
    cache: Arc<PositionCache>,
}

impl HomeNameArgument {
    pub fn new(cache: Arc<PositionCache>) -> Self {
        Self { cache }
    }
}

impl CommandArgumentType for HomeNameArgument {
    fn kind(&self) -> CommandArgumentKind {
        CommandArgumentKind::Word
    }

    fn parse(&self, input: &str) -> Result<String, CommandArgumentError> {
        if input.is_empty() {
            return Err(CommandArgumentError::new(Text::literal("home name cannot be empty")));
        }
        Ok(input.to_owned())
    }

    fn suggest(&self, sender: Option<&CommandSender>, prefix: &str) -> Vec<CommandSuggestion> {
        let Some(sender) = sender else {
            return Vec::new();
        };
        let prefix_lower = prefix.to_ascii_lowercase();
        self.cache
            .home_names(sender.uuid())
            .into_iter()
            .filter(|name| name.to_ascii_lowercase().starts_with(&prefix_lower))
            .map(CommandSuggestion::new)
            .collect()
    }
}

/// Custom Brigadier argument type for public warp names (`ask_server`).
pub struct WarpNameArgument {
    cache: Arc<PositionCache>,
}

impl WarpNameArgument {
    pub fn new(cache: Arc<PositionCache>) -> Self {
        Self { cache }
    }
}

impl CommandArgumentType for WarpNameArgument {
    fn kind(&self) -> CommandArgumentKind {
        CommandArgumentKind::Word
    }

    fn parse(&self, input: &str) -> Result<String, CommandArgumentError> {
        if input.is_empty() {
            return Err(CommandArgumentError::new(Text::literal("warp name cannot be empty")));
        }
        Ok(input.to_owned())
    }

    fn suggest(&self, _sender: Option<&CommandSender>, prefix: &str) -> Vec<CommandSuggestion> {
        let prefix_lower = prefix.to_ascii_lowercase();
        self.cache
            .all_warp_names()
            .into_iter()
            .filter(|name| name.to_ascii_lowercase().starts_with(&prefix_lower))
            .map(CommandSuggestion::new)
            .collect()
    }
}

/// Custom Brigadier argument type for warps a player is allowed to manage (own warps, or all for OP).
pub struct ManagedWarpNameArgument {
    cache: Arc<PositionCache>,
}

impl ManagedWarpNameArgument {
    pub fn new(cache: Arc<PositionCache>) -> Self {
        Self { cache }
    }
}

impl CommandArgumentType for ManagedWarpNameArgument {
    fn kind(&self) -> CommandArgumentKind {
        CommandArgumentKind::Word
    }

    fn parse(&self, input: &str) -> Result<String, CommandArgumentError> {
        if input.is_empty() {
            return Err(CommandArgumentError::new(Text::literal("warp name cannot be empty")));
        }
        Ok(input.to_owned())
    }

    fn suggest(&self, sender: Option<&CommandSender>, prefix: &str) -> Vec<CommandSuggestion> {
        let prefix_lower = prefix.to_ascii_lowercase();
        let names = match sender {
            Some(s) if s.permission() >= PermissionLevel::Gamemasters => self.cache.all_warp_names(),
            Some(s) => self.cache.owned_warp_names(s.uuid()),
            None => Vec::new(),
        };
        names
            .into_iter()
            .filter(|name| name.to_ascii_lowercase().starts_with(&prefix_lower))
            .map(CommandSuggestion::new)
            .collect()
    }
}

/// Custom Brigadier argument type for shared Syncmatica placement IDs (`ask_server`).
pub struct SyncmaticaIdArgument {
    syncmatica: Arc<SyncmaticaModule>,
}

impl SyncmaticaIdArgument {
    pub fn new(syncmatica: Arc<SyncmaticaModule>) -> Self {
        Self { syncmatica }
    }
}

impl CommandArgumentType for SyncmaticaIdArgument {
    fn kind(&self) -> CommandArgumentKind {
        CommandArgumentKind::Word
    }

    fn parse(&self, input: &str) -> Result<String, CommandArgumentError> {
        if input.is_empty() {
            return Err(CommandArgumentError::new(Text::literal("placement id cannot be empty")));
        }
        Ok(input.to_owned())
    }

    fn suggest(&self, sender: Option<&CommandSender>, prefix: &str) -> Vec<CommandSuggestion> {
        let Some(s) = sender else {
            return Vec::new();
        };
        if s.permission() < PermissionLevel::Gamemasters {
            return Vec::new();
        }
        let prefix_lower = prefix.to_ascii_lowercase();
        self.syncmatica
            .list_placements()
            .into_iter()
            .map(|p| p.id)
            .filter(|id| id.to_ascii_lowercase().starts_with(&prefix_lower))
            .map(CommandSuggestion::new)
            .collect()
    }
}

/// Registers Akai's server-suggested command argument types during `Hooks::register`.
pub fn register_command_arguments(
    r: &mut dyn Registrar,
    cache: Arc<PositionCache>,
    syncmatica: Arc<SyncmaticaModule>,
) {
    r.register_command_argument("home_name", HomeNameArgument::new(Arc::clone(&cache)));
    r.register_command_argument("warp_name", WarpNameArgument::new(Arc::clone(&cache)));
    r.register_command_argument("managed_warp_name", ManagedWarpNameArgument::new(cache));
    r.register_command_argument("syncmatica_id", SyncmaticaIdArgument::new(syncmatica));
}

pub fn register_node_commands(event: &mut RegisterNodeCommandsEvent<'_>, cfg: &AkaiConfig) {
    // Suite admin commands are always registered so admins can inspect status and hot-reload.
    event.commands.extend([
        Command::op("akai status", 2).with_node(&ADMIN),
        Command::op("akai reload", 2).with_node(&RELOAD),
    ]);

    if cfg.syncmatica.enabled {
        event.commands.extend([
            Command::op("akai syncmatica list", 2).with_node(&ADMIN),
            Command::op("akai syncmatica delete <id:akai:syncmatica_id>", 2)
                .with_node(&SYNCMATICA_DELETE_ANY),
        ]);
    }

    if cfg.networks.enabled {
        event.commands.extend([
            Command::new("networks [args:text]").with_node(&NETWORKS_USE),
            Command::new("ntw [args:text]").with_node(&NETWORKS_USE),
            Command::new("netex [args:text]").with_node(&NETWORKS_USE),
            Command::op("akai networks [args:text]", 2).with_node(&NETWORKS_ADMIN),
        ]);
    }

    if !cfg.teleport_common.enabled {
        return;
    }

    if cfg.tpa.enabled {
        event.commands.extend([
            Command::new("tpa <player:player>").with_node(&TPA_USE),
            Command::new("tpahere <player:player>").with_node(&TPAHERE_USE),
            Command::new("tpaccept [player:word]").with_node(&TPACCEPT_USE),
            Command::new("tpyes [player:word]").with_node(&TPACCEPT_USE),
            Command::new("tpdeny [player:word]").with_node(&TPDENY_USE),
            Command::new("tpno [player:word]").with_node(&TPDENY_USE),
            Command::new("tpacancel [player:word]").with_node(&TPACANCEL_USE),
            Command::new("tptoggle").with_node(&TPTOGGLE_USE),
        ]);
    }

    if cfg.home.enabled {
        event.commands.extend([
            Command::new("home [name:akai:home_name]").with_node(&HOME_TP),
            Command::new("home tp [name:akai:home_name]").with_node(&HOME_TP),
            Command::new("home set [name:word]").with_node(&HOME_SET),
            Command::new("home delete <name:akai:home_name>").with_node(&HOME_DELETE),
            Command::new("home list [player:word]").with_node(&HOME_LIST),
            Command::new("sethome [name:word]").with_node(&HOME_SET),
            Command::new("delhome <name:akai:home_name>").with_node(&HOME_DELETE),
            Command::new("homes [player:word]").with_node(&HOME_LIST),
        ]);
    }

    if cfg.warp.enabled {
        event.commands.extend([
            Command::new("warp <name:akai:warp_name>").with_node(&WARP_TP),
            Command::new("warp tp <name:akai:warp_name>").with_node(&WARP_TP),
            Command::new("warp set <name:word> [description:text]").with_node(&WARP_SET),
            Command::new("warp delete <name:akai:managed_warp_name>").with_node(&WARP_DELETE_OWN),
            Command::new("warp edit <name:akai:managed_warp_name> <description:text>")
                .with_node(&WARP_EDIT_OWN),
            Command::new("warp list").with_node(&WARP_LIST),
            Command::new("setwarp <name:word> [description:text]").with_node(&WARP_SET),
            Command::new("delwarp <name:akai:managed_warp_name>").with_node(&WARP_DELETE_OWN),
            Command::new("warps").with_node(&WARP_LIST),
        ]);
    }

    if cfg.rtp.enabled {
        event
            .commands
            .push(Command::new("rtp [world:id] [player:player]").with_node(&RTP_USE));
    }

    if cfg.teleport_common.enable_back {
        event.commands.extend([
            Command::new("back").with_node(&BACK_USE),
            Command::new("deathback").with_node(&BACK_DEATH),
        ]);
    }
}

#[allow(clippy::too_many_arguments)]
pub fn run_mod_command(
    host: &mut dyn ServerHost,
    config_mgr: Option<&ConfigManager>,
    db: Option<&Database>,
    cache: &PositionCache,
    teleport: &TeleportModule,
    syncmatica: &SyncmaticaModule,
    networks: &NetworksModule,
    event: &mut RunModCommandEvent<'_>,
) -> Flow {
    let Some(root_raw) = event.command.literals.first() else {
        return Flow::Continue;
    };
    let root = root_raw.trim_start_matches('/').to_ascii_lowercase();

    if matches!(root.as_str(), "networks" | "ntw" | "netex") {
        let cfg = config_mgr.map(|c| c.snapshot()).unwrap_or_default();
        let mut tokens: Vec<String> = event.command.literals.iter().skip(1).cloned().collect();
        for arg in &event.command.arguments {
            if let CommandArgumentValue::String(s) = &arg.value {
                tokens.extend(s.split_whitespace().map(|w| w.to_string()));
            }
        }
        networks.handle_command(host, event.source, &tokens, &cfg);
        event.cancelled = true;
        return Flow::Cancel;
    }

    if root == "akai" && event.command.literals.get(1).is_some_and(|s| s.eq_ignore_ascii_case("networks")) {
        let cfg = config_mgr.map(|c| c.snapshot()).unwrap_or_default();
        let mut tokens: Vec<String> = event.command.literals.iter().skip(2).cloned().collect();
        for arg in &event.command.arguments {
            if let CommandArgumentValue::String(s) = &arg.value {
                tokens.extend(s.split_whitespace().map(|w| w.to_string()));
            }
        }
        networks.handle_command(host, event.source, &tokens, &cfg);
        event.cancelled = true;
        return Flow::Cancel;
    }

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
                permissions::has_perm(host, *player, node)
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
                    CommandArgumentValue::String(s)
                    | CommandArgumentValue::Custom { value: s, .. } => Some(s.clone()),
                    _ => None,
                })
        } else {
            None
        };

        // Pre-resolve Syncmatica delete target before taking feedback sink so host stays unaliased.
        if let Some(ref target) = delete_target
            && has_admin_perm
            && cfg.syncmatica.enabled
        {
            let matched = resolve_placement_id(syncmatica, target);
            let mut fb = ServerFeedback(host);
            let prefix = &cfg.general.message_prefix;
            if let Some(full_id) = matched {
                let deleted = syncmatica.delete_placement(fb.0, &full_id);
                let msg = if deleted {
                    text::success(
                        prefix,
                        i18n::fmt_for_source(
                            event.source,
                            "commands.syncmatica_deleted",
                            &[("id", &full_id)],
                        ),
                    )
                } else {
                    text::error(
                        prefix,
                        i18n::fmt_for_source(
                            event.source,
                            "commands.syncmatica_delete_failed",
                            &[("id", &full_id)],
                        ),
                    )
                };
                send_source_feedback(&mut fb, event.source, msg);
            } else {
                send_source_feedback(
                    &mut fb,
                    event.source,
                    text::error(
                        prefix,
                        i18n::fmt_for_source(
                            event.source,
                            "commands.syncmatica_not_found",
                            &[("target", target)],
                        ),
                    ),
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
        if event
            .command
            .literals
            .get(1)
            .is_some_and(|s| s.eq_ignore_ascii_case("reload"))
            && let Some(mgr) = config_mgr
        {
            networks.on_config_reloaded(&mgr.snapshot().networks);
        }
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
            .feedback(text::error(prefix, &i18n::get("common.player_only")));
        event.cancelled = true;
        return Flow::Cancel;
    };

    let Some(db) = db else {
        let _ = caller.tell(
            host,
            text::error(
                prefix,
                &i18n::get_for_player(caller.uuid(), "common.db_uninitialized"),
            ),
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
            text::error(prefix, &i18n::get_for_source(source, "commands.no_permission")),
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
                .map_or_else(
                    || i18n::get_for_source(source, "common.uninitialized"),
                    |v| format!("v{v}"),
                );
            let warp_count = cache.warp_count().to_string();
            let sync_count = syncmatica.placement_count().to_string();
            let summary = i18n::fmt_for_source(
                source,
                "commands.status_summary",
                &[
                    ("qs", on_off(cfg.quick_shulker.enabled)),
                    ("qv", on_off(cfg.quick_villager.enabled)),
                    ("tpa", on_off(cfg.teleport_common.enabled && cfg.tpa.enabled)),
                    ("home", on_off(cfg.teleport_common.enabled && cfg.home.enabled)),
                    ("warp", on_off(cfg.teleport_common.enabled && cfg.warp.enabled)),
                    ("rtp", on_off(cfg.teleport_common.enabled && cfg.rtp.enabled)),
                    ("info", on_off(cfg.info.enabled)),
                    ("servux", on_off(cfg.servux.enabled)),
                    ("syncmatica", on_off(cfg.syncmatica.enabled)),
                    ("networks", on_off(cfg.networks.enabled)),
                    ("schema", &schema),
                    ("warps", &warp_count),
                    ("placements", &sync_count),
                ],
            );
            send_source_feedback(feedback, source, text::info(prefix, summary));
        }
        "reload" => {
            let Some(mgr) = config_mgr else {
                send_source_feedback(
                    feedback,
                    source,
                    text::error(
                        prefix,
                        &i18n::get_for_source(source, "commands.config_uninitialized"),
                    ),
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
                        text::success(
                            prefix,
                            &i18n::get_for_source(source, "commands.reload_success"),
                        ),
                    );
                }
                Err(err) => {
                    send_source_feedback(
                        feedback,
                        source,
                        text::error(
                            prefix,
                            i18n::fmt_for_source(
                                source,
                                "commands.reload_failed",
                                &[("err", &err)],
                            ),
                        ),
                    );
                }
            }
        }
        "syncmatica" if sub2.as_deref() == Some("list") => {
            let list = syncmatica.list_placements();
            if list.is_empty() {
                send_source_feedback(
                    feedback,
                    source,
                    text::info(
                        prefix,
                        &i18n::get_for_source(source, "commands.syncmatica_empty"),
                    ),
                );
                return;
            }
            let count_str = list.len().to_string();
            send_source_feedback(
                feedback,
                source,
                text::info(
                    prefix,
                    i18n::fmt_for_source(
                        source,
                        "commands.syncmatica_list_header",
                        &[("count", &count_str)],
                    ),
                ),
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
                text::warn(prefix, &i18n::get_for_source(source, "commands.usage")),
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
    if start > end
        || end > event.command.len()
        || !event.command.is_char_boundary(start)
        || !event.command.is_char_boundary(end)
    {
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
    let candidates: Vec<String> = match (
        root,
        tokens.get(1).map(|s| s.as_str()),
        tokens.get(2).map(|s| s.as_str()),
    ) {
        ("home", None, _)
        | ("delhome", None, _)
        | ("home", Some("tp"), None)
        | ("home", Some("delete"), None) => cache.home_names(event.player),
        ("warp", None, _) | ("warp", Some("tp"), None) => cache.all_warp_names(),
        ("delwarp", None, _) | ("warp", Some("delete"), None) => {
            let can_delete_any = host
                .player(event.player)
                .is_some_and(|p| permissions::has_perm(host, p, &WARP_DELETE_ANY));
            if can_delete_any {
                cache.all_warp_names()
            } else {
                cache.owned_warp_names(event.player)
            }
        }
        ("warp", Some("edit"), None) => {
            let can_edit_any = host
                .player(event.player)
                .is_some_and(|p| permissions::has_perm(host, p, &WARP_EDIT_ANY));
            if can_edit_any {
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
        ("akai", Some("syncmatica"), Some("delete")) => {
            let allowed = host
                .player(event.player)
                .is_some_and(|p| permissions::has_perm(host, p, &SYNCMATICA_DELETE_ANY));
            if allowed {
                syncmatica
                    .list_placements()
                    .into_iter()
                    .map(|p| p.id)
                    .collect()
            } else {
                Vec::new()
            }
        }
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

pub fn collect_command_args(host: &dyn ServerHost, cmd: &CommandInvocation) -> Vec<String> {
    let mut out = Vec::with_capacity(cmd.literals.len().saturating_sub(1) + cmd.arguments.len());
    for lit in cmd.literals.iter().skip(1) {
        out.push(lit.clone());
    }
    for arg in &cmd.arguments {
        match &arg.value {
            CommandArgumentValue::String(s)
            | CommandArgumentValue::Custom { value: s, .. } => out.push(s.clone()),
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
