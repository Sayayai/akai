use crate::util::i18n;
use mod_api::{PlayerRef, ServerHost};

use crate::config::AkaiConfig;
use crate::db::{Database, DeleteWarpResult, PositionCache, UpsertWarpResult};
use crate::permissions::{
    self, BYPASS_CD_WARP, WARP_DELETE_ANY, WARP_DELETE_OWN, WARP_EDIT_ANY, WARP_EDIT_OWN,
    WARP_LIMIT, WARP_LIMIT_UNLIMITED, WARP_LIST, WARP_SET, WARP_TP,
};
use crate::util::text;

use super::engine::{TeleportEngine, TeleportTarget, capture_player_position};
use super::homes::validate_point_name_for_player;

pub fn handle_setwarp(
    host: &mut dyn ServerHost,
    db: &Database,
    cache: &PositionCache,
    cfg: &AkaiConfig,
    caller: PlayerRef,
    name: &str,
    description: Option<&str>,
) {
    let prefix = &cfg.general.message_prefix;
    let uuid = caller.uuid();
    if !cfg.warp.enabled {
        let _ = caller.tell(host, text::error(prefix, &i18n::get_for_player(uuid, "teleport.warp.disabled")));
        return;
    }
    if !permissions::has_perm(host, caller, &WARP_SET) {
        let _ = caller.tell(host, text::error(prefix, &i18n::get_for_player(uuid, "teleport.warp.no_create_permission")));
        return;
    }
    if let Err(reason) = validate_point_name_for_player(uuid, name, cfg.warp.max_name_length, cfg.warp.restrict_names) {
        let _ = caller.tell(host, text::error(prefix, reason));
        return;
    }
    if let Some(desc) = description
        && desc.chars().count() > cfg.warp.max_description_length
    {
        let _ = caller.tell(
            host,
            text::error(
                prefix,
                i18n::fmt_for_player(
                    uuid,
                    "teleport.warp.desc_too_long",
                    &[("max", &cfg.warp.max_description_length.to_string())],
                ),
            ),
        );
        return;
    }

    let Some(pos) = capture_player_position(host, caller) else {
        let _ = caller.tell(host, text::error(prefix, &i18n::get_for_player(uuid, "common.position_unavailable")));
        return;
    };
    if !cfg.warp.allowed_worlds.is_empty()
        && !cfg
            .warp
            .allowed_worlds
            .iter()
            .any(|w| w.eq_ignore_ascii_case(&pos.world))
    {
        let _ = caller.tell(
            host,
            text::error(prefix, &i18n::get_for_player(uuid, "teleport.warp.restricted_dimension")),
        );
        return;
    }

    let max_per_player = if permissions::has_perm(host, caller, &WARP_LIMIT_UNLIMITED) {
        None
    } else {
        let limit = permissions::int_perm(
            host,
            caller,
            &WARP_LIMIT,
            cfg.warp.max_warps_per_player as i64,
        );
        Some(limit.max(0) as usize)
    };
    let can_edit_any = !cfg.warp.only_creator_or_op_delete
        || permissions::has_perm(host, caller, &WARP_EDIT_ANY);

    let caller_name = caller.name(host).unwrap_or_else(|| "Player".to_string());
    let _ = db.upsert_player(uuid, &caller_name);

    match db.upsert_warp(
        uuid,
        name,
        &pos,
        description,
        max_per_player,
        cfg.warp.overwrite_existing,
        can_edit_any,
        cfg.warp.case_insensitive,
    ) {
        Ok(UpsertWarpResult::Created) => {
            cache.reload_warps(db);
            let _ = caller.tell(host, text::success(prefix, i18n::fmt_for_player(uuid, "teleport.warp.created", &[("name", name)])));
        }
        Ok(UpsertWarpResult::Updated) => {
            cache.reload_warps(db);
            let _ = caller.tell(host, text::success(prefix, i18n::fmt_for_player(uuid, "teleport.warp.updated", &[("name", name)])));
        }
        Ok(UpsertWarpResult::LimitReached { max }) => {
            let _ = caller.tell(
                host,
                text::warn(prefix, i18n::fmt_for_player(uuid, "teleport.warp.limit_reached", &[("max", &max.to_string())])),
            );
        }
        Ok(UpsertWarpResult::AlreadyExists) => {
            let _ = caller.tell(
                host,
                text::warn(prefix, i18n::fmt_for_player(uuid, "teleport.warp.already_exists", &[("name", name)])),
            );
        }
        Ok(UpsertWarpResult::NotOwner) => {
            let _ = caller.tell(
                host,
                text::error(prefix, i18n::fmt_for_player(uuid, "teleport.warp.belongs_to_other", &[("name", name)])),
            );
        }
        Err(e) => {
            let _ = caller.tell(host, text::error(prefix, i18n::fmt_for_player(uuid, "teleport.back.db_error", &[("err", &e)])));
        }
    }
}

pub fn handle_delwarp(
    host: &mut dyn ServerHost,
    db: &Database,
    cache: &PositionCache,
    cfg: &AkaiConfig,
    caller: PlayerRef,
    name: &str,
) {
    let prefix = &cfg.general.message_prefix;
    let uuid = caller.uuid();
    if !cfg.warp.enabled {
        let _ = caller.tell(host, text::error(prefix, &i18n::get_for_player(uuid, "teleport.warp.disabled")));
        return;
    }
    let can_delete_any = permissions::has_perm(host, caller, &WARP_DELETE_ANY);
    let can_delete_own = permissions::has_perm(host, caller, &WARP_DELETE_OWN);
    if !can_delete_any && !can_delete_own {
        let _ = caller.tell(host, text::error(prefix, &i18n::get_for_player(uuid, "teleport.warp.no_delete_permission")));
        return;
    }

    if name.eq_ignore_ascii_case("all") {
        if !can_delete_any {
            let _ = caller.tell(host, text::error(prefix, &i18n::get_for_player(uuid, "teleport.warp.only_admin_delete_all")));
            return;
        }
        match db.delete_all_warps() {
            Ok(n) => {
                cache.reload_warps(db);
                let _ = caller.tell(host, text::success(prefix, i18n::fmt_for_player(uuid, "teleport.warp.deleted_all", &[("count", &n.to_string())])));
            }
            Err(e) => {
                let _ = caller.tell(host, text::error(prefix, i18n::fmt_for_player(uuid, "teleport.back.db_error", &[("err", &e)])));
            }
        }
        return;
    }

    let allow_any = can_delete_any || !cfg.warp.only_creator_or_op_delete;
    match db.delete_warp(uuid, name, allow_any, cfg.warp.case_insensitive) {
        Ok(DeleteWarpResult::Deleted) => {
            cache.reload_warps(db);
            let _ = caller.tell(host, text::success(prefix, i18n::fmt_for_player(uuid, "teleport.warp.deleted", &[("name", name)])));
        }
        Ok(DeleteWarpResult::NotFound) => {
            let _ = caller.tell(host, text::warn(prefix, i18n::fmt_for_player(uuid, "teleport.warp.not_found", &[("name", name)])));
        }
        Ok(DeleteWarpResult::NotOwner) => {
            let _ = caller.tell(
                host,
                text::error(prefix, i18n::fmt_for_player(uuid, "teleport.warp.only_creator_or_op_delete", &[("name", name)])),
            );
        }
        Err(e) => {
            let _ = caller.tell(host, text::error(prefix, i18n::fmt_for_player(uuid, "teleport.back.db_error", &[("err", &e)])));
        }
    }
}

pub fn handle_edit_warp(
    host: &mut dyn ServerHost,
    db: &Database,
    cache: &PositionCache,
    cfg: &AkaiConfig,
    caller: PlayerRef,
    name: &str,
    description: &str,
) {
    let prefix = &cfg.general.message_prefix;
    let uuid = caller.uuid();
    if !cfg.warp.enabled {
        let _ = caller.tell(host, text::error(prefix, &i18n::get_for_player(uuid, "teleport.warp.disabled")));
        return;
    }
    let can_any = permissions::has_perm(host, caller, &WARP_EDIT_ANY);
    let can_own = permissions::has_perm(host, caller, &WARP_EDIT_OWN);
    if !can_any && !can_own {
        let _ = caller.tell(host, text::error(prefix, &i18n::get_for_player(uuid, "teleport.warp.no_edit_permission")));
        return;
    }
    if description.chars().count() > cfg.warp.max_description_length {
        let _ = caller.tell(
            host,
            text::error(
                prefix,
                i18n::fmt_for_player(
                    uuid,
                    "teleport.warp.desc_too_long",
                    &[("max", &cfg.warp.max_description_length.to_string())],
                ),
            ),
        );
        return;
    }

    match db.update_warp_description(
        uuid,
        name,
        description,
        can_any || !cfg.warp.only_creator_or_op_delete,
        cfg.warp.case_insensitive,
    ) {
        Ok(DeleteWarpResult::Deleted) => {
            cache.reload_warps(db);
            let _ = caller.tell(
                host,
                text::success(prefix, i18n::fmt_for_player(uuid, "teleport.warp.edited", &[("name", name)])),
            );
        }
        Ok(DeleteWarpResult::NotFound) => {
            let _ = caller.tell(host, text::warn(prefix, i18n::fmt_for_player(uuid, "teleport.warp.not_found", &[("name", name)])));
        }
        Ok(DeleteWarpResult::NotOwner) => {
            let _ = caller.tell(
                host,
                text::error(prefix, i18n::fmt_for_player(uuid, "teleport.warp.only_creator_or_op_edit", &[("name", name)])),
            );
        }
        Err(e) => {
            let _ = caller.tell(host, text::error(prefix, i18n::fmt_for_player(uuid, "teleport.back.db_error", &[("err", &e)])));
        }
    }
}

pub fn handle_warps_list(
    host: &mut dyn ServerHost,
    db: &Database,
    cfg: &AkaiConfig,
    caller: PlayerRef,
) {
    let prefix = &cfg.general.message_prefix;
    let uuid = caller.uuid();
    if !cfg.warp.enabled {
        let _ = caller.tell(host, text::error(prefix, &i18n::get_for_player(uuid, "teleport.warp.disabled")));
        return;
    }
    if !permissions::has_perm(host, caller, &WARP_LIST) {
        let _ = caller.tell(host, text::error(prefix, &i18n::get_for_player(uuid, "common.no_permission")));
        return;
    }

    let warps = match db.list_warps() {
        Ok(list) => list,
        Err(e) => {
            let _ = caller.tell(host, text::error(prefix, i18n::fmt_for_player(uuid, "teleport.back.db_error", &[("err", &e)])));
            return;
        }
    };
    if warps.is_empty() {
        let _ = caller.tell(host, text::info(prefix, &i18n::get_for_player(uuid, "teleport.warp.empty")));
        return;
    }

    let is_zh = i18n::is_player_zh(uuid);
    let mut msg = text::prefixed(prefix, i18n::fmt_for_player(uuid, "teleport.warp.list_header", &[("count", &warps.len().to_string())]), "gold");
    for (idx, w) in warps.iter().enumerate() {
        if idx > 0 {
            msg = msg.append(text::colored(", ", "gray"));
        }
        let desc_line = if w.description.is_empty() {
            String::new()
        } else {
            format!("\n{}", w.description)
        };
        msg = msg.append(text::clickable_command(
            &w.name,
            "aqua",
            &format!("/warp {}", w.name),
            &if is_zh {
                format!(
                    "地标 '{}'（创建者：{} | {}：{:.0}, {:.0}, {:.0}）{}",
                    w.name, w.creator_name, w.pos.world, w.pos.x, w.pos.y, w.pos.z, desc_line
                )
            } else {
                format!(
                    "Warp '{}' by {} ({}: {:.0}, {:.0}, {:.0}){}",
                    w.name, w.creator_name, w.pos.world, w.pos.x, w.pos.y, w.pos.z, desc_line
                )
            },
        ));
    }
    let _ = caller.tell(host, msg);
}

#[allow(clippy::too_many_arguments)]
pub fn handle_warp_command(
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
    if !cfg.warp.enabled {
        let _ = caller.tell(host, text::error(prefix, &i18n::get_for_player(uuid, "teleport.warp.disabled")));
        return;
    }

    if args.is_empty() || args[0].eq_ignore_ascii_case("list") {
        handle_warps_list(host, db, cfg, caller);
        return;
    }

    let sub = args[0];
    if sub.eq_ignore_ascii_case("set") {
        if args.len() < 2 {
            let _ = caller.tell(host, text::warn(prefix, &i18n::get_for_player(uuid, "teleport.warp.usage_set")));
            return;
        }
        let desc = (args.len() > 2).then(|| args[2..].join(" "));
        handle_setwarp(host, db, cache, cfg, caller, args[1], desc.as_deref());
        return;
    }
    if sub.eq_ignore_ascii_case("delete") {
        if args.len() < 2 {
            let _ = caller.tell(host, text::warn(prefix, &i18n::get_for_player(uuid, "teleport.warp.usage_delete")));
            return;
        }
        handle_delwarp(host, db, cache, cfg, caller, args[1]);
        return;
    }
    if sub.eq_ignore_ascii_case("edit") {
        if args.len() < 3 {
            let _ = caller.tell(host, text::warn(prefix, &i18n::get_for_player(uuid, "teleport.warp.usage_edit")));
            return;
        }
        let desc = args[2..].join(" ");
        handle_edit_warp(host, db, cache, cfg, caller, args[1], &desc);
        return;
    }
    if sub.eq_ignore_ascii_case("tp") {
        if args.len() < 2 {
            let _ = caller.tell(host, text::warn(prefix, &i18n::get_for_player(uuid, "teleport.warp.usage_tp")));
            return;
        }
        tp_to_warp(host, db, cfg, engine, caller, args[1]);
        return;
    }

    if args.len() == 1 {
        tp_to_warp(host, db, cfg, engine, caller, args[0]);
    } else {
        let _ = caller.tell(
            host,
            text::warn(prefix, &i18n::get_for_player(uuid, "teleport.warp.usage")),
        );
    }
}

fn tp_to_warp(
    host: &mut dyn ServerHost,
    db: &Database,
    cfg: &AkaiConfig,
    engine: &TeleportEngine,
    caller: PlayerRef,
    name: &str,
) {
    let prefix = &cfg.general.message_prefix;
    let uuid = caller.uuid();
    if !permissions::has_perm(host, caller, &WARP_TP) {
        let _ = caller.tell(host, text::error(prefix, &i18n::get_for_player(uuid, "common.no_permission")));
        return;
    }
    match db.get_warp(name, cfg.warp.case_insensitive) {
        Ok(Some(warp)) => {
            engine.request_teleport(
                host,
                db,
                cfg,
                caller,
                TeleportTarget::Position(warp.pos),
                "warp",
                cfg.warp.cooldown_seconds,
                &BYPASS_CD_WARP,
                true,
                i18n::fmt_for_player(uuid, "teleport.warp.teleported", &[("name", &warp.name)]),
            );
        }
        Ok(None) => {
            let _ = caller.tell(host, text::warn(prefix, i18n::fmt_for_player(uuid, "teleport.warp.not_found", &[("name", name)])));
        }
        Err(e) => {
            let _ = caller.tell(host, text::error(prefix, i18n::fmt_for_player(uuid, "teleport.back.db_error", &[("err", &e)])));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{DeleteWarpResult, SavedPosition, UpsertWarpResult};
    use crate::util::crypto::random_uuid;

    #[test]
    fn public_warp_creator_and_op_permissions_and_limits() {
        let path = std::env::temp_dir().join(format!("akai_warp_test_{:032x}.db", random_uuid()));
        let db = Database::open(&path, true).unwrap();
        let alice = 0x101u128;
        let bob = 0x202u128;
        db.upsert_player(alice, "Alice").unwrap();
        db.upsert_player(bob, "Bob").unwrap();

        let pos = SavedPosition {
            world: "minecraft:overworld".to_string(),
            x: 1.0,
            y: 64.0,
            z: 2.0,
            yaw: 0.0,
            pitch: 0.0,
        };

        assert!(matches!(
            db.upsert_warp(alice, "market", &pos, Some("Main market"), Some(1), true, true, false).unwrap(),
            UpsertWarpResult::Created
        ));
        // Limit reached for Alice (max = 1)
        assert!(matches!(
            db.upsert_warp(alice, "arena", &pos, None, Some(1), true, true, false).unwrap(),
            UpsertWarpResult::LimitReached { max: 1 }
        ));
        // Bob cannot overwrite or delete Alice's warp without OP
        assert!(matches!(
            db.upsert_warp(bob, "market", &pos, None, Some(5), true, false, true).unwrap(),
            UpsertWarpResult::NotOwner
        ));
        assert!(matches!(
            db.delete_warp(bob, "market", false, true).unwrap(),
            DeleteWarpResult::NotOwner
        ));
        // OP (can_delete_any = true) can delete Alice's warp
        assert!(matches!(
            db.delete_warp(bob, "market", true, true).unwrap(),
            DeleteWarpResult::Deleted
        ));

        let _ = std::fs::remove_file(&path);
    }
}
