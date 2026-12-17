use crate::util::i18n;
use std::collections::HashMap;
use std::f64::consts::TAU;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use mod_api::{
    BlockFace, ChunkRequestTicket, ChunkTicketState, Heightmap, Host, LevelRef, PlayerRef,
    ServerHost, SupportType, TicketController,
};

use crate::config::{AkaiConfig, RtpConfig};
use crate::db::{Database, SavedPosition};
use crate::permissions::{self, BYPASS_CD_RTP, RTP_OTHER, RTP_USE, RTP_WORLD_OTHER};
use crate::util::crypto::SplitMix64;
use crate::util::text;

use super::engine::{TeleportEngine, TeleportTarget, is_cooldown_bypassed};

const BORDER_SAFE_MARGIN: f64 = 16.0;
const CHUNK_TICKET_TIMEOUT: Duration = Duration::from_secs(15);
const CHUNK_INSET_OFFSETS: [(i32, i32); 5] = [(8, 8), (2, 2), (2, 13), (13, 2), (13, 13)];

#[derive(Debug)]
struct PendingRtpJob {
    target_player: u128,
    notify_caller: u128,
    world: String,
    candidates: Vec<[i32; 2]>,
    next_idx: usize,
    active_ticket: Option<(ChunkRequestTicket, [i32; 2])>,
    ticket_requested_at: Instant,
}

pub struct RtpManager {
    controller: OnceLock<TicketController>,
    jobs: Mutex<HashMap<u128, PendingRtpJob>>,
    rng: Mutex<SplitMix64>,
}

impl Default for RtpManager {
    fn default() -> Self {
        let seed = (crate::util::crypto::random_uuid() as u64) ^ 0x5254_505F_414B_4149;
        Self {
            controller: OnceLock::new(),
            jobs: Mutex::new(HashMap::new()),
            rng: Mutex::new(SplitMix64::new(seed)),
        }
    }
}

impl RtpManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_ticket_controller(&self, controller: TicketController) {
        let _ = self.controller.set(controller);
    }

    pub fn release_player(&self, host: &mut dyn ServerHost, uuid: u128) {
        let job = self
            .jobs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&uuid);
        if let Some(PendingRtpJob {
            active_ticket: Some((ticket, _)),
            ..
        }) = job
        {
            let _ = ticket.release(host);
        }
    }

    pub fn release_all(&self, host: &mut dyn ServerHost) {
        let all: Vec<(u128, PendingRtpJob)> = self
            .jobs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .drain()
            .collect();
        for (_, job) in all {
            if let Some((ticket, _)) = job.active_ticket {
                let _ = ticket.release(host);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn start_rtp(
        &self,
        host: &mut dyn ServerHost,
        db: &Database,
        cfg: &AkaiConfig,
        engine: &TeleportEngine,
        caller: PlayerRef,
        target_world_arg: Option<&str>,
        target_player_name: Option<&str>,
    ) {
        let prefix = &cfg.general.message_prefix;
        let caller_uuid = caller.uuid();
        if !cfg.rtp.enabled {
            let _ = caller.tell(host, text::error(prefix, &i18n::get_for_player(caller_uuid, "teleport.rtp.disabled")));
            return;
        }
        if !permissions::has_perm(host, caller, &RTP_USE) {
            let _ = caller.tell(host, text::error(prefix, &i18n::get_for_player(caller_uuid, "common.no_permission")));
            return;
        }

        let target = match target_player_name {
            Some(name) => {
                let Some(tp) = host.players().player_by_name(name) else {
                    let _ = caller.tell(
                        host,
                        text::error(
                            prefix,
                            i18n::fmt_for_player(caller_uuid, "teleport.tpa.player_offline", &[("name", name)]),
                        ),
                    );
                    return;
                };
                if tp.uuid() != caller_uuid && !permissions::has_perm(host, caller, &RTP_OTHER) {
                    let _ = caller.tell(host, text::error(prefix, &i18n::get_for_player(caller_uuid, "teleport.rtp.no_others_permission")));
                    return;
                }
                tp
            }
            None => caller,
        };

        if self
            .jobs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key(&target.uuid())
            || engine.has_pending_warmup(target.uuid())
        {
            let _ = caller.tell(host, text::warn(prefix, &i18n::get_for_player(caller_uuid, "teleport.rtp.searching")));
            return;
        }

        let Some(current_dim) = target.dimension(host).map(|d| d.to_string()) else {
            let _ = caller.tell(host, text::error(prefix, &i18n::get_for_player(caller_uuid, "common.dimension_unavailable")));
            return;
        };

        let target_world = match target_world_arg {
            Some(w) => {
                let norm = normalize_world_id(w);
                if !norm.eq_ignore_ascii_case(&current_dim) {
                    if !permissions::has_perm(host, caller, &RTP_WORLD_OTHER) {
                        let _ = caller.tell(
                            host,
                            text::error(prefix, &i18n::get_for_player(caller_uuid, "teleport.rtp.no_cross_dim_permission")),
                        );
                        return;
                    }
                    if !cfg.teleport_common.allow_cross_dimension
                        && !permissions::has_perm(host, target, &crate::permissions::BYPASS_CROSS_DIM)
                    {
                        let _ = caller.tell(
                            host,
                            text::error(prefix, &i18n::get_for_player(caller_uuid, "teleport.engine.cross_dimension_disabled")),
                        );
                        return;
                    }
                }
                norm
            }
            None => current_dim,
        };

        if !cfg.rtp.allowed_worlds.is_empty()
            && !cfg
                .rtp
                .allowed_worlds
                .iter()
                .any(|w| w.eq_ignore_ascii_case(&target_world))
        {
            let _ = caller.tell(
                host,
                text::error(prefix, i18n::fmt_for_player(caller_uuid, "teleport.rtp.world_not_allowed", &[("world", &target_world)])),
            );
            return;
        }

        if cfg.rtp.cooldown_seconds > 0 && !is_cooldown_bypassed(host, target, &BYPASS_CD_RTP) {
            if let Ok(ms) = db.get_cooldown_remaining_ms(target.uuid(), "rtp")
                && ms > 0
            {
                let secs = (ms + 999) / 1000;
                let _ = caller.tell(
                    host,
                    text::warn(prefix, i18n::fmt_for_player(caller_uuid, "teleport.rtp.cooldown", &[("secs", &secs.to_string())])),
                );
                return;
            }
        }

        let Some(level) = find_level_by_id(host, &target_world) else {
            let _ = caller.tell(
                host,
                text::error(prefix, i18n::fmt_for_player(caller_uuid, "teleport.rtp.world_not_loaded", &[("world", &target_world)])),
            );
            return;
        };

        let Some(&controller) = self.controller.get() else {
            let _ = caller.tell(host, text::error(prefix, &i18n::get_for_player(caller_uuid, "teleport.rtp.controller_unregistered")));
            return;
        };

        let border = level.world_border(host).unwrap_or([-29_999_984.0, -29_999_984.0, 29_999_984.0, 29_999_984.0]);
        let center = level
            .respawn_data(host)
            .map_or([0.0, 0.0], |r| [f64::from(r.pos[0]), f64::from(r.pos[2])]);

        let candidates: Vec<[i32; 2]> = {
            let mut rng = self.rng.lock().unwrap_or_else(|e| e.into_inner());
            (0..cfg.rtp.max_attempts.max(1))
                .map(|_| {
                    let [bx, bz] = sample_xz(&cfg.rtp, center, border, &mut rng);
                    [bx.div_euclid(16), bz.div_euclid(16)]
                })
                .collect()
        };

        // Release previous pending job for target player if any
        self.release_player(host, target.uuid());

        let first = candidates[0];
        let first_ticket = level
            .request_chunk(host, first, controller, true)
            .map(|t| (t, first));

        let job = PendingRtpJob {
            target_player: target.uuid(),
            notify_caller: caller_uuid,
            world: target_world,
            candidates,
            next_idx: 1,
            active_ticket: first_ticket,
            ticket_requested_at: Instant::now(),
        };
        self.jobs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(target.uuid(), job);

        let _ = caller.tell(host, text::info(prefix, &i18n::get_for_player(caller_uuid, "teleport.rtp.searching")));
    }

    pub fn tick_end(
        &self,
        host: &mut dyn ServerHost,
        db: &Database,
        cfg: &AkaiConfig,
        engine: &TeleportEngine,
    ) {
        let uuids: Vec<u128> = {
            let guard = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
            guard.keys().copied().collect()
        };
        if uuids.is_empty() {
            return;
        }

        let Some(&controller) = self.controller.get() else {
            return;
        };

        for uuid in uuids {
            let maybe_job = self
                .jobs
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&uuid);
            let Some(mut job) = maybe_job else {
                continue;
            };

            let Some(target_player) = host.player(job.target_player) else {
                if let Some((t, _)) = job.active_ticket {
                    let _ = t.release(host);
                }
                continue;
            };
            let Some(level) = find_level_by_id(host, &job.world) else {
                if let Some((t, _)) = job.active_ticket {
                    let _ = t.release(host);
                }
                continue;
            };

            let Some((ticket, cpos)) = job.active_ticket.take() else {
                self.advance_or_fail(host, cfg, level, controller, job);
                continue;
            };

            match ticket.state(host) {
                Some(ChunkTicketState::Pending) => {
                    if job.ticket_requested_at.elapsed() >= CHUNK_TICKET_TIMEOUT {
                        let _ = ticket.release(host);
                        self.advance_or_fail(host, cfg, level, controller, job);
                    } else {
                        job.active_ticket = Some((ticket, cpos));
                        self.jobs
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .insert(uuid, job);
                    }
                }
                Some(ChunkTicketState::Ready) => {
                    let found = evaluate_chunk_for_safe_spot(host, level, &job.world, cpos, &cfg.rtp);
                    let _ = ticket.release(host);

                    if let Some(pos) = found {
                        let msg = i18n::fmt_for_player(
                            target_player.uuid(),
                            "teleport.rtp.teleported",
                            &[
                                ("world", &pos.world),
                                ("x", &format!("{:.0}", pos.x)),
                                ("y", &format!("{:.0}", pos.y)),
                                ("z", &format!("{:.0}", pos.z)),
                            ],
                        );
                        engine.request_teleport(
                            host,
                            db,
                            cfg,
                            target_player,
                            TeleportTarget::Position(pos),
                            "rtp",
                            cfg.rtp.cooldown_seconds,
                            &BYPASS_CD_RTP,
                            true,
                            msg,
                        );
                    } else {
                        self.advance_or_fail(host, cfg, level, controller, job);
                    }
                }
                Some(ChunkTicketState::Absent) | None | Some(_) => {
                    let _ = ticket.release(host);
                    self.advance_or_fail(host, cfg, level, controller, job);
                }
            }
        }
    }

    fn advance_or_fail(
        &self,
        host: &mut dyn ServerHost,
        cfg: &AkaiConfig,
        level: LevelRef,
        controller: TicketController,
        mut job: PendingRtpJob,
    ) {
        while job.next_idx < job.candidates.len() {
            let next_chunk = job.candidates[job.next_idx];
            job.next_idx += 1;
            if let Some(ticket) = level.request_chunk(host, next_chunk, controller, true) {
                let target_uuid = job.target_player;
                job.active_ticket = Some((ticket, next_chunk));
                job.ticket_requested_at = Instant::now();
                self.jobs
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(target_uuid, job);
                return;
            }
        }
        if let Some(caller) = host.player(job.notify_caller) {
            let _ = caller.tell(
                host,
                text::warn(
                    &cfg.general.message_prefix,
                    i18n::fmt_for_player(
                        job.notify_caller,
                        "teleport.rtp.failed",
                        &[("attempts", &job.candidates.len().to_string())],
                    ),
                ),
            );
        }
    }
}

pub fn find_level_by_id(host: &dyn ServerHost, world_id: &str) -> Option<LevelRef> {
    host.levels().list_levels().into_iter().find(|lvl| {
        lvl.dimension()
            .id(host)
            .is_some_and(|id| id.eq_ignore_ascii_case(world_id))
    })
}

pub fn normalize_world_id(raw: &str) -> String {
    if raw.contains(':') {
        raw.to_ascii_lowercase()
    } else {
        format!("minecraft:{}", raw.to_ascii_lowercase())
    }
}

/// Samples a clamped coordinate `[x, z]` in blocks around `center` inside `world_border` (`[min_x, min_z, max_x, max_z]`).
pub fn sample_xz(
    cfg: &RtpConfig,
    center: [f64; 2],
    world_border: [f64; 4],
    rng: &mut SplitMix64,
) -> [i32; 2] {
    let r_min = f64::from(cfg.min_radius);
    let r_max = f64::from(cfg.max_radius.max(cfg.min_radius));

    const WORLD_LIMIT: f64 = 29_999_984.0;
    let b0 = if world_border[0].is_finite() { world_border[0].clamp(-WORLD_LIMIT, WORLD_LIMIT) } else { -WORLD_LIMIT };
    let b1 = if world_border[1].is_finite() { world_border[1].clamp(-WORLD_LIMIT, WORLD_LIMIT) } else { -WORLD_LIMIT };
    let b2 = if world_border[2].is_finite() { world_border[2].clamp(-WORLD_LIMIT, WORLD_LIMIT) } else { WORLD_LIMIT };
    let b3 = if world_border[3].is_finite() { world_border[3].clamp(-WORLD_LIMIT, WORLD_LIMIT) } else { WORLD_LIMIT };
    let safe_min_x = b0 + BORDER_SAFE_MARGIN;
    let safe_min_z = b1 + BORDER_SAFE_MARGIN;
    let safe_max_x = b2 - BORDER_SAFE_MARGIN;
    let safe_max_z = b3 - BORDER_SAFE_MARGIN;

    let (min_x, max_x) = if safe_min_x <= safe_max_x {
        (safe_min_x, safe_max_x)
    } else {
        let mid = ((b0 + b2) * 0.5).clamp(-WORLD_LIMIT, WORLD_LIMIT);
        (mid, mid)
    };
    let (min_z, max_z) = if safe_min_z <= safe_max_z {
        (safe_min_z, safe_max_z)
    } else {
        let mid = ((b1 + b3) * 0.5).clamp(-WORLD_LIMIT, WORLD_LIMIT);
        (mid, mid)
    };

    let raw_cx = if center[0].is_finite() { center[0] } else { 0.0 };
    let raw_cz = if center[1].is_finite() { center[1] } else { 0.0 };
    let cx = raw_cx.clamp(min_x, max_x);
    let cz = raw_cz.clamp(min_z, max_z);

    let radius = if cfg.distribution.eq_ignore_ascii_case("normal") {
        let mut factor = 0.5;
        for _ in 0..16 {
            let u1 = rng.next_f64().max(1e-12);
            let u2 = rng.next_f64();
            let z = (-2.0 * u1.ln()).sqrt() * (TAU * u2).cos();
            let cand = cfg.normal_mean + cfg.normal_std_dev * z;
            if (0.0..=1.0).contains(&cand) {
                factor = cand;
                break;
            }
        }
        r_min + factor * (r_max - r_min)
    } else {
        let u = rng.next_f64();
        (r_min * r_min + u * (r_max * r_max - r_min * r_min)).sqrt()
    };

    let theta = rng.next_f64() * TAU;
    let x = (cx + radius * theta.cos()).clamp(min_x, max_x).round() as i32;
    let z = (cz + radius * theta.sin()).clamp(min_z, max_z).round() as i32;
    [x, z]
}

fn evaluate_chunk_for_safe_spot(
    host: &dyn Host,
    level: LevelRef,
    world: &str,
    chunk_pos: [i32; 2],
    cfg: &RtpConfig,
) -> Option<SavedPosition> {
    let (min_y, height) = level.height(host)?;
    let max_y = min_y + height - 2;
    let chunk = level.chunk_ref(host, chunk_pos)?;
    if !chunk.loaded(host) {
        return None;
    }

    let border = level
        .world_border(host)
        .unwrap_or([-29_999_984.0, -29_999_984.0, 29_999_984.0, 29_999_984.0]);
    let hmap = chunk.heightmap(host, Heightmap::MotionBlockingNoLeaves);
    let is_nether = world.eq_ignore_ascii_case("minecraft:the_nether");

    for (ox, oz) in CHUNK_INSET_OFFSETS {
        let (Some(wx), Some(wz)) = (
            chunk_pos[0].checked_mul(16).and_then(|v| v.checked_add(ox)),
            chunk_pos[1].checked_mul(16).and_then(|v| v.checked_add(oz)),
        ) else {
            continue;
        };
        let fx = f64::from(wx) + 0.5;
        let fz = f64::from(wz) + 0.5;
        if !border.iter().all(|v| v.is_finite())
            || fx <= border[0] + 1.0
            || fx >= border[2] - 1.0
            || fz <= border[1] + 1.0
            || fz >= border[3] - 1.0
        {
            continue;
        }

        if is_nether {
            // Strictly search below the y=128 bedrock roof in the Nether (`32..=122`).
            for y in (32..=122.min(max_y)).rev() {
                if is_column_safe(host, level, world, wx, y, wz, cfg) {
                    return Some(SavedPosition {
                        world: world.to_string(),
                        x: f64::from(wx) + 0.5,
                        y: f64::from(y),
                        z: f64::from(wz) + 0.5,
                        yaw: 0.0,
                        pitch: 0.0,
                    });
                }
            }
            continue;
        }

        if let Some(ref hm) = hmap
            && hm.len() >= 256
        {
            let h = i32::from(hm[(oz as usize) * 16 + (ox as usize)]);
            for dy in [0, 1, -1, -2] {
                let y = h + dy;
                if y >= min_y + 1
                    && y <= max_y
                    && is_column_safe(host, level, world, wx, y, wz, cfg)
                {
                    return Some(SavedPosition {
                        world: world.to_string(),
                        x: f64::from(wx) + 0.5,
                        y: f64::from(y),
                        z: f64::from(wz) + 0.5,
                        yaw: 0.0,
                        pitch: 0.0,
                    });
                }
            }
        }
    }
    None
}

fn is_column_safe(
    host: &dyn Host,
    level: LevelRef,
    _world: &str,
    wx: i32,
    stand_y: i32,
    wz: i32,
    cfg: &RtpConfig,
) -> bool {
    if let Some(biome) = level.biome_at(host, [wx, stand_y, wz])
        && cfg
            .blacklisted_biomes
            .iter()
            .any(|b| b.eq_ignore_ascii_case(&biome))
    {
        return false;
    }

    let floor_pos = [wx, stand_y - 1, wz];
    if !level
        .block_face_sturdy(host, floor_pos, BlockFace::Up, SupportType::Full)
        .unwrap_or(false)
    {
        return false;
    }
    if level.fluid_height(host, floor_pos).unwrap_or(1.0) > 0.0 {
        return false;
    }
    let Some(floor_blk) = level.block(host, floor_pos) else {
        return false;
    };
    let bid = floor_blk.id(host);
    if bid.ends_with("_leaves")
        || cfg
            .blacklisted_blocks
            .iter()
            .any(|b| b.eq_ignore_ascii_case(&bid))
    {
        return false;
    }

    // Two blocks of headroom at feet and head: no fluids, no collisions, no blacklisted blocks.
    for y in [stand_y, stand_y + 1] {
        let p = [wx, y, wz];
        if level.fluid_height(host, p).unwrap_or(1.0) > 0.0 {
            return false;
        }
        let Some(blk) = level.block(host, p) else {
            return false;
        };
        let bid = blk.id(host);
        if cfg
            .blacklisted_blocks
            .iter()
            .any(|b| b.eq_ignore_ascii_case(&bid))
        {
            return false;
        }
    }

    let aabb = [
        f64::from(wx) + 0.15,
        f64::from(stand_y) + 0.01,
        f64::from(wz) + 0.15,
        f64::from(wx) + 0.85,
        f64::from(stand_y) + 1.85,
        f64::from(wz) + 0.85,
    ];
    !level.has_collisions(host, aabb).unwrap_or(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_xz_respects_border_margin_and_radii() {
        let cfg = RtpConfig {
            min_radius: 100,
            max_radius: 500,
            distribution: "uniform_area".to_string(),
            ..Default::default()
        };
        let border = [-256.0, -256.0, 256.0, 256.0];
        let mut rng = SplitMix64::new(42);
        for _ in 0..64 {
            let [x, z] = sample_xz(&cfg, [0.0, 0.0], border, &mut rng);
            assert!((-240..=240).contains(&x));
            assert!((-240..=240).contains(&z));
        }

        let norm_cfg = RtpConfig {
            distribution: "normal".to_string(),
            min_radius: 50,
            max_radius: 200,
            ..Default::default()
        };
        for _ in 0..32 {
            let [x, z] = sample_xz(&norm_cfg, [0.0, 0.0], [-1000.0, -1000.0, 1000.0, 1000.0], &mut rng);
            let d = ((x as f64).hypot(z as f64)).round();
            assert!(d >= 49.0 && d <= 202.0);
        }
    }

    #[test]
    fn sample_xz_sanitizes_non_finite_border_and_center() {
        let cfg = RtpConfig::default();
        let mut rng = SplitMix64::new(7);
        let [x, z] = sample_xz(
            &cfg,
            [f64::NAN, f64::INFINITY],
            [f64::NEG_INFINITY, f64::NAN, f64::INFINITY, f64::NAN],
            &mut rng,
        );
        assert!((-29_999_984..=29_999_984).contains(&x));
        assert!((-29_999_984..=29_999_984).contains(&z));
    }
}
