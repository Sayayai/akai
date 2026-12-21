pub mod crypto;
pub mod protocol;
pub mod rendezvous;
pub mod server;
pub mod stun;

use std::sync::Mutex;

use crate::config::RealmConfig;

pub use crypto::{random_fingerprint, random_room_name};
pub use rendezvous::RealmUri;
pub use server::RealmServer;

#[derive(Default)]
pub struct RealmModule {
    inner: Mutex<Option<(RealmConfig, RealmServer)>>,
}

impl RealmModule {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn on_server_started(&self, cfg: &RealmConfig) {
        self.apply_config(cfg);
    }

    pub fn on_config_reloaded(&self, cfg: &RealmConfig) {
        self.apply_config(cfg);
    }

    pub fn apply_config(&self, cfg: &RealmConfig) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((prev_cfg, _)) = guard.as_ref() {
            if prev_cfg == cfg {
                return;
            }
        }
        if let Some((_, mut prev_server)) = guard.take() {
            prev_server.stop();
        }
        if !cfg.enabled {
            return;
        }
        match RealmServer::start(cfg.clone()) {
            Ok(srv) => {
                log::info!("[akai/realm] join URI: {}", srv.share_url());
                *guard = Some((cfg.clone(), srv));
            }
            Err(err) => {
                log::error!("[akai/realm] failed to start: {err}");
            }
        }
    }

    pub fn on_server_stopping(&self) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, mut srv)) = guard.take() {
            srv.stop();
        }
    }

    pub fn is_running(&self) -> bool {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some()
    }

    pub fn share_url(&self, cfg: &RealmConfig) -> Option<String> {
        if let Some((_, srv)) = self.inner.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            return Some(srv.share_url().to_string());
        }
        if cfg.room.trim().is_empty() || cfg.fingerprint.trim().is_empty() {
            return None;
        }
        RealmUri::parse(&cfg.rendezvous_url)
            .ok()
            .map(|u| u.share_url(cfg.room.trim(), cfg.fingerprint.trim()))
    }
}
