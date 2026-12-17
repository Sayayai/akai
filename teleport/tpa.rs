use crate::util::i18n;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use mod_api::{PlayerRef, ServerHost, Text};

use crate::config::AkaiConfig;
use crate::db::Database;
use crate::permissions::{
    self, BYPASS_CD_TPA, TPACANCEL_USE, TPACCEPT_USE, TPAHERE_USE, TPA_USE, TPDENY_USE,
    TPTOGGLE_USE,
};
use crate::util::text;

use super::engine::{TeleportEngine, TeleportTarget, is_cooldown_bypassed};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TpaDirection {
    /// Requester teleports to Target.
    ToTarget,
    /// Target teleports to Requester.
    SummonHere,
}

#[derive(Clone, Debug)]
pub struct TpaRequest {
    pub requester: u128,
    pub requester_name: String,
    pub target: u128,
    pub target_name: String,
    pub direction: TpaDirection,
    pub expires_at: Instant,
}

#[derive(Default)]
pub struct TpaManager {
    /// Target UUID -> LIFO queue (last element is most recent).
    pending_by_target: Mutex<HashMap<u128, Vec<TpaRequest>>>,
}

impl TpaManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn on_player_logged_out(&self, uuid: u128) {
        let mut guard = self
            .pending_by_target
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        guard.remove(&uuid);
        for queue in guard.values_mut() {
            queue.retain(|r| r.requester != uuid);
        }
        guard.retain(|_, q| !q.is_empty());
    }

    pub fn purge_expired(&self, host: &mut dyn ServerHost, cfg: &AkaiConfig) {
        let now = Instant::now();
        let mut expired_notes: Vec<(u128, String, String)> = Vec::new();
        {
            let mut guard = self
                .pending_by_target
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            for queue in guard.values_mut() {
                let mut i = 0;
                while i < queue.len() {
                    if now >= queue[i].expires_at {
                        let req = queue.remove(i);
                        expired_notes.push((req.requester, req.target_name, req.requester_name));
                    } else {
                        i += 1;
                    }
                }
            }
            guard.retain(|_, q| !q.is_empty());
        }
        let prefix = &cfg.general.message_prefix;
        for (req_uuid, target_name, _) in expired_notes {
            if let Some(p) = host.player(req_uuid) {
                let _ = p.tell(
                    host,
                    text::warn(
                        prefix,
                        i18n::fmt_for_player(req_uuid, "teleport.tpa.expired_to", &[("name", &target_name)]),
                    ),
                );
            }
        }
    }

    pub fn cmd_tpa(
        &self,
        host: &mut dyn ServerHost,
        db: &Database,
        cfg: &AkaiConfig,
        caller: PlayerRef,
        target_name: &str,
        direction: TpaDirection,
    ) {
        let prefix = &cfg.general.message_prefix;
        let caller_uuid = caller.uuid();
        if !cfg.tpa.enabled {
            let _ = caller.tell(host, text::error(prefix, &i18n::get_for_player(caller_uuid, "teleport.tpa.disabled")));
            return;
        }
        let perm = match direction {
            TpaDirection::ToTarget => &TPA_USE,
            TpaDirection::SummonHere => &TPAHERE_USE,
        };
        if !permissions::has_perm(host, caller, perm) {
            let _ = caller.tell(host, text::error(prefix, &i18n::get_for_player(caller_uuid, "common.no_permission")));
            return;
        }
        if cfg.tpa.cooldown_seconds > 0 && !is_cooldown_bypassed(host, caller, &BYPASS_CD_TPA) {
            if let Ok(ms) = db.get_cooldown_remaining_ms(caller_uuid, "tpa")
                && ms > 0
            {
                let secs = (ms + 999) / 1000;
                let _ = caller.tell(
                    host,
                    text::warn(prefix, i18n::fmt_for_player(caller_uuid, "teleport.tpa.cooldown", &[("secs", &secs.to_string())])),
                );
                return;
            }
        }

        let Some(target) = host.players().player_by_name(target_name) else {
            let _ = caller.tell(
                host,
                text::error(prefix, i18n::fmt_for_player(caller_uuid, "teleport.tpa.player_offline", &[("name", target_name)])),
            );
            return;
        };
        let target_uuid = target.uuid();
        if target_uuid == caller_uuid {
            let _ = caller.tell(host, text::warn(prefix, &i18n::get_for_player(caller_uuid, "teleport.tpa.self_request")));
            return;
        }
        if db.is_ignoring_tpa(target_uuid).unwrap_or(false) {
            let tname = target.name(host).unwrap_or_else(|| target_name.to_string());
            let _ = caller.tell(
                host,
                text::warn(prefix, i18n::fmt_for_player(caller_uuid, "teleport.tpa.target_disabled", &[("name", &tname)])),
            );
            return;
        }

        let caller_name = caller.name(host).unwrap_or_else(|| "Player".to_string());
        let resolved_target_name = target.name(host).unwrap_or_else(|| target_name.to_string());
        let timeout = Duration::from_secs(cfg.tpa.request_timeout_seconds.max(5));

        let req = TpaRequest {
            requester: caller_uuid,
            requester_name: caller_name.clone(),
            target: target_uuid,
            target_name: resolved_target_name.clone(),
            direction,
            expires_at: Instant::now() + timeout,
        };

        {
            let mut guard = self
                .pending_by_target
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let queue = guard.entry(target_uuid).or_default();
            // Deduplicate existing request from same requester so LIFO brings latest forward cleanly.
            let now = Instant::now();
            queue.retain(|r| r.requester != caller_uuid && now < r.expires_at);
            if queue.len() >= cfg.tpa.max_pending_per_player.max(1) {
                queue.remove(0);
            }
            queue.push(req);
        }

        let _ = caller.tell(
            host,
            text::success(
                prefix,
                match direction {
                    TpaDirection::ToTarget => {
                        i18n::fmt_for_player(caller_uuid, "teleport.tpa.sent_to", &[("name", &resolved_target_name)])
                    }
                    TpaDirection::SummonHere => {
                        i18n::fmt_for_player(caller_uuid, "teleport.tpa.sent_here", &[("name", &resolved_target_name)])
                    }
                },
            ),
        );

        let action_desc = match direction {
            TpaDirection::ToTarget => i18n::fmt_for_player(target_uuid, "teleport.tpa.incoming_to", &[("name", &caller_name)]),
            TpaDirection::SummonHere => {
                i18n::fmt_for_player(target_uuid, "teleport.tpa.incoming_here", &[("name", &caller_name)])
            }
        };
        let mut msg = text::prefixed(prefix, action_desc, "yellow");
        msg = msg.append(text::clickable_command(
            &i18n::get_for_player(target_uuid, "teleport.tpa.accept_btn"),
            "green",
            &format!("/tpaccept {caller_name}"),
            &i18n::get_for_player(target_uuid, "teleport.tpa.accept_hover"),
        ));
        msg = msg.append(text::clickable_command(
            &i18n::get_for_player(target_uuid, "teleport.tpa.deny_btn"),
            "red",
            &format!("/tpdeny {caller_name}"),
            &i18n::get_for_player(target_uuid, "teleport.tpa.deny_hover"),
        ));
        let _ = target.tell(host, msg);
    }

    pub fn cmd_tpaccept(
        &self,
        host: &mut dyn ServerHost,
        db: &Database,
        cfg: &AkaiConfig,
        engine: &TeleportEngine,
        caller: PlayerRef,
        requester_filter: Option<&str>,
    ) {
        let prefix = &cfg.general.message_prefix;
        let uuid = caller.uuid();
        if !cfg.tpa.enabled {
            let _ = caller.tell(host, text::error(prefix, &i18n::get_for_player(uuid, "teleport.tpa.disabled")));
            return;
        }
        if !permissions::has_perm(host, caller, &TPACCEPT_USE) {
            let _ = caller.tell(host, text::error(prefix, &i18n::get_for_player(uuid, "common.no_permission")));
            return;
        }
        let Some(req) = self.pop_request(uuid, requester_filter) else {
            let _ = caller.tell(host, text::warn(prefix, &i18n::get_for_player(uuid, "teleport.tpa.no_pending")));
            return;
        };
        if Instant::now() >= req.expires_at {
            let _ = caller.tell(host, text::warn(prefix, &i18n::get_for_player(uuid, "teleport.tpa.expired")));
            return;
        }
        let Some(requester) = host.player(req.requester) else {
            let _ = caller.tell(
                host,
                text::warn(prefix, i18n::fmt_for_player(uuid, "teleport.tpa.requester_offline", &[("name", &req.requester_name)])),
            );
            return;
        };

        let _ = caller.tell(
            host,
            text::success(
                prefix,
                i18n::fmt_for_player(uuid, "teleport.tpa.accepted", &[("name", &req.requester_name)]),
            ),
        );

        match req.direction {
            TpaDirection::ToTarget => {
                engine.request_teleport(
                    host,
                    db,
                    cfg,
                    requester,
                    TeleportTarget::Player(uuid),
                    "tpa",
                    cfg.tpa.cooldown_seconds,
                    &BYPASS_CD_TPA,
                    true,
                    i18n::fmt_for_player(requester.uuid(), "teleport.tpa.teleported_to", &[("name", &req.target_name)]),
                );
            }
            TpaDirection::SummonHere => {
                if cfg.tpa.cooldown_seconds > 0
                    && !is_cooldown_bypassed(host, requester, &BYPASS_CD_TPA)
                    && let Ok(ms) = db.get_cooldown_remaining_ms(requester.uuid(), "tpa")
                    && ms > 0
                {
                    let secs = ((ms + 999) / 1000).to_string();
                    let _ = requester.tell(
                        host,
                        text::warn(
                            prefix,
                            i18n::fmt_for_player(
                                requester.uuid(),
                                "teleport.tpa.cooldown",
                                &[("secs", &secs)],
                            ),
                        ),
                    );
                    let _ = caller.tell(
                        host,
                        text::warn(
                            prefix,
                            i18n::fmt_for_player(uuid, "teleport.tpa.cooldown", &[("secs", &secs)]),
                        ),
                    );
                    return;
                }
                engine.request_teleport_with_cooldown_owner(
                    host,
                    db,
                    cfg,
                    caller,
                    TeleportTarget::Player(requester.uuid()),
                    "tpa",
                    cfg.tpa.cooldown_seconds,
                    &BYPASS_CD_TPA,
                    Some(requester.uuid()),
                    true,
                    i18n::fmt_for_player(uuid, "teleport.tpa.teleported_to", &[("name", &req.requester_name)]),
                );
            }
        }
    }

    pub fn cmd_tpdeny(
        &self,
        host: &mut dyn ServerHost,
        cfg: &AkaiConfig,
        caller: PlayerRef,
        requester_filter: Option<&str>,
    ) {
        let prefix = &cfg.general.message_prefix;
        let uuid = caller.uuid();
        if !cfg.tpa.enabled {
            let _ = caller.tell(host, text::error(prefix, &i18n::get_for_player(uuid, "teleport.tpa.disabled")));
            return;
        }
        if !permissions::has_perm(host, caller, &TPDENY_USE) {
            let _ = caller.tell(host, text::error(prefix, &i18n::get_for_player(uuid, "common.no_permission")));
            return;
        }
        let Some(req) = self.pop_request(uuid, requester_filter) else {
            let _ = caller.tell(host, text::warn(prefix, &i18n::get_for_player(uuid, "teleport.tpa.no_pending_deny")));
            return;
        };
        let _ = caller.tell(
            host,
            text::info(prefix, i18n::fmt_for_player(uuid, "teleport.tpa.denied", &[("name", &req.requester_name)])),
        );
        if let Some(requester) = host.player(req.requester) {
            let _ = requester.tell(
                host,
                text::warn(prefix, i18n::fmt_for_player(req.requester, "teleport.tpa.denied_notify", &[("name", &req.target_name)])),
            );
        }
    }

    pub fn cmd_tpacancel(
        &self,
        host: &mut dyn ServerHost,
        cfg: &AkaiConfig,
        caller: PlayerRef,
        target_filter: Option<&str>,
    ) {
        let prefix = &cfg.general.message_prefix;
        let uuid = caller.uuid();
        if !cfg.tpa.enabled {
            let _ = caller.tell(host, text::error(prefix, &i18n::get_for_player(uuid, "teleport.tpa.disabled")));
            return;
        }
        if !permissions::has_perm(host, caller, &TPACANCEL_USE) {
            let _ = caller.tell(host, text::error(prefix, &i18n::get_for_player(uuid, "common.no_permission")));
            return;
        }
        let removed: Vec<TpaRequest> = {
            let mut guard = self
                .pending_by_target
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let mut out = Vec::new();
            for queue in guard.values_mut() {
                let mut i = 0;
                while i < queue.len() {
                    let matches = queue[i].requester == uuid
                        && target_filter
                            .is_none_or(|f| queue[i].target_name.eq_ignore_ascii_case(f));
                    if matches {
                        out.push(queue.remove(i));
                    } else {
                        i += 1;
                    }
                }
            }
            guard.retain(|_, q| !q.is_empty());
            out
        };

        if removed.is_empty() {
            let _ = caller.tell(host, text::warn(prefix, &i18n::get_for_player(uuid, "teleport.tpa.no_outgoing")));
            return;
        }
        for r in removed {
            if let Some(t) = host.player(r.target) {
                let _ = t.tell(
                    host,
                    text::info(
                        prefix,
                        i18n::fmt_for_player(r.target, "teleport.tpa.cancelled_notify", &[("name", &r.requester_name)]),
                    ),
                );
            }
        }
        let _ = caller.tell(host, text::success(prefix, &i18n::get_for_player(uuid, "teleport.tpa.cancelled")));
    }

    pub fn cmd_tptoggle(&self, host: &mut dyn ServerHost, db: &Database, cfg: &AkaiConfig, caller: PlayerRef) {
        let prefix = &cfg.general.message_prefix;
        let uuid = caller.uuid();
        if !cfg.tpa.enabled {
            let _ = caller.tell(host, text::error(prefix, &i18n::get_for_player(uuid, "teleport.tpa.disabled")));
            return;
        }
        if !permissions::has_perm(host, caller, &TPTOGGLE_USE) {
            let _ = caller.tell(host, text::error(prefix, &i18n::get_for_player(uuid, "common.no_permission")));
            return;
        }
        let cur = db.is_ignoring_tpa(uuid).unwrap_or(false);
        let next = !cur;
        if let Err(e) = db.set_ignoring_tpa(uuid, next) {
            let _ = caller.tell(host, text::error(prefix, i18n::fmt_for_player(uuid, "teleport.back.db_error", &[("err", &e)])));
            return;
        }
        let msg = if next {
            i18n::get_for_player(uuid, "teleport.tpa.toggle_disabled")
        } else {
            i18n::get_for_player(uuid, "teleport.tpa.toggle_enabled")
        };
        let _ = caller.tell(host, text::success(prefix, msg));
    }

    pub fn pop_request(&self, target: u128, requester_filter: Option<&str>) -> Option<TpaRequest> {
        let now = Instant::now();
        let mut guard = self
            .pending_by_target
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let queue = guard.get_mut(&target)?;
        queue.retain(|r| now < r.expires_at);
        if queue.is_empty() {
            guard.remove(&target);
            return None;
        }
        let idx = match requester_filter {
            None => queue.len().checked_sub(1)?,
            Some(filter) => queue
                .iter()
                .rposition(|r| r.requester_name.eq_ignore_ascii_case(filter))?,
        };
        let req = queue.remove(idx);
        if queue.is_empty() {
            guard.remove(&target);
        }
        Some(req)
    }

    #[cfg(test)]
    pub fn push_test_request(&self, req: TpaRequest) {
        self.pending_by_target
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry(req.target)
            .or_default()
            .push(req);
    }
}

#[allow(dead_code)]
fn _unused(_t: Text) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lifo_pops_latest_or_named_requester() {
        let mgr = TpaManager::new();
        let future = Instant::now() + Duration::from_secs(60);
        mgr.push_test_request(TpaRequest {
            requester: 1,
            requester_name: "Alice".to_string(),
            target: 99,
            target_name: "Owner".to_string(),
            direction: TpaDirection::ToTarget,
            expires_at: future,
        });
        mgr.push_test_request(TpaRequest {
            requester: 2,
            requester_name: "Bob".to_string(),
            target: 99,
            target_name: "Owner".to_string(),
            direction: TpaDirection::SummonHere,
            expires_at: future,
        });

        let specific = mgr.pop_request(99, Some("alice")).unwrap();
        assert_eq!(specific.requester, 1);

        let latest = mgr.pop_request(99, None).unwrap();
        assert_eq!(latest.requester, 2);
        assert!(mgr.pop_request(99, None).is_none());
    }
}
