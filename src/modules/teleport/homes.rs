use crate::util::i18n::{is_zh, tr};
use mod_api::{PlayerRef, ServerHost};

use crate::config::AkaiConfig;
use crate::db::{Database, PositionCache, UpsertHomeResult};
use crate::permissions::{
    self, BYPASS_CD_HOME, HOME_DELETE, HOME_LIMIT, HOME_LIMIT_UNLIMITED, HOME_LIST, HOME_OTHER,
    HOME_SET, HOME_TP,
};
use crate::util::crypto::parse_uuid;
use crate::util::text;

use super::engine::{TeleportEngine, TeleportTarget, capture_player_position};

pub const RESERVED_NAMES: &[&str] = &["set", "tp", "delete", "list", "edit", "all"];

pub fn validate_point_name(name: &str, max_len: usize, restrict_names: bool) -> Result<(), &'static str> {
    if name.is_empty() {
        return Err(tr("名称不能为空。", "Name cannot be empty."));
    }
    if name.len() > max_len {
        return Err(tr("名称超过了允许的最大长度。", "Name exceeds maximum configured length."));
    }
    if RESERVED_NAMES.iter().any(|r| r.eq_ignore_ascii_case(name)) {
        return Err(tr("该名称为保留关键字（set、tp、delete、list、edit、all）。", "That name is a reserved keyword (set, tp, delete, list, edit, all)."));
    }
    if restrict_names
        && !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err(tr("名称只能包含字母、数字、下划线和连字符。", "Name may only contain letters, numbers, underscores, and hyphens."));
    }
    Ok(())
}

pub fn handle_sethome(
    host: &mut dyn ServerHost,
    db: &Database,
    cache: &PositionCache,
    cfg: &AkaiConfig,
    caller: PlayerRef,
    raw_name: Option<&str>,
) {
    let prefix = &cfg.general.message_prefix;
    if !cfg.home.enabled {
        let _ = caller.tell(host, text::error(prefix, tr("家（Home）功能已禁用。", "Homes are disabled.")));
        return;
    }
    if !permissions::has_perm(host, caller, &HOME_SET) {
        let _ = caller.tell(host, text::error(prefix, tr("你没有权限设置家。", "No permission to set homes.")));
        return;
    }

    let name = raw_name.unwrap_or("home");
    if let Err(reason) = validate_point_name(name, cfg.home.max_name_length, cfg.home.restrict_names) {
        let _ = caller.tell(host, text::error(prefix, reason));
        return;
    }

    let Some(pos) = capture_player_position(host, caller) else {
        let _ = caller.tell(host, text::error(prefix, tr("无法获取当前位置。", "Position unavailable.")));
        return;
    };
    if !cfg.home.allowed_worlds.is_empty()
        && !cfg
            .home
            .allowed_worlds
            .iter()
            .any(|w| w.eq_ignore_ascii_case(&pos.world))
    {
        let _ = caller.tell(
            host,
            text::error(prefix, tr("当前维度不允许设置家。", "Homes cannot be set in this dimension.")),
        );
        return;
    }

    let max_homes = if permissions::has_perm(host, caller, &HOME_LIMIT_UNLIMITED) {
        None
    } else {
        let limit = permissions::int_perm(host, caller, &HOME_LIMIT, cfg.home.max_homes as i64);
        Some(limit.max(0) as usize)
    };

    let caller_name = caller.name(host).unwrap_or_else(|| "Player".to_string());
    let _ = db.upsert_player(caller.uuid(), &caller_name);

    match db.upsert_home(
        caller.uuid(),
        name,
        &pos,
        max_homes,
        cfg.home.overwrite_existing,
        cfg.home.case_insensitive,
    ) {
        Ok(UpsertHomeResult::Created) => {
            cache.refresh_player_homes(db, caller.uuid());
            let _ = caller.tell(host, text::success(prefix, if is_zh() { format!("已创建家 '{name}'。") } else { format!("Home '{name}' created.") }));
        }
        Ok(UpsertHomeResult::Updated) => {
            cache.refresh_player_homes(db, caller.uuid());
            let _ = caller.tell(host, text::success(prefix, if is_zh() { format!("已更新家 '{name}' 的位置。") } else { format!("Home '{name}' updated.") }));
        }
        Ok(UpsertHomeResult::LimitReached { max }) => {
            let _ = caller.tell(
                host,
                text::warn(prefix, if is_zh() { format!("你的家数量已达上限（{max} 个）。") } else { format!("You have reached your home limit ({max}).") }),
            );
        }
        Ok(UpsertHomeResult::AlreadyExists) => {
            let _ = caller.tell(
                host,
                text::warn(prefix, if is_zh() { format!("家 '{name}' 已存在（当前禁止覆盖）。") } else { format!("Home '{name}' already exists (overwrite disabled).") }),
            );
        }
        Err(e) => {
            let _ = caller.tell(host, text::error(prefix, if is_zh() { format!("数据库错误：{e}") } else { format!("Database error: {e}") }));
        }
    }
}

pub fn handle_delhome(
    host: &mut dyn ServerHost,
    db: &Database,
    cache: &PositionCache,
    cfg: &AkaiConfig,
    caller: PlayerRef,
    name: &str,
) {
    let prefix = &cfg.general.message_prefix;
    if !cfg.home.enabled {
        let _ = caller.tell(host, text::error(prefix, tr("家（Home）功能已禁用。", "Homes are disabled.")));
        return;
    }
    if !permissions::has_perm(host, caller, &HOME_DELETE) {
        let _ = caller.tell(host, text::error(prefix, tr("你没有权限删除家。", "No permission to delete homes.")));
        return;
    }
    if name.eq_ignore_ascii_case("all") {
        match db.delete_all_homes(caller.uuid()) {
            Ok(count) => {
                cache.refresh_player_homes(db, caller.uuid());
                let _ = caller.tell(
                    host,
                    text::success(prefix, if is_zh() { format!("已删除 {count} 个家。") } else { format!("Deleted {count} home(s).") }),
                );
            }
            Err(e) => {
                let _ = caller.tell(host, text::error(prefix, if is_zh() { format!("数据库错误：{e}") } else { format!("Database error: {e}") }));
            }
        }
        return;
    }

    match db.delete_home(caller.uuid(), name, cfg.home.case_insensitive) {
        Ok(true) => {
            cache.refresh_player_homes(db, caller.uuid());
            let _ = caller.tell(host, text::success(prefix, if is_zh() { format!("已删除家 '{name}'。") } else { format!("Home '{name}' deleted.") }));
        }
        Ok(false) => {
            let _ = caller.tell(host, text::warn(prefix, if is_zh() { format!("未找到名为 '{name}' 的家。") } else { format!("Home '{name}' not found.") }));
        }
        Err(e) => {
            let _ = caller.tell(host, text::error(prefix, if is_zh() { format!("数据库错误：{e}") } else { format!("Database error: {e}") }));
        }
    }
}

pub fn handle_homes_list(
    host: &mut dyn ServerHost,
    db: &Database,
    cfg: &AkaiConfig,
    caller: PlayerRef,
    owner_filter: Option<&str>,
) {
    let prefix = &cfg.general.message_prefix;
    if !cfg.home.enabled {
        let _ = caller.tell(host, text::error(prefix, tr("家（Home）功能已禁用。", "Homes are disabled.")));
        return;
    }
    if !permissions::has_perm(host, caller, &HOME_LIST) {
        let _ = caller.tell(host, text::error(prefix, tr("你没有权限执行此操作。", "No permission.")));
        return;
    }

    let (target_uuid, display_owner) = match owner_filter {
        Some(owner_name) => {
            if !permissions::has_perm(host, caller, &HOME_OTHER) {
                let _ = caller.tell(host, text::error(prefix, tr("你没有权限查看其他玩家的家。", "No permission to view others' homes.")));
                return;
            }
            match db.find_player_by_name(owner_name) {
                Ok(Some(rec)) => match parse_uuid(&rec.uuid) {
                    Some(u) => (u, rec.last_name),
                    None => {
                        let _ = caller.tell(host, text::error(prefix, tr("玩家 UUID 记录无效。", "Invalid player UUID record.")));
                        return;
                    }
                },
                _ => {
                    let _ = caller.tell(
                        host,
                        text::warn(prefix, if is_zh() { format!("未找到玩家 '{owner_name}'。") } else { format!("Player '{owner_name}' not found.") }),
                    );
                    return;
                }
            }
        }
        None => (caller.uuid(), "Your".to_string()),
    };

    let homes = match db.list_homes(target_uuid) {
        Ok(list) => list,
        Err(e) => {
            let _ = caller.tell(host, text::error(prefix, if is_zh() { format!("数据库错误：{e}") } else { format!("Database error: {e}") }));
            return;
        }
    };

    if homes.is_empty() {
        let _ = caller.tell(host, text::info(prefix, tr("尚未保存任何家。", "No homes saved.")));
        return;
    }

    let mut msg = text::prefixed(prefix, if is_zh() { format!("{display_owner} 的家列表（共 {} 个）：", homes.len()) } else { format!("{display_owner} homes ({}): ", homes.len()) }, "gold");
    for (idx, h) in homes.iter().enumerate() {
        if idx > 0 {
            msg = msg.append(text::colored(", ", "gray"));
        }
        let cmd = if owner_filter.is_some() {
            format!("/home {display_owner}:{}", h.name)
        } else {
            format!("/home {}", h.name)
        };
        msg = msg.append(text::clickable_command(
            &h.name,
            "aqua",
            &cmd,
            &format!(
                "Teleport to '{}' ({}: {:.0}, {:.0}, {:.0})",
                h.name, h.pos.world, h.pos.x, h.pos.y, h.pos.z
            ),
        ));
    }
    let _ = caller.tell(host, msg);
}

#[allow(clippy::too_many_arguments)]
pub fn handle_home_command(
    host: &mut dyn ServerHost,
    db: &Database,
    cache: &PositionCache,
    cfg: &AkaiConfig,
    engine: &TeleportEngine,
    caller: PlayerRef,
    args: &[&str],
) {
    let prefix = &cfg.general.message_prefix;
    if !cfg.home.enabled {
        let _ = caller.tell(host, text::error(prefix, tr("家（Home）功能已禁用。", "Homes are disabled.")));
        return;
    }

    match args {
        [] => {
            // `/home` with no args: teleport to "home" if only 1/default exists, or list.
            if let Ok(list) = db.list_homes(caller.uuid()) {
                if list.len() == 1 {
                    tp_to_home(host, db, cfg, engine, caller, &list[0].name);
                    return;
                }
                if list.iter().any(|h| h.name.eq_ignore_ascii_case("home")) {
                    tp_to_home(host, db, cfg, engine, caller, "home");
                    return;
                }
            }
            handle_homes_list(host, db, cfg, caller, None);
        }
        [sub] if sub.eq_ignore_ascii_case("list") => {
            handle_homes_list(host, db, cfg, caller, None);
        }
        [sub, owner] if sub.eq_ignore_ascii_case("list") => {
            handle_homes_list(host, db, cfg, caller, Some(owner));
        }
        [sub] if sub.eq_ignore_ascii_case("set") => {
            handle_sethome(host, db, cache, cfg, caller, Some("home"));
        }
        [sub, name] if sub.eq_ignore_ascii_case("set") => {
            handle_sethome(host, db, cache, cfg, caller, Some(name));
        }
        [sub, name] if sub.eq_ignore_ascii_case("delete") => {
            handle_delhome(host, db, cache, cfg, caller, name);
        }
        [sub, name] if sub.eq_ignore_ascii_case("tp") => {
            tp_to_home(host, db, cfg, engine, caller, name);
        }
        [name] => {
            tp_to_home(host, db, cfg, engine, caller, name);
        }
        _ => {
            let _ = caller.tell(
                host,
                text::warn(prefix, tr("用法：/home [名称 | set <名称> | delete <名称> | list]", "Usage: /home [name | set <name> | delete <name> | list]")),
            );
        }
    }
}

fn tp_to_home(
    host: &mut dyn ServerHost,
    db: &Database,
    cfg: &AkaiConfig,
    engine: &TeleportEngine,
    caller: PlayerRef,
    raw: &str,
) {
    let prefix = &cfg.general.message_prefix;
    if !permissions::has_perm(host, caller, &HOME_TP) {
        let _ = caller.tell(host, text::error(prefix, tr("你没有权限执行此操作。", "No permission.")));
        return;
    }

    let (owner_uuid, home_name, label) = if let Some((owner_name, hname)) = raw.split_once(':') {
        if !permissions::has_perm(host, caller, &HOME_OTHER) {
            let _ = caller.tell(host, text::error(prefix, tr("你没有权限传送至其他玩家的家。", "No permission for other players' homes.")));
            return;
        }
        match db.find_player_by_name(owner_name) {
            Ok(Some(rec)) => match parse_uuid(&rec.uuid) {
                Some(u) => (u, hname, format!("{}:{}", rec.last_name, hname)),
                None => {
                    let _ = caller.tell(host, text::error(prefix, tr("无效的玩家 UUID。", "Invalid player UUID.")));
                    return;
                }
            },
            _ => {
                let _ = caller.tell(host, text::warn(prefix, if is_zh() { format!("未找到玩家 '{owner_name}'。") } else { format!("Player '{owner_name}' not found.") }));
                return;
            }
        }
    } else {
        (caller.uuid(), raw, raw.to_string())
    };

    match db.get_home(owner_uuid, home_name, cfg.home.case_insensitive) {
        Ok(Some(home)) => {
            engine.request_teleport(
                host,
                db,
                cfg,
                caller,
                TeleportTarget::Position(home.pos),
                "home",
                cfg.home.cooldown_seconds,
                &BYPASS_CD_HOME,
                true,
                if is_zh() { format!("已传送至家 '{label}'。") } else { format!("Teleported to home '{label}'.") },
            );
        }
        Ok(None) => {
            let _ = caller.tell(host, text::warn(prefix, if is_zh() { format!("未找到名为 '{label}' 的家。") } else { format!("Home '{label}' not found.") }));
        }
        Err(e) => {
            let _ = caller.tell(host, text::error(prefix, if is_zh() { format!("数据库错误：{e}") } else { format!("Database error: {e}") }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reserved_home_names_are_rejected() {
        for bad in ["set", "SET", "tp", "delete", "list", "edit", "all", "", "bad name!"] {
            assert!(validate_point_name(bad, 32, true).is_err());
        }
        assert!(validate_point_name("base_1-main", 32, true).is_ok());
    }
}
