use crate::util::i18n;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use mod_api::{
    AttackEntityEvent, Host, LevelRandomHost, LivingDeathEvent, LivingIncomingDamageEvent,
    PermissionNode, PlayerRef, ServerHost, SoundSource,
};

use crate::config::AkaiConfig;
use crate::db::{Database, SavedPosition};
use crate::permissions::{
    self, BYPASS_CD_ALL, BYPASS_CROSS_DIM, BYPASS_DAMAGE_CANCEL, BYPASS_MOVE_CANCEL, BYPASS_WARMUP,
};
use crate::util::text;

#[derive(Clone, Debug)]
pub enum TeleportTarget {
    Position(SavedPosition),
    Player(u128),
}

#[derive(Clone, Debug)]
pub struct WarmupTask {
    pub uuid: u128,
    pub origin_world: String,
    pub origin_pos: [f64; 3],
    pub complete_at: Instant,
    pub damaged: bool,
    pub target: TeleportTarget,
    pub cooldown_action: &'static str,
    pub cooldown_secs: u64,
    pub cooldown_bypass: &'static PermissionNode,
    pub cooldown_owner: Option<u128>,
    pub record_back: bool,
    pub success_msg: String,
}

#[derive(Default)]
pub struct TeleportEngine {
    warmups: Mutex<HashMap<u128, WarmupTask>>,
    invuln_until: Mutex<HashMap<u128, Instant>>,
    entity_to_uuid: Mutex<HashMap<i32, u128>>,
}

impl TeleportEngine {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register_player(&self, uuid: u128, entity_id: i32) {
        let mut map = self
            .entity_to_uuid
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        map.retain(|_, v| *v != uuid);
        map.insert(entity_id, uuid);
    }

    pub fn has_pending_warmup(&self, uuid: u128) -> bool {
        self.warmups
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key(&uuid)
    }

    pub fn on_player_logged_out(&self, uuid: u128) {
        self.warmups
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&uuid);
        self.invuln_until
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&uuid);
        self.entity_to_uuid
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|_, v| *v != uuid);
    }

    pub fn on_living_incoming_damage(
        &self,
        _level: &mut dyn LevelRandomHost,
        event: &mut LivingIncomingDamageEvent<'_>,
        cfg: &AkaiConfig,
    ) -> mod_api::Flow {
        let maybe_uuid = self
            .entity_to_uuid
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&event.entity)
            .copied();
        let Some(uuid) = maybe_uuid else {
            return mod_api::Flow::Continue;
        };

        let is_invuln = {
            let mut inv = self.invuln_until.lock().unwrap_or_else(|e| e.into_inner());
            match inv.get(&uuid) {
                Some(&until) if Instant::now() < until => true,
                Some(_) => {
                    inv.remove(&uuid);
                    false
                }
                None => false,
            }
        };
        if is_invuln {
            event.cancelled = true;
            return mod_api::Flow::Cancel;
        }

        if cfg.teleport_common.cancel_on_damage && !event.cancelled && event.container.new_damage() > 0.0 {
            let mut warmups = self.warmups.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(w) = warmups.get_mut(&uuid) {
                w.damaged = true;
            }
        }
        mod_api::Flow::Continue
    }

    pub fn on_attack_entity(&self, host: &mut dyn ServerHost, _event: &mut AttackEntityEvent<'_>) {
        if let Some(player) = host.players().acting_player() {
            // Attacking cancels post-teleport invulnerability early to match fair PvP expectations.
            self.invuln_until
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&player.uuid());
        }
    }

    pub fn on_living_death(
        &self,
        host: &mut dyn ServerHost,
        event: &LivingDeathEvent<'_>,
        db: &Database,
        cfg: &AkaiConfig,
    ) {
        let maybe_uuid = self
            .entity_to_uuid
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&(event.entity as i32))
            .copied();
        let Some(uuid) = maybe_uuid else {
            return;
        };
        self.warmups
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&uuid);
        self.invuln_until
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&uuid);
        if !cfg.teleport_common.enable_back || !cfg.teleport_common.back_on_death {
            return;
        }
        let Some(player) = host.player(uuid) else {
            return;
        };
        if let Some(pos) = capture_player_position(host, player)
            && !is_world_restricted(&pos.world, &cfg.teleport_common.back_restricted_worlds)
        {
            let _ = db.set_last_position(uuid, &pos);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn request_teleport(
        &self,
        host: &mut dyn ServerHost,
        db: &Database,
        cfg: &AkaiConfig,
        player: PlayerRef,
        target: TeleportTarget,
        cooldown_action: &'static str,
        cooldown_secs: u64,
        cooldown_bypass: &'static PermissionNode,
        record_back: bool,
        success_msg: String,
    ) {
        self.request_teleport_with_cooldown_owner(
            host,
            db,
            cfg,
            player,
            target,
            cooldown_action,
            cooldown_secs,
            cooldown_bypass,
            None,
            record_back,
            success_msg,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn request_teleport_with_cooldown_owner(
        &self,
        host: &mut dyn ServerHost,
        db: &Database,
        cfg: &AkaiConfig,
        player: PlayerRef,
        target: TeleportTarget,
        cooldown_action: &'static str,
        cooldown_secs: u64,
        cooldown_bypass: &'static PermissionNode,
        cooldown_owner: Option<u128>,
        record_back: bool,
        success_msg: String,
    ) {
        let prefix = &cfg.general.message_prefix;
        let uuid = player.uuid();
        let Some(current_pos) = capture_player_position(host, player) else {
            let _ = player.tell(host, text::error(prefix, &i18n::get_for_player(uuid, "teleport.engine.position_unavailable")));
            return;
        };

        let target_world = match &target {
            TeleportTarget::Position(p) => Some(p.world.clone()),
            TeleportTarget::Player(t_uuid) => {
                let Some(tp) = host.player(*t_uuid) else {
                    let _ = player.tell(
                        host,
                        text::error(prefix, &i18n::get_for_player(uuid, "teleport.engine.target_offline")),
                    );
                    return;
                };
                tp.dimension(host).map(|d| d.to_string())
            }
        };
        if let Some(ref dst_world) = target_world
            && !dst_world.eq_ignore_ascii_case(&current_pos.world)
            && !cfg.teleport_common.allow_cross_dimension
            && !permissions::has_perm(host, player, &BYPASS_CROSS_DIM)
        {
            let _ = player.tell(
                host,
                text::error(prefix, &i18n::get_for_player(uuid, "teleport.engine.cross_dimension_disabled")),
            );
            return;
        }

        if cooldown_secs > 0 && cooldown_owner.is_none() && !is_cooldown_bypassed(host, player, cooldown_bypass) {
            match db.get_cooldown_remaining_ms(uuid, cooldown_action) {
                Ok(ms) if ms > 0 => {
                    let secs = (ms + 999) / 1000;
                    let _ = player.tell(
                        host,
                        text::warn(
                            prefix,
                            i18n::fmt_for_player(uuid, "teleport.engine.cooldown", &[("action", cooldown_action), ("secs", &secs.to_string())]),
                        ),
                    );
                    return;
                }
                Err(e) => log::warn!("cooldown read error: {e}"),
                _ => {}
            }
        }

        let warmup_secs = if permissions::has_perm(host, player, &BYPASS_WARMUP) {
            0
        } else {
            cfg.teleport_common.warmup_seconds
        };

        if warmup_secs == 0 {
            self.execute_teleport(
                host,
                db,
                cfg,
                player,
                &target,
                cooldown_action,
                cooldown_secs,
                cooldown_bypass,
                cooldown_owner,
                record_back,
                &success_msg,
            );
            return;
        }

        self.register_player(uuid, player.entity().id() as i32);
        let task = WarmupTask {
            uuid,
            origin_world: current_pos.world,
            origin_pos: [current_pos.x, current_pos.y, current_pos.z],
            complete_at: Instant::now() + Duration::from_secs(u64::from(warmup_secs)),
            damaged: false,
            target,
            cooldown_action,
            cooldown_secs,
            cooldown_bypass,
            cooldown_owner,
            record_back,
            success_msg,
        };
        self.warmups
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(uuid, task);
        let _ = player.tell(
            host,
            text::info(
                prefix,
                i18n::fmt_for_player(uuid, "teleport.engine.warmup", &[("secs", &warmup_secs.to_string())]),
            ),
        );
    }

    pub fn tick_end(&self, host: &mut dyn ServerHost, db: &Database, cfg: &AkaiConfig) {
        let now = Instant::now();
        {
            let mut inv = self.invuln_until.lock().unwrap_or_else(|e| e.into_inner());
            inv.retain(|_, until| *until > now);
        }

        let keys: Vec<u128> = {
            let guard = self.warmups.lock().unwrap_or_else(|e| e.into_inner());
            guard.keys().copied().collect()
        };

        for uuid in keys {
            let task = {
                let mut guard = self.warmups.lock().unwrap_or_else(|e| e.into_inner());
                guard.remove(&uuid)
            };
            let Some(task) = task else {
                continue;
            };
            let Some(player) = host.player(uuid) else {
                continue;
            };

            if task.damaged
                && cfg.teleport_common.cancel_on_damage
                && !permissions::has_perm(host, player, &BYPASS_DAMAGE_CANCEL)
            {
                let _ = player.tell(
                    host,
                    text::warn(
                        &cfg.general.message_prefix,
                        &i18n::get_for_player(uuid, "teleport.engine.cancelled_damage"),
                    ),
                );
                continue;
            }

            if cfg.teleport_common.cancel_on_move
                && !permissions::has_perm(host, player, &BYPASS_MOVE_CANCEL)
            {
                let moved = match capture_player_position(host, player) {
                    Some(cur) => {
                        cur.world != task.origin_world
                            || exceeds_move_threshold(
                                task.origin_pos,
                                [cur.x, cur.y, cur.z],
                                cfg.teleport_common.move_cancel_distance,
                            )
                    }
                    None => true,
                };
                if moved {
                    let _ = player.tell(
                        host,
                        text::warn(
                            &cfg.general.message_prefix,
                            &i18n::get_for_player(uuid, "teleport.engine.cancelled_move"),
                        ),
                    );
                    continue;
                }
            }

            if now >= task.complete_at {
                self.execute_teleport(
                    host,
                    db,
                    cfg,
                    player,
                    &task.target,
                    task.cooldown_action,
                    task.cooldown_secs,
                    task.cooldown_bypass,
                    task.cooldown_owner,
                    task.record_back,
                    &task.success_msg,
                );
            } else {
                self.warmups
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(uuid, task);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn execute_teleport(
        &self,
        host: &mut dyn ServerHost,
        db: &Database,
        cfg: &AkaiConfig,
        player: PlayerRef,
        target: &TeleportTarget,
        cooldown_action: &'static str,
        cooldown_secs: u64,
        cooldown_bypass: &'static PermissionNode,
        cooldown_owner: Option<u128>,
        record_back: bool,
        success_msg: &str,
    ) -> bool {
        let prefix = &cfg.general.message_prefix;
        let uuid = player.uuid();
        let old_pos = capture_player_position(host, player);

        let dst = match target {
            TeleportTarget::Position(p) => p.clone(),
            TeleportTarget::Player(t_uuid) => {
                let Some(tp) = host.player(*t_uuid) else {
                    let _ = player.tell(host, text::error(prefix, &i18n::get_for_player(uuid, "teleport.engine.target_offline")));
                    return false;
                };
                let Some(pos) = capture_player_position(host, tp) else {
                    let _ = player.tell(host, text::error(prefix, &i18n::get_for_player(uuid, "teleport.engine.target_position_unavailable")));
                    return false;
                };
                pos
            }
        };

        let same_world = old_pos
            .as_ref()
            .is_some_and(|p| p.world.eq_ignore_ascii_case(&dst.world));
        if !same_world
            && !cfg.teleport_common.allow_cross_dimension
            && !permissions::has_perm(host, player, &BYPASS_CROSS_DIM)
        {
            let _ = player.tell(
                host,
                text::error(prefix, &i18n::get_for_player(uuid, "teleport.engine.cross_dimension_disabled")),
            );
            return false;
        }

        if !dst.x.is_finite()
            || !dst.y.is_finite()
            || !dst.z.is_finite()
            || dst.x.abs() > 29_999_984.0
            || dst.z.abs() > 29_999_984.0
            || !(-2048.0..=2048.0).contains(&dst.y)
        {
            let _ = player.tell(host, text::error(prefix, &i18n::get_for_player(uuid, "teleport.engine.teleport_failed")));
            return false;
        }
        let yaw = if dst.yaw.is_finite() { dst.yaw } else { 0.0 };
        let pitch = if dst.pitch.is_finite() { dst.pitch } else { 0.0 };
        let dst = SavedPosition { yaw, pitch, ..dst };

        let ent = player.entity();
        let _ = ent.reset_fall_distance(host);
        let ok = if same_world {
            ent.teleport_to(host, [dst.x, dst.y, dst.z], Some([dst.yaw, dst.pitch]))
        } else {
            ent.teleport_to_level(
                host,
                &dst.world,
                [dst.x, dst.y, dst.z],
                Some([dst.yaw, dst.pitch]),
            )
        };

        if !ok {
            let _ = player.tell(host, text::error(prefix, &i18n::get_for_player(uuid, "teleport.engine.teleport_failed")));
            return false;
        }

        let post_ent = host.player(uuid).map_or(ent, |p| p.entity());
        let _ = post_ent.reset_fall_distance(host);
        self.register_player(uuid, post_ent.id() as i32);

        if record_back
            && cfg.teleport_common.enable_back
            && let Some(prev) = old_pos
            && !is_world_restricted(&prev.world, &cfg.teleport_common.back_restricted_worlds)
        {
            let _ = db.set_last_position(uuid, &prev);
        }

        if cooldown_secs > 0 {
            let cd_uuid = cooldown_owner.unwrap_or(uuid);
            let bypassed = host
                .player(cd_uuid)
                .is_some_and(|p| is_cooldown_bypassed(host, p, cooldown_bypass));
            if !bypassed {
                let _ = db.set_cooldown(cd_uuid, cooldown_action, cooldown_secs);
            }
        }

        if cfg.teleport_common.invulnerability_seconds > 0 {
            self.invuln_until.lock().unwrap_or_else(|e| e.into_inner()).insert(
                uuid,
                Instant::now() + Duration::from_secs(u64::from(cfg.teleport_common.invulnerability_seconds)),
            );
        }

        let _ = player.play_sound(
            host,
            "minecraft:entity.enderman.teleport",
            SoundSource::Players,
            0.7,
            1.0,
        );
        let _ = player.tell(host, text::success(prefix, success_msg));
        true
    }
}

pub fn capture_player_position(host: &dyn Host, player: PlayerRef) -> Option<SavedPosition> {
    let world = player.dimension(host)?.to_string();
    let ent = player.entity();
    let pos = ent.position(host)?;
    if !pos.iter().all(|v| v.is_finite()) {
        return None;
    }
    let rot = ent.rotation(host).unwrap_or([0.0, 0.0]);
    Some(SavedPosition {
        world,
        x: pos[0],
        y: pos[1],
        z: pos[2],
        yaw: if rot[0].is_finite() { rot[0] } else { 0.0 },
        pitch: if rot[1].is_finite() { rot[1] } else { 0.0 },
    })
}

pub fn exceeds_move_threshold(origin: [f64; 3], current: [f64; 3], max_dist: f64) -> bool {
    let dx = current[0] - origin[0];
    let dy = current[1] - origin[1];
    let dz = current[2] - origin[2];
    let dist_sq = dx * dx + dy * dy + dz * dz;
    !(dist_sq.is_finite() && max_dist.is_finite() && max_dist >= 0.0 && dist_sq <= max_dist * max_dist)
}

pub fn is_world_restricted(world: &str, restricted: &[String]) -> bool {
    restricted.iter().any(|w| w.eq_ignore_ascii_case(world))
}

pub fn is_cooldown_bypassed(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    specific: &PermissionNode,
) -> bool {
    permissions::has_perm(host, player, &BYPASS_CD_ALL)
        || permissions::has_perm(host, player, specific)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn move_threshold_uses_euclidean_xyz_ignoring_rotation() {
        let origin = [10.0, 64.0, -5.0];
        assert!(!exceeds_move_threshold(origin, [10.1, 64.0, -5.0], 0.2));
        assert!(exceeds_move_threshold(origin, [10.25, 64.0, -5.0], 0.2));
        assert!(exceeds_move_threshold(origin, [10.0, 64.3, -5.0], 0.2));
    }

    #[test]
    fn move_threshold_fails_closed_on_nan_and_infinity() {
        assert!(exceeds_move_threshold([0.0, 64.0, 0.0], [f64::NAN, 64.0, 0.0], 1.0));
        assert!(exceeds_move_threshold([0.0, 64.0, 0.0], [f64::INFINITY, 64.0, 0.0], 1.0));
        assert!(exceeds_move_threshold([0.0, 64.0, 0.0], [0.0, 64.0, 0.0], f64::NAN));
    }
}
