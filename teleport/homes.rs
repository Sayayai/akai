use crate::util::i18n;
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

pub fn validate_point_name(name: &str, max_len: usize, restrict_names: bool) -> Result<(), String> {
    validate_point_name_for_lang("zh_cn", name, max_len, restrict_names)
}

pub fn validate_point_name_for_player(
    uuid: u128,
    name: &str,
    max_len: usize,
    restrict_names: bool,
) -> Result<(), String> {
    let lang = i18n::player_language(uuid);
    validate_point_name_for_lang(&lang, name, max_len, restrict_names)
}

pub fn validate_point_name_for_lang(
    lang: &str,
    name: &str,
    max_len: usize,
    restrict_names: bool,
) -> Result<(), String> {
    if name.is_empty() {
        return Err(i18n::get_for(lang, "teleport.home.name_empty"));
    }
    if name.chars().count() > max_len {
        return Err(i18n::get_for(lang, "teleport.home.name_too_long"));
    }
    if RESERVED_NAMES.iter().any(|r| r.eq_ignore_ascii_case(name)) {
        return Err(i18n::get_for(lang, "teleport.home.name_reserved"));
    }
    if name
        .chars()
        .any(|c| c == ':' || c.is_whitespace() || c.is_control())
    {
        return Err(i18n::get_for(lang, "teleport.home.name_invalid_chars"));
    }
    if restrict_names
        && !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err(i18n::get_for(lang, "teleport.home.name_invalid_chars"));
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
    let uuid = caller.uuid();
    if !cfg.home.enabled {
        let _ = caller.tell(host, text::error(prefix, &i18n::get_for_player(uuid, "teleport.home.disabled")));
        return;
    }
    if !permissions::has_perm(host, caller, &HOME_SET) {
        let _ = caller.tell(host, text::error(prefix, &i18n::get_for_player(uuid, "teleport.home.no_set_permission")));
        return;
    }

    let name = raw_name.unwrap_or("home");
    if let Err(reason) = validate_point_name_for_player(uuid, name, cfg.home.max_name_length, cfg.home.restrict_names) {
        let _ = caller.tell(host, text::error(prefix, reason));
        return;
    }

    let Some(pos) = capture_player_position(host, caller) else {
        let _ = caller.tell(host, text::error(prefix, &i18n::get_for_player(uuid, "common.position_unavailable")));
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
            text::error(prefix, &i18n::get_for_player(uuid, "teleport.home.restricted_dimension")),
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
    let _ = db.upsert_player(uuid, &caller_name);

    match db.upsert_home(
        uuid,
        name,
        &pos,
        max_homes,
        cfg.home.overwrite_existing,
        cfg.home.case_insensitive,
    ) {
        Ok(UpsertHomeResult::Created) => {
            cache.refresh_player_homes(db, uuid);
            let _ = caller.tell(host, text::success(prefix, i18n::fmt_for_player(uuid, "teleport.home.created", &[("name", name)])));
        }
        Ok(UpsertHomeResult::Updated) => {
            cache.refresh_player_homes(db, uuid);
            let _ = caller.tell(host, text::success(prefix, i18n::fmt_for_player(uuid, "teleport.home.updated", &[("name", name)])));
        }
        Ok(UpsertHomeResult::LimitReached { max }) => {
            let _ = caller.tell(
                host,
                text::warn(prefix, i18n::fmt_for_player(uuid, "teleport.home.limit_reached", &[("max", &max.to_string())])),
            );
        }
        Ok(UpsertHomeResult::AlreadyExists) => {
            let _ = caller.tell(
                host,
                text::warn(prefix, i18n::fmt_for_player(uuid, "teleport.home.already_exists", &[("name", name)])),
            );
        }
        Err(e) => {
            let _ = caller.tell(host, text::error(prefix, i18n::fmt_for_player(uuid, "teleport.back.db_error", &[("err", &e)])));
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
    let uuid = caller.uuid();
    if !cfg.home.enabled {
        let _ = caller.tell(host, text::error(prefix, &i18n::get_for_player(uuid, "teleport.home.disabled")));
        return;
    }
    if !permissions::has_perm(host, caller, &HOME_DELETE) {
        let _ = caller.tell(host, text::error(prefix, &i18n::get_for_player(uuid, "teleport.home.no_delete_permission")));
        return;
    }
    if name.eq_ignore_ascii_case("all") {
        match db.delete_all_homes(uuid) {
            Ok(count) => {
                cache.refresh_player_homes(db, uuid);
                let _ = caller.tell(
                    host,
                    text::success(prefix, i18n::fmt_for_player(uuid, "teleport.home.deleted_all", &[("count", &count.to_string())])),
                );
            }
            Err(e) => {
                let _ = caller.tell(host, text::error(prefix, i18n::fmt_for_player(uuid, "teleport.back.db_error", &[("err", &e)])));
            }
        }
        return;
    }

    match db.delete_home(uuid, name, cfg.home.case_insensitive) {
        Ok(true) => {
            cache.refresh_player_homes(db, uuid);
            let _ = caller.tell(host, text::success(prefix, i18n::fmt_for_player(uuid, "teleport.home.deleted", &[("name", name)])));
        }
        Ok(false) => {
            let _ = caller.tell(host, text::warn(prefix, i18n::fmt_for_player(uuid, "teleport.home.not_found", &[("name", name)])));
        }
        Err(e) => {
            let _ = caller.tell(host, text::error(prefix, i18n::fmt_for_player(uuid, "teleport.back.db_error", &[("err", &e)])));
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
    let uuid = caller.uuid();
    if !cfg.home.enabled {
        let _ = caller.tell(host, text::error(prefix, &i18n::get_for_player(uuid, "teleport.home.disabled")));
        return;
    }
    if !permissions::has_perm(host, caller, &HOME_LIST) {
        let _ = caller.tell(host, text::error(prefix, &i18n::get_for_player(uuid, "common.no_permission")));
        return;
    }

    let (target_uuid, display_owner) = match owner_filter {
        Some(owner_name) => {
            if !permissions::has_perm(host, caller, &HOME_OTHER) {
                let _ = caller.tell(host, text::error(prefix, &i18n::get_for_player(uuid, "teleport.home.no_others_view_permission")));
                return;
            }
            match db.find_player_by_name(owner_name) {
                Ok(Some(rec)) => match parse_uuid(&rec.uuid) {
                    Some(u) => (u, rec.last_name),
                    None => {
                        let _ = caller.tell(host, text::error(prefix, &i18n::get_for_player(uuid, "teleport.home.invalid_uuid_record")));
                        return;
                    }
                },
                _ => {
                    let _ = caller.tell(
                        host,
                        text::warn(prefix, i18n::fmt_for_player(uuid, "teleport.home.player_not_found", &[("name", owner_name)])),
                    );
                    return;
                }
            }
        }
        None => (uuid, i18n::get_for_player(uuid, "teleport.home.your_owner")),
    };

    let homes = match db.list_homes(target_uuid) {
        Ok(list) => list,
        Err(e) => {
            let _ = caller.tell(host, text::error(prefix, i18n::fmt_for_player(uuid, "teleport.back.db_error", &[("err", &e)])));
            return;
        }
    };

    if homes.is_empty() {
        let _ = caller.tell(host, text::info(prefix, &i18n::get_for_player(uuid, "teleport.home.empty")));
        return;
    }

    let mut msg = text::prefixed(prefix, i18n::fmt_for_player(uuid, "teleport.home.list_header", &[("owner", &display_owner), ("count", &homes.len().to_string())]), "gold");
    for (idx, h) in homes.iter().enumerate() {
        if idx > 0 {
            msg = msg.append(text::colored(", ", "gray"));
        }
        let cmd = if owner_filter.is_some() {
            format!("/home {display_owner}:{}", h.name)
        } else {
            format!("/home {}", h.name)
        };
        let x = format!("{:.0}", h.pos.x);
        let y = format!("{:.0}", h.pos.y);
        let z = format!("{:.0}", h.pos.z);
        let hover = i18n::fmt_for_player(
            uuid,
            "teleport.home.hover",
            &[("name", &h.name), ("world", &h.pos.world), ("x", &x), ("y", &y), ("z", &z)],
        );
        msg = msg.append(text::clickable_command(&h.name, "aqua", &cmd, &hover));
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
    let uuid = caller.uuid();
    if !cfg.home.enabled {
        let _ = caller.tell(host, text::error(prefix, &i18n::get_for_player(uuid, "teleport.home.disabled")));
        return;
    }

    match args {
        [] => {
            if let Ok(list) = db.list_homes(uuid) {
                if list.len() == 1 {
                    tp_to_home(host, db, cfg, engine, caller, &list[0].name);
                    return;
                }
                if let Some(h) = list.iter().find(|h| h.name.eq_ignore_ascii_case("home")) {
                    tp_to_home(host, db, cfg, engine, caller, &h.name);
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
                text::warn(prefix, &i18n::get_for_player(uuid, "teleport.home.usage")),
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
    let uuid = caller.uuid();
    if !permissions::has_perm(host, caller, &HOME_TP) {
        let _ = caller.tell(host, text::error(prefix, &i18n::get_for_player(uuid, "common.no_permission")));
        return;
    }

    let (owner_uuid, home_name, label) = if let Some((owner_name, hname)) = raw.split_once(':') {
        if !permissions::has_perm(host, caller, &HOME_OTHER) {
            let _ = caller.tell(host, text::error(prefix, &i18n::get_for_player(uuid, "teleport.home.no_others_tp_permission")));
            return;
        }
        match db.find_player_by_name(owner_name) {
            Ok(Some(rec)) => match parse_uuid(&rec.uuid) {
                Some(u) => (u, hname, format!("{}:{}", rec.last_name, hname)),
                None => {
                    let _ = caller.tell(host, text::error(prefix, &i18n::get_for_player(uuid, "teleport.home.invalid_uuid")));
                    return;
                }
            },
            _ => {
                let _ = caller.tell(host, text::warn(prefix, i18n::fmt_for_player(uuid, "teleport.home.player_not_found", &[("name", owner_name)])));
                return;
            }
        }
    } else {
        (uuid, raw, raw.to_string())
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
                i18n::fmt_for_player(uuid, "teleport.home.teleported", &[("name", &label)]),
            );
        }
        Ok(None) => {
            let _ = caller.tell(host, text::warn(prefix, i18n::fmt_for_player(uuid, "teleport.home.not_found", &[("name", &label)])));
        }
        Err(e) => {
            let _ = caller.tell(host, text::error(prefix, i18n::fmt_for_player(uuid, "teleport.back.db_error", &[("err", &e)])));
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
