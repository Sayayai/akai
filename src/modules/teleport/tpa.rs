use crate::util::i18n::{is_zh, tr};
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
                        if is_zh() { format!("发给 {target_name} 的传送请求已过期。") } else { format!("Teleport request to {target_name} expired.") },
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
        if !cfg.tpa.enabled {
            let _ = caller.tell(host, text::error(prefix, tr("玩家互传（TPA）功能已禁用。", "TPA is currently disabled.")));
            return;
        }
        let perm = match direction {
            TpaDirection::ToTarget => &TPA_USE,
            TpaDirection::SummonHere => &TPAHERE_USE,
        };
        if !permissions::has_perm(host, caller, perm) {
            let _ = caller.tell(host, text::error(prefix, tr("你没有权限执行此操作。", "No permission.")));
            return;
        }
        if cfg.tpa.cooldown_seconds > 0 && !is_cooldown_bypassed(host, caller, &BYPASS_CD_TPA) {
            if let Ok(ms) = db.get_cooldown_remaining_ms(caller.uuid(), "tpa")
                && ms > 0
            {
                let secs = (ms + 999) / 1000;
                let _ = caller.tell(
                    host,
                    text::warn(prefix, if is_zh() { format!("TPA 冷却中，剩余 {secs} 秒。") } else { format!("TPA cooldown active: {secs}s remaining.") }),
                );
                return;
            }
        }

        let Some(target) = host.players().player_by_name(target_name) else {
            let _ = caller.tell(
                host,
                text::error(prefix, if is_zh() { format!("玩家 '{target_name}' 当前不在线。") } else { format!("Player '{target_name}' is not online.") }),
            );
            return;
        };
        if target.uuid() == caller.uuid() {
            let _ = caller.tell(host, text::warn(prefix, tr("不能向自己发送传送请求。", "You cannot teleport to yourself.")));
            return;
        }
        if db.is_ignoring_tpa(target.uuid()).unwrap_or(false) {
            let tname = target.name(host).unwrap_or_else(|| target_name.to_string());
            let _ = caller.tell(
                host,
                text::warn(prefix, if is_zh() { format!("{tname} 已关闭传送请求接收。") } else { format!("{tname} has disabled teleport requests.") }),
            );
            return;
        }

        let caller_name = caller.name(host).unwrap_or_else(|| "Player".to_string());
        let resolved_target_name = target.name(host).unwrap_or_else(|| target_name.to_string());
        let timeout = Duration::from_secs(cfg.tpa.request_timeout_seconds.max(5));

        let req = TpaRequest {
            requester: caller.uuid(),
            requester_name: caller_name.clone(),
            target: target.uuid(),
            target_name: resolved_target_name.clone(),
            direction,
            expires_at: Instant::now() + timeout,
        };

        {
            let mut guard = self
                .pending_by_target
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let queue = guard.entry(target.uuid()).or_default();
            // Deduplicate existing request from same requester so LIFO brings latest forward cleanly.
            queue.retain(|r| r.requester != caller.uuid());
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
                        if is_zh() { format!("已向 {resolved_target_name} 发送传送请求。") } else { format!("Teleport request sent to {resolved_target_name}.") }
                    }
                    TpaDirection::SummonHere => {
                        if is_zh() { format!("已向 {resolved_target_name} 发送召唤传送请求。") } else { format!("Summon request sent to {resolved_target_name}.") }
                    }
                },
            ),
        );

        let action_desc = match direction {
            TpaDirection::ToTarget => if is_zh() { format!("{caller_name} 请求传送到你的位置。") } else { format!("{caller_name} wants to teleport to you. ") },
            TpaDirection::SummonHere => {
                if is_zh() { format!("{caller_name} 请求将你传送到 TA 的位置。") } else { format!("{caller_name} wants to summon you to their location. ") }
            }
        };
        let mut msg = text::prefixed(prefix, action_desc, "yellow");
        msg = msg.append(text::clickable_command(
            tr("[接受] ", "[Accept] "),
            "green",
            &format!("/tpaccept {caller_name}"),
            tr("点击接受该传送请求", "Click to accept teleport request"),
        ));
        msg = msg.append(text::clickable_command(
            tr("[拒绝]", "[Deny]"),
            "red",
            &format!("/tpdeny {caller_name}"),
            tr("点击拒绝该传送请求", "Click to deny teleport request"),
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
        if !permissions::has_perm(host, caller, &TPACCEPT_USE) {
            let _ = caller.tell(host, text::error(prefix, tr("你没有权限执行此操作。", "No permission.")));
            return;
        }
        let Some(req) = self.pop_request(caller.uuid(), requester_filter) else {
            let _ = caller.tell(host, text::warn(prefix, tr("当前没有待处理的传送请求。", "No pending teleport request.")));
            return;
        };
        if Instant::now() >= req.expires_at {
            let _ = caller.tell(host, text::warn(prefix, tr("该传送请求已过期。", "That teleport request has expired.")));
            return;
        }
        let Some(requester) = host.player(req.requester) else {
            let _ = caller.tell(
                host,
                text::warn(prefix, if is_zh() { format!("{} 已离线。", req.requester_name) } else { format!("{} is no longer online.", req.requester_name) }),
            );
            return;
        };

        let _ = caller.tell(
            host,
            text::success(
                prefix,
                if is_zh() { format!("已接受来自 {} 的传送请求。", req.requester_name) } else { format!("Accepted teleport request from {}.", req.requester_name) },
            ),
        );

        match req.direction {
            TpaDirection::ToTarget => {
                engine.request_teleport(
                    host,
                    db,
                    cfg,
                    requester,
                    TeleportTarget::Player(caller.uuid()),
                    "tpa",
                    cfg.tpa.cooldown_seconds,
                    &BYPASS_CD_TPA,
                    true,
                    if is_zh() { format!("已传送至 {} 身边。", req.target_name) } else { format!("Teleported to {}.", req.target_name) },
                );
            }
            TpaDirection::SummonHere => {
                engine.request_teleport(
                    host,
                    db,
                    cfg,
                    caller,
                    TeleportTarget::Player(requester.uuid()),
                    "tpa",
                    cfg.tpa.cooldown_seconds,
                    &BYPASS_CD_TPA,
                    true,
                    if is_zh() { format!("已传送至 {} 身边。", req.requester_name) } else { format!("Teleported to {}.", req.requester_name) },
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
        if !permissions::has_perm(host, caller, &TPDENY_USE) {
            let _ = caller.tell(host, text::error(prefix, tr("你没有权限执行此操作。", "No permission.")));
            return;
        }
        let Some(req) = self.pop_request(caller.uuid(), requester_filter) else {
            let _ = caller.tell(host, text::warn(prefix, tr("当前没有可拒绝的传送请求。", "No pending teleport request to deny.")));
            return;
        };
        let _ = caller.tell(
            host,
            text::info(prefix, if is_zh() { format!("已拒绝来自 {} 的传送请求。", req.requester_name) } else { format!("Denied request from {}.", req.requester_name) }),
        );
        if let Some(requester) = host.player(req.requester) {
            let _ = requester.tell(
                host,
                text::warn(prefix, if is_zh() { format!("{} 拒绝了你的传送请求。", req.target_name) } else { format!("{} denied your teleport request.", req.target_name) }),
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
        if !permissions::has_perm(host, caller, &TPACANCEL_USE) {
            let _ = caller.tell(host, text::error(prefix, tr("你没有权限执行此操作。", "No permission.")));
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
                    let matches = queue[i].requester == caller.uuid()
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
            let _ = caller.tell(host, text::warn(prefix, tr("没有找到你发出的待处理传送请求。", "No outgoing teleport request found.")));
            return;
        }
        for r in removed {
            if let Some(t) = host.player(r.target) {
                let _ = t.tell(
                    host,
                    text::info(
                        prefix,
                        if is_zh() { format!("{} 取消了传送请求。", r.requester_name) } else { format!("{} cancelled their teleport request.", r.requester_name) },
                    ),
                );
            }
        }
        let _ = caller.tell(host, text::success(prefix, tr("已取消待处理的传送请求。", "Cancelled pending teleport request(s).")));
    }

    pub fn cmd_tptoggle(&self, host: &mut dyn ServerHost, db: &Database, cfg: &AkaiConfig, caller: PlayerRef) {
        let prefix = &cfg.general.message_prefix;
        if !permissions::has_perm(host, caller, &TPTOGGLE_USE) {
            let _ = caller.tell(host, text::error(prefix, tr("你没有权限执行此操作。", "No permission.")));
            return;
        }
        let cur = db.is_ignoring_tpa(caller.uuid()).unwrap_or(false);
        let next = !cur;
        if let Err(e) = db.set_ignoring_tpa(caller.uuid(), next) {
            let _ = caller.tell(host, text::error(prefix, if is_zh() { format!("数据库错误：{e}") } else { format!("Database error: {e}") }));
            return;
        }
        let msg = if next {
            tr("已关闭 TPA 接收（将忽略其他玩家的传送请求）。", "TPA requests disabled (you will ignore incoming requests).")
        } else {
            tr("已开启 TPA 接收。", "TPA requests enabled.")
        };
        let _ = caller.tell(host, text::success(prefix, msg));
    }

    pub fn pop_request(&self, target: u128, requester_filter: Option<&str>) -> Option<TpaRequest> {
        let mut guard = self
            .pending_by_target
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let queue = guard.get_mut(&target)?;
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
