use crate::util::i18n;
pub mod engine;
pub mod homes;
pub mod rtp;
pub mod tpa;
pub mod warps;

use mod_api::{
    AttackEntityEvent, Flow, LivingDeathEvent, LivingIncomingDamageEvent, PlayerRef, Registrar,
    ServerHost,
};

use crate::config::AkaiConfig;
use crate::db::{Database, PositionCache};
use crate::permissions::{self, BACK_PREVIOUS, BACK_USE, BYPASS_CD_ALL};
use crate::util::text;

use engine::{TeleportEngine, TeleportTarget, is_world_restricted};
use rtp::RtpManager;
use tpa::{TpaDirection, TpaManager};

#[derive(Default)]
pub struct TeleportModule {
    pub engine: TeleportEngine,
    pub tpa: TpaManager,
    pub rtp: RtpManager,
}

impl TeleportModule {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register_tickets(&self, r: &mut dyn Registrar) {
        let controller = r.register_ticket_controller("rtp", false);
        self.rtp.set_ticket_controller(controller);
    }

    pub fn on_player_logged_in(&self, host: &dyn mod_api::Host, db: &Database, cache: &PositionCache, player: PlayerRef) {
        let uuid = player.uuid();
        let name = player.name(host).unwrap_or_else(|| "Unknown".to_string());
        let _ = db.upsert_player(uuid, &name);
        cache.refresh_player_homes(db, uuid);
        self.engine.register_player(uuid, player.entity().id() as i32);
    }

    pub fn on_player_logged_out(&self, host: &mut dyn ServerHost, cache: &PositionCache, uuid: u128) {
        cache.drop_player_homes(uuid);
        self.engine.on_player_logged_out(uuid);
        self.tpa.on_player_logged_out(uuid);
        self.rtp.release_player(host, uuid);
    }

    pub fn on_server_stopping(&self, host: &mut dyn ServerHost) {
        self.rtp.release_all(host);
    }

    pub fn on_server_tick_end(&self, host: &mut dyn ServerHost, db: &Database, cfg: &AkaiConfig) {
        self.tpa.purge_expired(host, cfg);
        self.rtp.tick_end(host, db, cfg, &self.engine);
        self.engine.tick_end(host, db, cfg);
    }

    pub fn on_living_incoming_damage(
        &self,
        level: &mut dyn mod_api::LevelRandomHost,
        event: &mut LivingIncomingDamageEvent<'_>,
        cfg: &AkaiConfig,
    ) -> Flow {
        self.engine.on_living_incoming_damage(level, event, cfg)
    }

    pub fn on_attack_entity(&self, host: &mut dyn ServerHost, event: &mut AttackEntityEvent<'_>) {
        self.engine.on_attack_entity(host, event);
    }

    pub fn on_living_death(
        &self,
        host: &mut dyn ServerHost,
        event: &LivingDeathEvent<'_>,
        db: &Database,
        cfg: &AkaiConfig,
    ) {
        self.engine.on_living_death(host, event, db, cfg);
    }

    pub fn handle_back(
        &self,
        host: &mut dyn ServerHost,
        db: &Database,
        cfg: &AkaiConfig,
        caller: PlayerRef,
    ) {
        let prefix = &cfg.general.message_prefix;
        let uuid = caller.uuid();
        if !cfg.teleport_common.enabled || !cfg.teleport_common.enable_back {
            let _ = caller.tell(host, text::error(prefix, &i18n::get_for_player(uuid, "teleport.back.disabled")));
            return;
        }
        if !permissions::has_perm(host, caller, &BACK_USE)
            || !permissions::has_perm(host, caller, &BACK_PREVIOUS)
        {
            let _ = caller.tell(host, text::error(prefix, &i18n::get_for_player(uuid, "common.no_permission")));
            return;
        }
        let pos = match db.get_last_position(uuid) {
            Ok(Some(p)) => p,
            Ok(None) => {
                let _ = caller.tell(host, text::warn(prefix, &i18n::get_for_player(uuid, "teleport.back.no_previous")));
                return;
            }
            Err(e) => {
                let _ = caller.tell(host, text::error(prefix, i18n::fmt_for_player(uuid, "teleport.back.db_error", &[("err", &e)])));
                return;
            }
        };
        if is_world_restricted(&pos.world, &cfg.teleport_common.back_restricted_worlds) {
            let _ = caller.tell(
                host,
                text::error(prefix, &i18n::get_for_player(uuid, "teleport.back.restricted_dimension")),
            );
            return;
        }

        self.engine.request_teleport(
            host,
            db,
            cfg,
            caller,
            TeleportTarget::Position(pos),
            "back",
            cfg.teleport_common.back_cooldown_seconds,
            &BYPASS_CD_ALL,
            true,
            i18n::get_for_player(uuid, "teleport.back.returned"),
        );
    }

    pub fn dispatch_command(
        &self,
        host: &mut dyn ServerHost,
        db: &Database,
        cache: &PositionCache,
        cfg: &AkaiConfig,
        caller: PlayerRef,
        cmd_name: &str,
        args: &[&str],
    ) -> bool {
        let uuid = caller.uuid();
        if !cfg.teleport_common.enabled {
            let _ = caller.tell(
                host,
                text::error(&cfg.general.message_prefix, &i18n::get_for_player(uuid, "teleport.disabled_all")),
            );
            return true;
        }
        match cmd_name {
            "tpa" => {
                if let Some(&target) = args.first() {
                    self.tpa
                        .cmd_tpa(host, db, cfg, caller, target, TpaDirection::ToTarget);
                } else {
                    let _ = caller.tell(host, text::warn(&cfg.general.message_prefix, &i18n::get_for_player(uuid, "teleport.usage.tpa")));
                }
                true
            }
            "tpahere" => {
                if let Some(&target) = args.first() {
                    self.tpa
                        .cmd_tpa(host, db, cfg, caller, target, TpaDirection::SummonHere);
                } else {
                    let _ = caller.tell(host, text::warn(&cfg.general.message_prefix, &i18n::get_for_player(uuid, "teleport.usage.tpahere")));
                }
                true
            }
            "tpaccept" | "tpyes" => {
                self.tpa.cmd_tpaccept(host, db, cfg, &self.engine, caller, args.first().copied());
                true
            }
            "tpdeny" | "tpno" => {
                self.tpa.cmd_tpdeny(host, cfg, caller, args.first().copied());
                true
            }
            "tpacancel" => {
                self.tpa.cmd_tpacancel(host, cfg, caller, args.first().copied());
                true
            }
            "tptoggle" => {
                self.tpa.cmd_tptoggle(host, db, cfg, caller);
                true
            }
            "home" => {
                homes::handle_home_command(host, db, cache, cfg, &self.engine, caller, args);
                true
            }
            "sethome" => {
                homes::handle_sethome(host, db, cache, cfg, caller, args.first().copied());
                true
            }
            "delhome" => {
                if let Some(&name) = args.first() {
                    homes::handle_delhome(host, db, cache, cfg, caller, name);
                } else {
                    let _ = caller.tell(host, text::warn(&cfg.general.message_prefix, &i18n::get_for_player(uuid, "teleport.usage.delhome")));
                }
                true
            }
            "homes" => {
                homes::handle_homes_list(host, db, cfg, caller, args.first().copied());
                true
            }
            "warp" => {
                warps::handle_warp_command(host, db, cache, cfg, &self.engine, caller, args);
                true
            }
            "setwarp" => {
                if let Some(&name) = args.first() {
                    let desc = (args.len() > 1).then(|| args[1..].join(" "));
                    warps::handle_setwarp(host, db, cache, cfg, caller, name, desc.as_deref());
                } else {
                    let _ = caller.tell(
                        host,
                        text::warn(&cfg.general.message_prefix, &i18n::get_for_player(uuid, "teleport.usage.setwarp")),
                    );
                }
                true
            }
            "delwarp" => {
                if let Some(&name) = args.first() {
                    warps::handle_delwarp(host, db, cache, cfg, caller, name);
                } else {
                    let _ = caller.tell(host, text::warn(&cfg.general.message_prefix, &i18n::get_for_player(uuid, "teleport.usage.delwarp")));
                }
                true
            }
            "warps" => {
                warps::handle_warps_list(host, db, cfg, caller);
                true
            }
            "rtp" => {
                let target_world = args.first().copied();
                let target_player_name = args.get(1).copied();
                self.rtp.start_rtp(
                    host,
                    db,
                    cfg,
                    &self.engine,
                    caller,
                    target_world,
                    target_player_name,
                );
                true
            }
            "back" | "deathback" => {
                self.handle_back(host, db, cfg, caller);
                true
            }
            _ => false,
        }
    }
}
