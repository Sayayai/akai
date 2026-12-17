use serde::{Deserialize, Serialize};

use super::gui::GuiKind;
use super::tools::NetworkStatsSummary;
use super::types::{BlockCoord, CraftType};

/// Root command aliases recognized by `parse_command_line` / `parse_command_tokens`.
pub const NETWORKS_COMMAND_ALIASES: &[&str] = &["networks", "ntw", "netex"];

/// Subcommands available to regular players.
pub const PLAYER_SUBCOMMANDS: &[&str] = &[
    "help",
    "guide",
    "craft",
    "workbench",
    "status",
    "list",
    "inspect",
    "storage",
];

/// Additional subcommands requiring OP / admin permission.
pub const ADMIN_SUBCOMMANDS: &[&str] = &["give", "clearcache", "debug", "reload"];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StorageSubcommand {
    Info,
    Add { amount: i64 },
    Reduce { amount: i64 },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NetworksCommand {
    Help,
    Guide,
    Craft,
    Status,
    Give {
        item_id: String,
        amount: i32,
        target_player: Option<String>,
    },
    List {
        category: Option<String>,
    },
    Inspect,
    Storage(StorageSubcommand),
    ClearCache,
    Debug {
        enabled: Option<bool>,
    },
    Reload,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandParseError {
    pub i18n_key: &'static str,
    pub args: Vec<(String, String)>,
}

impl CommandParseError {
    pub fn new(i18n_key: &'static str) -> Self {
        Self {
            i18n_key,
            args: Vec::new(),
        }
    }

    pub fn with_arg(mut self, k: impl Into<String>, v: impl Into<String>) -> Self {
        self.args.push((k.into(), v.into()));
        self
    }
}

/// Parses a full command line such as:
/// - `/networks guide`
/// - `/ntw give NTW_CONTROLLER 1 Alice`
/// - `/netex debug on`
/// - `/akai networks status`
pub fn parse_command_line(line: &str) -> Result<NetworksCommand, CommandParseError> {
    let trimmed = line.trim().trim_start_matches('/');
    let tokens: Vec<&str> = trimmed.split_whitespace().collect();
    parse_command_tokens(&tokens)
}

/// Parses tokenized command arguments (with or without leading root alias / `akai networks`).
pub fn parse_command_tokens(tokens: &[&str]) -> Result<NetworksCommand, CommandParseError> {
    if tokens.is_empty() {
        return Ok(NetworksCommand::Help);
    }

    let rest = if tokens[0].eq_ignore_ascii_case("akai") {
        if tokens.len() >= 2
            && NETWORKS_COMMAND_ALIASES
                .iter()
                .any(|a| tokens[1].eq_ignore_ascii_case(a))
        {
            &tokens[2..]
        } else {
            return Err(CommandParseError::new("networks.cmd.usage"));
        }
    } else if NETWORKS_COMMAND_ALIASES
        .iter()
        .any(|a| tokens[0].eq_ignore_ascii_case(a))
    {
        &tokens[1..]
    } else {
        tokens
    };

    if rest.is_empty() {
        return Ok(NetworksCommand::Help);
    }

    let sub = rest[0].to_ascii_lowercase();
    let args = &rest[1..];

    match sub.as_str() {
        "help" | "?" => Ok(NetworksCommand::Help),
        "guide" | "book" => Ok(NetworksCommand::Guide),
        "craft" | "workbench" | "wb" => Ok(NetworksCommand::Craft),
        "status" | "stats" => Ok(NetworksCommand::Status),
        "give" => {
            let Some(&item_id) = args.first() else {
                return Err(CommandParseError::new("networks.cmd.give_usage"));
            };
            let amount = if let Some(&amt_str) = args.get(1) {
                match amt_str.parse::<i32>() {
                    Ok(v) if (1..=2304).contains(&v) => v,
                    _ => {
                        return Err(CommandParseError::new("networks.error.invalid_amount")
                            .with_arg("max", "2304"));
                    }
                }
            } else {
                1
            };
            let target_player = args.get(2).map(|s| (*s).to_string());
            Ok(NetworksCommand::Give {
                item_id: item_id.to_ascii_uppercase(),
                amount,
                target_player,
            })
        }
        "list" => {
            let category = args.first().map(|s| s.to_ascii_lowercase());
            Ok(NetworksCommand::List { category })
        }
        "inspect" => Ok(NetworksCommand::Inspect),
        "storage" => {
            let Some(&action) = args.first() else {
                return Ok(NetworksCommand::Storage(StorageSubcommand::Info));
            };
            match action.to_ascii_lowercase().as_str() {
                "info" => Ok(NetworksCommand::Storage(StorageSubcommand::Info)),
                "add" => {
                    let Some(&amt_str) = args.get(1) else {
                        return Err(CommandParseError::new("networks.cmd.storage_usage"));
                    };
                    let Ok(amount) = amt_str.parse::<i64>() else {
                        return Err(CommandParseError::new("networks.error.invalid_amount")
                            .with_arg("max", i64::MAX.to_string()));
                    };
                    if amount <= 0 {
                        return Err(CommandParseError::new("networks.error.invalid_amount")
                            .with_arg("max", i64::MAX.to_string()));
                    }
                    Ok(NetworksCommand::Storage(StorageSubcommand::Add { amount }))
                }
                "reduce" | "remove" | "sub" => {
                    let Some(&amt_str) = args.get(1) else {
                        return Err(CommandParseError::new("networks.cmd.storage_usage"));
                    };
                    let Ok(amount) = amt_str.parse::<i64>() else {
                        return Err(CommandParseError::new("networks.error.invalid_amount")
                            .with_arg("max", i64::MAX.to_string()));
                    };
                    if amount <= 0 {
                        return Err(CommandParseError::new("networks.error.invalid_amount")
                            .with_arg("max", i64::MAX.to_string()));
                    }
                    Ok(NetworksCommand::Storage(StorageSubcommand::Reduce {
                        amount,
                    }))
                }
                _ => Err(CommandParseError::new("networks.cmd.storage_usage")),
            }
        }
        "clearcache" | "clear_cache" => Ok(NetworksCommand::ClearCache),
        "debug" => {
            let enabled = match args.first().map(|s| s.to_ascii_lowercase()).as_deref() {
                Some("on" | "true" | "1" | "enable") => Some(true),
                Some("off" | "false" | "0" | "disable") => Some(false),
                None => None,
                Some(_) => return Err(CommandParseError::new("networks.cmd.usage")),
            };
            Ok(NetworksCommand::Debug { enabled })
        }
        "reload" => Ok(NetworksCommand::Reload),
        _ => Err(
            CommandParseError::new("networks.cmd.unknown_subcommand").with_arg("sub", sub),
        ),
    }
}

// ---------------------------------------------------------------------------
// Command Execution Context & Outcomes (Decoupled from mod_api)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct RuntimeStatusSnapshot {
    pub network_count: usize,
    pub total_nodes: usize,
    pub open_gui_sessions: usize,
    pub debug_enabled: bool,
    pub cached_entries: usize,
}

#[derive(Clone, Debug)]
pub struct TargetedStorageSnapshot {
    pub coord: BlockCoord,
    pub item_label: String,
    pub amount: i64,
    pub limit: i64,
    pub locked: bool,
    pub void_excess: bool,
}

#[derive(Clone, Debug)]
pub struct CatalogItemInfo {
    pub item_id: String,
    pub category: String,
}

#[derive(Clone, Debug)]
pub struct CommandContext {
    pub sender_uuid: Option<u128>,
    pub sender_name: String,
    pub is_op: bool,
    pub status: RuntimeStatusSnapshot,
    pub registered_items: Vec<CatalogItemInfo>,
    pub inspected_network: Option<NetworkStatsSummary>,
    pub targeted_storage: Option<TargetedStorageSnapshot>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandMessage {
    pub i18n_key: &'static str,
    pub args: Vec<(String, String)>,
}

impl CommandMessage {
    pub fn new(i18n_key: &'static str) -> Self {
        Self {
            i18n_key,
            args: Vec::new(),
        }
    }

    pub fn with_arg(mut self, k: impl Into<String>, v: impl Into<String>) -> Self {
        self.args.push((k.into(), v.into()));
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandAction {
    OpenGui {
        player_uuid: u128,
        gui: GuiKind,
    },
    OpenWorkbench {
        player_uuid: u128,
        craft_type: CraftType,
    },
    GiveItem {
        target_player: String,
        item_id: String,
        amount: i32,
    },
    ModifyStorage {
        coord: BlockCoord,
        delta: i64,
    },
    ClearAllCaches,
    SetDebugMode {
        enabled: bool,
    },
    ReloadConfig,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CommandOutcome {
    pub success: bool,
    pub messages: Vec<CommandMessage>,
    pub actions: Vec<CommandAction>,
}

impl CommandOutcome {
    fn ok_msg(msg: CommandMessage) -> Self {
        Self {
            success: true,
            messages: vec![msg],
            actions: Vec::new(),
        }
    }

    fn err_msg(msg: CommandMessage) -> Self {
        Self {
            success: false,
            messages: vec![msg],
            actions: Vec::new(),
        }
    }

    fn with_action(mut self, action: CommandAction) -> Self {
        self.actions.push(action);
        self
    }
}

/// Executes a parsed `NetworksCommand` against a read-only `CommandContext`, returning
/// localized messages and host actions for `networks/mod.rs` to apply.
pub fn execute_command(cmd: NetworksCommand, ctx: &CommandContext) -> CommandOutcome {
    match cmd {
        NetworksCommand::Help => CommandOutcome {
            success: true,
            messages: vec![
                CommandMessage::new("networks.cmd.help_header"),
                CommandMessage::new("networks.cmd.help_help"),
                CommandMessage::new("networks.cmd.help_guide"),
                CommandMessage::new("networks.cmd.help_craft"),
                CommandMessage::new("networks.cmd.help_status"),
                CommandMessage::new("networks.cmd.help_list"),
                CommandMessage::new("networks.cmd.help_inspect"),
                CommandMessage::new("networks.cmd.help_storage"),
                CommandMessage::new("networks.cmd.help_give"),
                CommandMessage::new("networks.cmd.help_clearcache"),
                CommandMessage::new("networks.cmd.help_debug"),
                CommandMessage::new("networks.cmd.help_reload"),
            ],
            actions: Vec::new(),
        },

        NetworksCommand::Guide => {
            let Some(player_uuid) = ctx.sender_uuid else {
                return CommandOutcome::err_msg(CommandMessage::new("networks.error.player_only"));
            };
            CommandOutcome::ok_msg(CommandMessage::new("networks.cmd.guide_opened")).with_action(
                CommandAction::OpenGui {
                    player_uuid,
                    gui: GuiKind::ExpansionGuide {
                        category_index: 0,
                        page: 0,
                        viewing_recipe_for: None,
                    },
                },
            )
        }

        NetworksCommand::Craft => {
            let Some(player_uuid) = ctx.sender_uuid else {
                return CommandOutcome::err_msg(CommandMessage::new("networks.error.player_only"));
            };
            CommandOutcome::ok_msg(CommandMessage::new("networks.cmd.craft_opened")).with_action(
                CommandAction::OpenWorkbench {
                    player_uuid,
                    craft_type: CraftType::EnhancedCraftingTable,
                },
            )
        }

        NetworksCommand::Status => CommandOutcome::ok_msg(
            CommandMessage::new("networks.cmd.status_summary")
                .with_arg("networks", ctx.status.network_count.to_string())
                .with_arg("nodes", ctx.status.total_nodes.to_string())
                .with_arg("sessions", ctx.status.open_gui_sessions.to_string())
                .with_arg(
                    "debug",
                    if ctx.status.debug_enabled { "ON" } else { "OFF" },
                ),
        ),

        NetworksCommand::Give {
            item_id,
            amount,
            target_player,
        } => {
            if !ctx.is_op {
                return CommandOutcome::err_msg(CommandMessage::new(
                    "networks.error.no_permission",
                ));
            }
            let exists = ctx
                .registered_items
                .iter()
                .any(|i| i.item_id.eq_ignore_ascii_case(&item_id));
            if !exists {
                return CommandOutcome::err_msg(
                    CommandMessage::new("networks.error.invalid_item_id")
                        .with_arg("item_id", item_id),
                );
            }
            let target = match target_player {
                Some(p) => p,
                None if ctx.sender_uuid.is_some() => ctx.sender_name.clone(),
                None => {
                    return CommandOutcome::err_msg(CommandMessage::new("networks.cmd.give_usage"));
                }
            };
            CommandOutcome::ok_msg(
                CommandMessage::new("networks.cmd.give_success")
                    .with_arg("player", target.clone())
                    .with_arg("amount", amount.to_string())
                    .with_arg("item_id", item_id.clone()),
            )
            .with_action(CommandAction::GiveItem {
                target_player: target,
                item_id,
                amount,
            })
        }

        NetworksCommand::List { category } => {
            let matched: Vec<&str> = ctx
                .registered_items
                .iter()
                .filter(|item| match &category {
                    Some(cat) => item.category.eq_ignore_ascii_case(cat),
                    None => true,
                })
                .map(|i| i.item_id.as_str())
                .collect();

            if matched.is_empty() {
                return CommandOutcome::ok_msg(CommandMessage::new("networks.cmd.list_empty"));
            }

            let cat_label = category.unwrap_or_else(|| "all".to_string());
            CommandOutcome::ok_msg(
                CommandMessage::new("networks.cmd.list_header")
                    .with_arg("category", cat_label)
                    .with_arg("count", matched.len().to_string())
                    .with_arg("items", matched.join(", ")),
            )
        }

        NetworksCommand::Inspect => {
            if ctx.sender_uuid.is_none() {
                return CommandOutcome::err_msg(CommandMessage::new("networks.error.player_only"));
            }
            let Some(stats) = &ctx.inspected_network else {
                return CommandOutcome::err_msg(CommandMessage::new("networks.cmd.inspect_none"));
            };
            CommandOutcome {
                success: true,
                messages: vec![
                    CommandMessage::new("networks.cmd.inspect_header")
                        .with_arg("coord", stats.controller.key_string()),
                    CommandMessage::new("networks.cmd.inspect_body")
                        .with_arg("nodes", stats.node_count.to_string())
                        .with_arg("max_nodes", stats.max_nodes.to_string())
                        .with_arg("power", stats.power_stored.to_string())
                        .with_arg("capacity", stats.power_capacity.to_string())
                        .with_arg("quantum", stats.quantum_count.to_string())
                        .with_arg("drawers", stats.drawer_count.to_string())
                        .with_arg("drives", stats.drive_count.to_string()),
                ],
                actions: Vec::new(),
            }
        }

        NetworksCommand::Storage(sub) => {
            if ctx.sender_uuid.is_none() {
                return CommandOutcome::err_msg(CommandMessage::new("networks.error.player_only"));
            }
            let Some(storage) = &ctx.targeted_storage else {
                return CommandOutcome::err_msg(CommandMessage::new("networks.error.not_a_storage"));
            };

            match sub {
                StorageSubcommand::Info => CommandOutcome::ok_msg(
                    CommandMessage::new("networks.cmd.storage_info")
                        .with_arg("coord", storage.coord.key_string())
                        .with_arg("item", storage.item_label.clone())
                        .with_arg("amount", storage.amount.to_string())
                        .with_arg("limit", storage.limit.to_string())
                        .with_arg("locked", if storage.locked { "yes" } else { "no" })
                        .with_arg("void_excess", if storage.void_excess { "yes" } else { "no" }),
                ),
                StorageSubcommand::Add { amount } => {
                    if !ctx.is_op {
                        return CommandOutcome::err_msg(CommandMessage::new(
                            "networks.error.no_permission",
                        ));
                    }
                    let new_total = storage.amount.saturating_add(amount).min(storage.limit);
                    CommandOutcome::ok_msg(
                        CommandMessage::new("networks.cmd.storage_added")
                            .with_arg("coord", storage.coord.key_string())
                            .with_arg("amount", amount.to_string())
                            .with_arg("total", new_total.to_string()),
                    )
                    .with_action(CommandAction::ModifyStorage {
                        coord: storage.coord.clone(),
                        delta: amount,
                    })
                }
                StorageSubcommand::Reduce { amount } => {
                    if !ctx.is_op {
                        return CommandOutcome::err_msg(CommandMessage::new(
                            "networks.error.no_permission",
                        ));
                    }
                    let new_total = storage.amount.saturating_sub(amount).max(0);
                    CommandOutcome::ok_msg(
                        CommandMessage::new("networks.cmd.storage_reduced")
                            .with_arg("coord", storage.coord.key_string())
                            .with_arg("amount", amount.to_string())
                            .with_arg("total", new_total.to_string()),
                    )
                    .with_action(CommandAction::ModifyStorage {
                        coord: storage.coord.clone(),
                        delta: -amount,
                    })
                }
            }
        }

        NetworksCommand::ClearCache => {
            if !ctx.is_op {
                return CommandOutcome::err_msg(CommandMessage::new(
                    "networks.error.no_permission",
                ));
            }
            CommandOutcome::ok_msg(
                CommandMessage::new("networks.cmd.cache_cleared")
                    .with_arg("count", ctx.status.cached_entries.to_string()),
            )
            .with_action(CommandAction::ClearAllCaches)
        }

        NetworksCommand::Debug { enabled } => {
            if !ctx.is_op {
                return CommandOutcome::err_msg(CommandMessage::new(
                    "networks.error.no_permission",
                ));
            }
            match enabled {
                Some(state) => CommandOutcome::ok_msg(
                    CommandMessage::new("networks.cmd.debug_toggled")
                        .with_arg("state", if state { "ON" } else { "OFF" }),
                )
                .with_action(CommandAction::SetDebugMode { enabled: state }),
                None => {
                    let toggled = !ctx.status.debug_enabled;
                    CommandOutcome::ok_msg(
                        CommandMessage::new("networks.cmd.debug_toggled")
                            .with_arg("state", if toggled { "ON" } else { "OFF" }),
                    )
                    .with_action(CommandAction::SetDebugMode { enabled: toggled })
                }
            }
        }

        NetworksCommand::Reload => {
            if !ctx.is_op {
                return CommandOutcome::err_msg(CommandMessage::new(
                    "networks.error.no_permission",
                ));
            }
            CommandOutcome::ok_msg(CommandMessage::new("networks.cmd.reload_success"))
                .with_action(CommandAction::ReloadConfig)
        }
    }
}

// ---------------------------------------------------------------------------
// Tab-Completion Helpers
// ---------------------------------------------------------------------------

/// Suggests `/networks` subcommands matching `prefix`, filtering admin commands by `is_op`.
pub fn suggest_subcommands(prefix: &str, is_op: bool) -> Vec<&'static str> {
    let lower = prefix.trim().to_ascii_lowercase();
    let mut out: Vec<&'static str> = PLAYER_SUBCOMMANDS
        .iter()
        .copied()
        .filter(|s| s.starts_with(&lower))
        .collect();
    if is_op {
        out.extend(
            ADMIN_SUBCOMMANDS
                .iter()
                .copied()
                .filter(|s| s.starts_with(&lower)),
        );
    }
    out.sort_unstable();
    out
}

/// Suggests NetworksExpansion item IDs matching `prefix` (case-insensitive prefix or substring).
pub fn suggest_item_ids(prefix: &str, all_ids: &[&str]) -> Vec<String> {
    let lower = prefix.trim().to_ascii_lowercase();
    let mut prefix_matches = Vec::new();
    let mut substr_matches = Vec::new();

    for &id in all_ids {
        let id_lower = id.to_ascii_lowercase();
        if id_lower.starts_with(&lower) {
            prefix_matches.push(id.to_string());
        } else if !lower.is_empty() && id_lower.contains(&lower) {
            substr_matches.push(id.to_string());
        }
    }

    prefix_matches.sort();
    substr_matches.sort();
    prefix_matches.extend(substr_matches);
    prefix_matches
}

/// Full argument tab-completion for `/networks <args...>` or `/akai networks <args...>`.
pub fn suggest_arguments(
    args_after_root: &[&str],
    is_op: bool,
    all_ids: &[&str],
    categories: &[&str],
) -> Vec<String> {
    match args_after_root {
        [] => suggest_subcommands("", is_op)
            .into_iter()
            .map(String::from)
            .collect(),
        [partial] => suggest_subcommands(partial, is_op)
            .into_iter()
            .map(String::from)
            .collect(),
        [sub, partial] => match sub.to_ascii_lowercase().as_str() {
            "give" if is_op => suggest_item_ids(partial, all_ids),
            "list" => {
                let lower = partial.to_ascii_lowercase();
                categories
                    .iter()
                    .filter(|c| c.to_ascii_lowercase().starts_with(&lower))
                    .map(|c| (*c).to_string())
                    .collect()
            }
            "storage" => {
                let lower = partial.to_ascii_lowercase();
                let mut opts = vec!["info"];
                if is_op {
                    opts.extend(["add", "reduce"]);
                }
                opts.into_iter()
                    .filter(|o| o.starts_with(&lower))
                    .map(String::from)
                    .collect()
            }
            "debug" if is_op => {
                let lower = partial.to_ascii_lowercase();
                ["on", "off"]
                    .into_iter()
                    .filter(|o| o.starts_with(&lower))
                    .map(String::from)
                    .collect()
            }
            _ => Vec::new(),
        },
        [sub, _, partial] if sub.eq_ignore_ascii_case("give") && is_op => {
            let lower = partial.to_ascii_lowercase();
            ["1", "16", "64"]
                .into_iter()
                .filter(|n| n.starts_with(&lower))
                .map(String::from)
                .collect()
        }
        _ => Vec::new(),
    }
}

// ---------------------------------------------------------------------------
// Unit Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_context(is_op: bool) -> CommandContext {
        CommandContext {
            sender_uuid: Some(0x1234),
            sender_name: "Alice".to_string(),
            is_op,
            status: RuntimeStatusSnapshot {
                network_count: 3,
                total_nodes: 120,
                open_gui_sessions: 2,
                debug_enabled: false,
                cached_entries: 45,
            },
            registered_items: vec![
                CatalogItemInfo {
                    item_id: "NTW_CONTROLLER".to_string(),
                    category: "core".to_string(),
                },
                CatalogItemInfo {
                    item_id: "NTW_GRID".to_string(),
                    category: "core".to_string(),
                },
                CatalogItemInfo {
                    item_id: "NTW_QUANTUM_STORAGE_1".to_string(),
                    category: "storage".to_string(),
                },
            ],
            inspected_network: Some(NetworkStatsSummary {
                controller: BlockCoord::new("minecraft:overworld", 10, 64, 10),
                node_count: 24,
                max_nodes: 2000,
                power_stored: 50_000,
                power_capacity: 100_000,
                stored_item_types: 18,
                quantum_count: 4,
                drawer_count: 2,
                drive_count: 1,
                highlight_enabled: false,
            }),
            targeted_storage: Some(TargetedStorageSnapshot {
                coord: BlockCoord::new("minecraft:overworld", 12, 64, 10),
                item_label: "Diamond".to_string(),
                amount: 1000,
                limit: 1_000_000,
                locked: false,
                void_excess: false,
            }),
        }
    }

    #[test]
    fn parses_aliases_and_akai_prefix() {
        assert_eq!(parse_command_line("/networks guide"), Ok(NetworksCommand::Guide));
        assert_eq!(parse_command_line("/ntw status"), Ok(NetworksCommand::Status));
        assert_eq!(
            parse_command_line("/netex give ntw_controller 4 Bob"),
            Ok(NetworksCommand::Give {
                item_id: "NTW_CONTROLLER".to_string(),
                amount: 4,
                target_player: Some("Bob".to_string()),
            })
        );
        assert_eq!(
            parse_command_line("/akai networks storage add 500"),
            Ok(NetworksCommand::Storage(StorageSubcommand::Add {
                amount: 500
            }))
        );
        assert_eq!(
            parse_command_line("/networks debug on"),
            Ok(NetworksCommand::Debug {
                enabled: Some(true)
            })
        );
        assert_eq!(
            parse_command_line("/networks clearcache"),
            Ok(NetworksCommand::ClearCache)
        );
        assert_eq!(parse_command_line("/networks reload"), Ok(NetworksCommand::Reload));
    }

    #[test]
    fn executes_player_and_admin_commands_with_permission_checks() {
        let player_ctx = sample_context(false);
        let admin_ctx = sample_context(true);

        // Guide opens ExpansionGuide
        let guide_res = execute_command(NetworksCommand::Guide, &player_ctx);
        assert!(guide_res.success);
        assert!(matches!(
            guide_res.actions[0],
            CommandAction::OpenGui {
                gui: GuiKind::ExpansionGuide { .. },
                ..
            }
        ));

        // Non-OP cannot give or reload
        let denied_give = execute_command(
            NetworksCommand::Give {
                item_id: "NTW_CONTROLLER".to_string(),
                amount: 1,
                target_player: None,
            },
            &player_ctx,
        );
        assert!(!denied_give.success);
        assert_eq!(denied_give.messages[0].i18n_key, "networks.error.no_permission");

        // OP can give
        let ok_give = execute_command(
            NetworksCommand::Give {
                item_id: "NTW_CONTROLLER".to_string(),
                amount: 2,
                target_player: None,
            },
            &admin_ctx,
        );
        assert!(ok_give.success);
        assert_eq!(
            ok_give.actions[0],
            CommandAction::GiveItem {
                target_player: "Alice".to_string(),
                item_id: "NTW_CONTROLLER".to_string(),
                amount: 2,
            }
        );

        // Storage info for player, storage reduce for OP
        assert!(execute_command(NetworksCommand::Storage(StorageSubcommand::Info), &player_ctx).success);
        assert!(!execute_command(
            NetworksCommand::Storage(StorageSubcommand::Reduce { amount: 100 }),
            &player_ctx
        )
        .success);
        let reduced = execute_command(
            NetworksCommand::Storage(StorageSubcommand::Reduce { amount: 100 }),
            &admin_ctx,
        );
        assert!(reduced.success);
        assert!(matches!(
            reduced.actions[0],
            CommandAction::ModifyStorage { delta: -100, .. }
        ));
    }

    #[test]
    fn tab_completion_suggestions_work_for_subcommands_and_items() {
        let player_subs = suggest_subcommands("", false);
        assert!(player_subs.contains(&"guide"));
        assert!(!player_subs.contains(&"give"));

        let admin_subs = suggest_subcommands("g", true);
        assert_eq!(admin_subs, vec!["give", "guide"]);

        let ids = ["NTW_CONTROLLER", "NTW_GRID", "NTW_QUANTUM_STORAGE_1", "NTW_PROBE"];
        assert_eq!(
            suggest_item_ids("ntw_g", &ids),
            vec!["NTW_GRID".to_string()]
        );
        assert_eq!(
            suggest_item_ids("quantum", &ids),
            vec!["NTW_QUANTUM_STORAGE_1".to_string()]
        );

        let arg_sugs = suggest_arguments(&["storage", "a"], true, &ids, &["core", "storage"]);
        assert_eq!(arg_sugs, vec!["add".to_string()]);
    }

    #[test]
    fn craft_workbench_command_parses_executes_and_completes() {
        assert_eq!(parse_command_line("/networks craft"), Ok(NetworksCommand::Craft));
        assert_eq!(parse_command_line("/ntw workbench"), Ok(NetworksCommand::Craft));
        assert_eq!(parse_command_line("/ntw wb"), Ok(NetworksCommand::Craft));
        assert_eq!(parse_command_line("/akai networks wb"), Ok(NetworksCommand::Craft));

        let player_ctx = sample_context(false);
        let res = execute_command(NetworksCommand::Craft, &player_ctx);
        assert!(res.success);
        assert_eq!(res.messages[0].i18n_key, "networks.cmd.craft_opened");
        assert_eq!(
            res.actions,
            vec![CommandAction::OpenWorkbench {
                player_uuid: 0x1234,
                craft_type: CraftType::EnhancedCraftingTable,
            }]
        );

        let console_ctx = CommandContext {
            sender_uuid: None,
            ..sample_context(true)
        };
        let denied = execute_command(NetworksCommand::Craft, &console_ctx);
        assert!(!denied.success);
        assert_eq!(denied.messages[0].i18n_key, "networks.error.player_only");

        let help_res = execute_command(NetworksCommand::Help, &player_ctx);
        assert!(
            help_res
                .messages
                .iter()
                .any(|m| m.i18n_key == "networks.cmd.help_craft")
        );

        let player_subs = suggest_subcommands("", false);
        assert!(player_subs.contains(&"craft"));
        assert!(player_subs.contains(&"workbench"));
        assert_eq!(suggest_subcommands("cr", false), vec!["craft"]);
        assert_eq!(suggest_subcommands("wo", false), vec!["workbench"]);
    }
}
