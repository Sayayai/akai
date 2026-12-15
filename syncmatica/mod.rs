pub mod exchange;
pub mod protocol;
pub mod quota;
pub mod storage;

use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};

use mod_api::{
    IPayloadContext, IPayloadHandler, PayloadBytes, PayloadHandleError, PayloadId, PlayerRef,
    Registrar, ServerHost,
};

use crate::config::ConfigManager;

use exchange::ExchangeEngine;
use protocol::CHANNEL_SYNCMATICA;

#[derive(Clone, Debug)]
pub struct PlacementSummary {
    pub id: String,
    pub display_name: String,
    pub file_name: String,
    pub owner_name: String,
    pub owner_uuid: String,
    pub dimension: String,
    pub position: [i32; 3],
    pub file_size_bytes: u64,
}

#[derive(Default)]
pub struct SyncmaticaModule {
    config: OnceLock<Arc<ConfigManager>>,
    engine: Mutex<ExchangeEngine>,
}

impl SyncmaticaModule {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn bind_config(&self, config: Arc<ConfigManager>) {
        let _ = self.config.set(config);
    }

    pub fn register_channels(self: &Arc<Self>, r: &mut dyn Registrar) {
        let mut handlers = r.payload_handlers();
        let mut ph = handlers.registrar("1");
        ph.play_raw(
            PayloadId(CHANNEL_SYNCMATICA.to_string()),
            Some(Arc::new(SyncmaticaPayloadBridge {
                module: Arc::clone(self),
            })),
        );
    }

    pub fn on_server_started(
        &self,
        world_dir: Option<&Path>,
        instance_dir: &Path,
        config: &ConfigManager,
    ) {
        let syncmatics_dir = config.resolve_syncmatics_dir(instance_dir);
        let placements_path = world_dir
            .unwrap_or(instance_dir)
            .join("syncmatica")
            .join("placements.json");

        let mut engine = self.engine.lock().unwrap_or_else(|e| e.into_inner());
        match engine.on_server_started(syncmatics_dir, placements_path) {
            Ok(count) => log::info!("[syncmatica] loaded {count} shared placement(s)"),
            Err(e) => log::error!("[syncmatica] failed to load placements: {e}"),
        }
    }

    pub fn on_server_stopping(&self) {
        let mut engine = self.engine.lock().unwrap_or_else(|e| e.into_inner());
        engine.on_server_stopping();
    }

    pub fn on_player_logged_in(&self, host: &mut dyn ServerHost, player: PlayerRef) {
        let Some(cfg) = self.config.get().map(|c| c.snapshot()) else {
            return;
        };
        let mut engine = self.engine.lock().unwrap_or_else(|e| e.into_inner());
        engine.on_player_logged_in(host, player, &cfg);
    }

    pub fn on_player_logged_out(&self, uuid: u128) {
        let mut engine = self.engine.lock().unwrap_or_else(|e| e.into_inner());
        let _ = engine.on_player_logged_out(uuid);
    }

    pub fn placement_count(&self) -> usize {
        self.engine
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .storage
            .len()
    }

    pub fn list_placements(&self) -> Vec<PlacementSummary> {
        let engine = self.engine.lock().unwrap_or_else(|e| e.into_inner());
        let mut out: Vec<PlacementSummary> = engine
            .storage
            .all()
            .map(|p| PlacementSummary {
                id: p.id.clone(),
                display_name: p.display_name.clone(),
                file_name: p.file_name.clone(),
                owner_name: p.owner.name.clone(),
                owner_uuid: p.owner.uuid.clone(),
                dimension: p.origin.dimension.clone(),
                position: p.origin.position,
                file_size_bytes: p.file_size_bytes,
            })
            .collect();
        out.sort_by(|a, b| a.display_name.cmp(&b.display_name).then(a.id.cmp(&b.id)));
        out
    }

    pub fn delete_placement(&self, host: &mut dyn ServerHost, id: &str) -> bool {
        let mut engine = self.engine.lock().unwrap_or_else(|e| e.into_inner());
        engine.delete_placement_and_broadcast(host, id)
    }

    fn handle_incoming(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        payload: &[u8],
    ) -> Result<(), String> {
        let Some(cfg) = self.config.get().map(|c| c.snapshot()) else {
            return Ok(());
        };
        let mut engine = self.engine.lock().unwrap_or_else(|e| e.into_inner());
        engine.handle_packet(host, player, payload, &cfg)
    }
}

struct SyncmaticaPayloadBridge {
    module: Arc<SyncmaticaModule>,
}

impl IPayloadHandler for SyncmaticaPayloadBridge {
    fn handle(
        &self,
        payload: PayloadBytes,
        ctx: &mut dyn IPayloadContext,
    ) -> Result<(), PayloadHandleError> {
        let Ok(player) = ctx.player() else {
            return Ok(());
        };
        let Ok(host) = ctx.server_host() else {
            return Ok(());
        };
        if let Err(err) = self.module.handle_incoming(host, player, &payload.0) {
            log::debug!("[syncmatica] ignored malformed payload: {err}");
        }
        Ok(())
    }
}
