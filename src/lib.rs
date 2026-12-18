pub mod commands;
pub mod config;
pub mod db;
pub mod modules;
pub mod permissions;
pub mod util;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use mod_api::{
    AddServerReloadListenersEvent, AnvilCraftPostEvent, AttackEntityEvent, BreakBlockEvent, ServerChatEvent,
    ClientInformationUpdatedEvent, ContainerClickEvent, DataPackFilesEvent, EntityInteractEvent,
    FileToIdConverter, Flow,
    Hooks, Host, HostSide, Identifier, InstanceDirectory, InteractionResult, ItemTossEvent,
    LevelRandomHost, LivingDeathEvent, LivingIncomingDamageEvent, MenuClickedEvent,
    MenuClosedEvent, PermissionGatherNodesEvent, PlayerLoggedInEvent, PlayerLoggedOutEvent,
    PlayerSwapHandsEvent, RegisterNodeCommandsEvent, Registrar, RegistrationContext, ReloadApply,
    ReloadResourceError, RightClickBlockEvent, RightClickItemEvent, RunModCommandEvent, ServerHost,
    ServerReloadContext, ServerReloadListener, ServerStartedEvent, ServerStoppingEvent,
    ServerTickEvent, ServerTickPhase, StationClosingEvent, TabCompleteEvent,
};

use config::{AkaiConfig, ConfigManager};
use db::{Database, PositionCache};
use modules::info::InfoModule;
use modules::networks::NetworksModule;
use modules::quick_shulker::QuickShulkerModule;
use modules::quick_villager::QuickVillagerModule;
use modules::servux::ServuxModule;
use modules::syncmatica::SyncmaticaModule;
use modules::teleport::TeleportModule;

pub struct AkaiMod {
    config: Arc<OnceLock<Arc<ConfigManager>>>,
    db: Arc<Mutex<Option<Arc<Database>>>>,
    position_cache: Arc<PositionCache>,
    quick_shulker: Arc<QuickShulkerModule>,
    quick_villager: QuickVillagerModule,
    teleport: TeleportModule,
    info: InfoModule,
    servux: Arc<ServuxModule>,
    syncmatica: Arc<SyncmaticaModule>,
    networks: Arc<NetworksModule>,
}

impl Default for AkaiMod {
    fn default() -> Self {
        Self {
            config: Arc::new(OnceLock::new()),
            db: Arc::new(Mutex::new(None)),
            position_cache: Arc::new(PositionCache::new()),
            quick_shulker: Arc::new(QuickShulkerModule::new()),
            quick_villager: QuickVillagerModule::new(),
            teleport: TeleportModule::new(),
            info: InfoModule::new(),
            servux: Arc::new(ServuxModule::new()),
            syncmatica: Arc::new(SyncmaticaModule::new()),
            networks: Arc::new(NetworksModule::new()),
        }
    }
}

impl AkaiMod {
    fn ensure_config(&self, instance_dir: &Path) -> Arc<ConfigManager> {
        if let Some(existing) = self.config.get() {
            return Arc::clone(existing);
        }
        let cfg_path = instance_dir.join("config").join("akai.toml");
        let mgr = match ConfigManager::load_or_create(cfg_path.clone()) {
            Ok(m) => Arc::new(m),
            Err(e) => {
                log::error!("[akai] config init error, using defaults: {e}");
                Arc::new(ConfigManager::with_path(cfg_path, AkaiConfig::default()))
            }
        };
        let _ = self.config.set(Arc::clone(&mgr));
        let bound = Arc::clone(self.config.get().unwrap_or(&mgr));
        self.quick_shulker.bind_config(Arc::clone(&bound));
        self.servux.bind_config(Arc::clone(&bound));
        self.syncmatica.bind_config(Arc::clone(&bound));
        bound
    }

    fn current_config(&self) -> Arc<AkaiConfig> {
        self.config
            .get()
            .map(|c| c.snapshot())
            .unwrap_or_else(|| Arc::new(AkaiConfig::default()))
    }

    fn db_snapshot(&self) -> Option<Arc<Database>> {
        self.db
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(Arc::clone)
    }
}

struct AkaiConfigReloadListener {
    config: Arc<OnceLock<Arc<ConfigManager>>>,
    db: Arc<Mutex<Option<Arc<Database>>>>,
    position_cache: Arc<PositionCache>,
    networks: Arc<NetworksModule>,
}

impl ServerReloadListener for AkaiConfigReloadListener {
    fn prepare(
        &self,
        _ctx: &ServerReloadContext,
    ) -> Result<Box<dyn ReloadApply>, ReloadResourceError> {
        let holder = Arc::clone(&self.config);
        let db_holder = Arc::clone(&self.db);
        let cache = Arc::clone(&self.position_cache);
        let networks = Arc::clone(&self.networks);
        Ok(<dyn ReloadApply>::new(move || {
            if let Some(cfg_mgr) = holder.get() {
                match cfg_mgr.reload() {
                    Err(err) => {
                        log::warn!("[akai] `/reload` preserved previous akai.toml: {err}");
                    }
                    Ok(new_cfg) => {
                        if let Some(db) =
                            db_holder.lock().unwrap_or_else(|e| e.into_inner()).clone()
                        {
                            cache.reload_warps(&db);
                        }
                        networks.on_config_reloaded(&new_cfg.networks);
                        log::info!("[akai] hot-reloaded akai.toml via `/reload`");
                    }
                }
            }
        }))
    }
}

#[mod_api::horizon_mod]
impl Hooks for AkaiMod {
    fn register(&self, r: &mut dyn Registrar, cx: &RegistrationContext) {
        if let Ok(inst) = cx.instance_dir() {
            let _ = self.ensure_config(&instance_dir_to_path(inst));
        }
        commands::register_command_arguments(
            r,
            Arc::clone(&self.position_cache),
            Arc::clone(&self.syncmatica),
        );
        self.teleport.register_tickets(r);
        self.quick_shulker.register_channels(r);
        self.servux.register_channels(r);
        self.syncmatica.register_channels(r);
    }

    fn permission_gather_nodes(&self, event: &mut PermissionGatherNodesEvent<'_>) {
        let cfg = self.current_config();
        permissions::gather_nodes(event.nodes, &cfg);
    }

    fn data_pack_files(
        &self,
        _host: &mut dyn ServerHost,
        event: &mut DataPackFilesEvent<'_>,
    ) {
        let cfg = self.current_config();
        self.networks.on_data_pack_files(event, &cfg.networks);
    }

    fn add_server_reload_listeners(
        &self,
        _host: &dyn Host,
        event: &mut AddServerReloadListenersEvent<'_>,
    ) {
        let Ok(converter) = FileToIdConverter::json("akai_dummy") else {
            return;
        };
        let Ok(id) = Identifier::parse("akai:config_reload") else {
            return;
        };
        if let Err(err) = event.listeners.add_listener(
            id,
            converter,
            Arc::new(AkaiConfigReloadListener {
                config: Arc::clone(&self.config),
                db: Arc::clone(&self.db),
                position_cache: Arc::clone(&self.position_cache),
                networks: Arc::clone(&self.networks),
            }),
        ) {
            log::warn!("[akai] failed to register config reload listener: {err}");
        }
    }

    fn register_node_commands(
        &self,
        _host: &mut dyn ServerHost,
        event: &mut RegisterNodeCommandsEvent<'_>,
    ) {
        let cfg = self.current_config();
        commands::register_node_commands(event, &cfg);
    }

    fn run_mod_command(
        &self,
        host: &mut dyn ServerHost,
        event: &mut RunModCommandEvent<'_>,
    ) -> Flow {
        let db = self.db_snapshot();
        commands::run_mod_command(
            host,
            self.config.get().map(|c| c.as_ref()),
            db.as_deref(),
            &self.position_cache,
            &self.teleport,
            &self.syncmatica,
            &self.networks,
            event,
        )
    }

    fn tab_complete(&self, host: &mut dyn ServerHost, event: &mut TabCompleteEvent<'_>) {
        commands::tab_complete(host, &self.position_cache, &self.syncmatica, event);
    }

    fn client_information_updated(
        &self,
        _host: &mut dyn ServerHost,
        event: &mut ClientInformationUpdatedEvent<'_>,
    ) {
        util::i18n::set_player_language(event.player, &event.new.language);
    }

    fn server_started(&self, host: &mut dyn ServerHost, _event: &mut ServerStartedEvent) {
        let instance_dir = host.instance_dir();
        let world_dir = host.world_dir();
        let cfg_mgr = self.ensure_config(&instance_dir);
        let cfg = cfg_mgr.snapshot();

        let db_path = cfg_mgr.resolve_db_path(world_dir.as_deref(), &instance_dir);
        match Database::open(&db_path, cfg.general.wal_mode) {
            Ok(db) => {
                let db = Arc::new(db);
                self.position_cache.reload_warps(&db);
                *self.db.lock().unwrap_or_else(|e| e.into_inner()) = Some(db);
                log::info!("[akai] opened SQLite database at {}", db_path.display());
            }
            Err(err) => {
                log::error!(
                    "[akai] failed to open SQLite database {}: {err}",
                    db_path.display()
                );
            }
        }

        self.syncmatica
            .on_server_started(world_dir.as_deref(), &instance_dir, &cfg_mgr);
        self.networks
            .on_server_started(world_dir.as_deref(), &instance_dir, &cfg.networks);
    }

    fn server_stopping(&self, host: &mut dyn ServerHost, _event: &mut ServerStoppingEvent) {
        self.teleport.on_server_stopping(host);
        self.syncmatica.on_server_stopping();
        self.networks.on_server_stopping();
        let db = self.db.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(db) = db {
            db.checkpoint_wal();
        }
    }

    fn server_tick(&self, host: &mut dyn ServerHost, event: &mut ServerTickEvent<'_>) {
        if !matches!(event.phase, ServerTickPhase::ServerTickEnd { .. }) {
            return;
        }
        let cfg = self.current_config();
        self.quick_shulker.on_tick_end(host, &cfg.quick_shulker);
        if let Some(db) = self.db_snapshot() {
            self.teleport.on_server_tick_end(host, &db, &cfg);
        }
        self.info.on_tick_end(host, &cfg.info);
        self.servux.on_tick_end(host, &cfg);
        self.networks.on_tick_end(host, &cfg.networks);
    }

    fn player_logged_in(&self, host: &mut dyn ServerHost, event: &mut PlayerLoggedInEvent<'_>) {
        let Some(player) = host.player(event.player) else {
            return;
        };
        let cfg = self.current_config();
        if let Some(db) = self.db_snapshot() {
            self.teleport
                .on_player_logged_in(host, &db, &self.position_cache, player);
        }
        self.quick_shulker
            .on_player_logged_in(host, player, &cfg.quick_shulker);
        self.info.on_player_logged_in(host, player, &cfg.info);
        self.syncmatica.on_player_logged_in(host, player);
    }

    fn player_respawned(&self, host: &mut dyn ServerHost, event: &mut mod_api::PlayerRespawnedEvent<'_>) {
        self.quick_shulker.force_close_player(host, event.player);
        if let Some(player) = host.player(event.player) {
            self.teleport.engine.register_player(player.uuid(), player.entity().id() as i32);
        }
    }

    fn player_changed_dimension(
        &self,
        host: &mut dyn ServerHost,
        event: &mut mod_api::PlayerChangedDimensionEvent<'_>,
    ) {
        self.quick_shulker.force_close_player(host, event.player);
        if let Some(player) = host.player(event.player) {
            self.teleport.engine.register_player(player.uuid(), player.entity().id() as i32);
            let cfg = self.current_config();
            self.info.on_player_changed_dimension(host, player, &cfg.info);
        }
    }

    fn player_logged_out(&self, host: &mut dyn ServerHost, event: &mut PlayerLoggedOutEvent<'_>) {
        util::i18n::remove_player_language(event.player);
        self.quick_shulker.on_player_logged_out(event.player);
        self.quick_villager.on_player_logged_out(event.player);
        self.teleport
            .on_player_logged_out(host, &self.position_cache, event.player);
        self.servux.on_player_logged_out(event.player);
        self.syncmatica.on_player_logged_out(event.player);
        self.networks.on_player_logged_out(event.player);
    }

    fn right_click_item(&self, host: HostSide, event: &mut RightClickItemEvent<'_>) -> Flow {
        let HostSide::Server(server_host) = host else {
            return Flow::Continue;
        };
        let cfg = self.current_config();
        if self.networks.on_right_click_item(server_host, event, &cfg.networks) == Flow::Cancel {
            return Flow::Cancel;
        }
        self.quick_shulker
            .on_right_click_item(server_host, event, &cfg.quick_shulker)
    }

    fn right_click_block(&self, host: HostSide, event: &mut RightClickBlockEvent<'_>) -> Flow {
        let HostSide::Server(server_host) = host else {
            return Flow::Continue;
        };
        let cfg = self.current_config();
        if self.networks.on_right_click_block(server_host, event, &cfg.networks) == Flow::Cancel {
            return Flow::Cancel;
        }
        self.quick_villager.on_right_click_block(
            server_host,
            event,
            &cfg.quick_villager,
            &cfg.general,
        )
    }

    fn entity_interact(
        &self,
        host: HostSide,
        event: &mut EntityInteractEvent<'_>,
    ) -> Option<InteractionResult> {
        let HostSide::Server(server_host) = host else {
            return None;
        };
        let cfg = self.current_config();
        self.quick_villager
            .on_entity_interact(server_host, event, &cfg.quick_villager, &cfg.general)
    }

    fn menu_clicked(&self, host: &mut dyn ServerHost, event: &mut MenuClickedEvent) {
        let cfg = self.current_config();
        if self.networks.on_menu_clicked(host, event, &cfg.networks) {
            return;
        }
        self.quick_shulker
            .on_menu_clicked(host, event, &cfg.quick_shulker);
    }

    fn menu_closed(&self, host: &mut dyn ServerHost, event: &mut MenuClosedEvent) {
        let cfg = self.current_config();
        if self.networks.on_menu_closed(event) {
            return;
        }
        self.quick_shulker
            .on_menu_closed(host, event, &cfg.quick_shulker);
    }

    fn container_click(
        &self,
        host: &mut dyn ServerHost,
        event: &mut ContainerClickEvent<'_>,
    ) -> Flow {
        let cfg = self.current_config();
        self.quick_shulker
            .on_container_click(host, event, &cfg.quick_shulker)
    }

    fn station_closing(&self, _host: &mut dyn ServerHost, event: &mut StationClosingEvent<'_>) {
        self.quick_shulker.on_station_closing(event);
    }

    fn anvil_craft_post(&self, host: &mut dyn ServerHost, event: &mut AnvilCraftPostEvent<'_>) {
        let cfg = self.current_config();
        self.quick_shulker
            .on_anvil_craft_post(host, event, &cfg.quick_shulker);
    }

    fn item_toss(&self, host: &mut dyn ServerHost, event: &mut ItemTossEvent) -> Flow {
        let cfg = self.current_config();
        self.quick_shulker
            .on_item_toss(host, event, &cfg.quick_shulker)
    }

    fn player_swap_hands(
        &self,
        host: &mut dyn ServerHost,
        event: &mut PlayerSwapHandsEvent<'_>,
    ) -> Flow {
        let cfg = self.current_config();
        self.quick_shulker
            .on_player_swap_hands(host, event, &cfg.quick_shulker)
    }

    fn living_incoming_damage(
        &self,
        level: &mut dyn LevelRandomHost,
        event: &mut LivingIncomingDamageEvent<'_>,
    ) -> Flow {
        let cfg = self.current_config();
        self.teleport.on_living_incoming_damage(level, event, &cfg)
    }

    fn living_death(&self, host: &mut dyn ServerHost, event: &mut LivingDeathEvent<'_>) -> Flow {
        let cfg = self.current_config();
        if let Some(db) = self.db_snapshot() {
            self.teleport.on_living_death(host, event, &db, &cfg);
        }
        Flow::Continue
    }

    fn server_chat(&self, host: &mut dyn ServerHost, event: &mut ServerChatEvent<'_>) -> Flow {
        let cfg = self.current_config();
        self.networks.on_server_chat(host, event, &cfg.networks)
    }

    fn break_block(&self, host: &mut dyn ServerHost, event: &mut BreakBlockEvent<'_>) -> Flow {
        let cfg = self.current_config();
        self.networks.on_break_block(host, event, &cfg.networks)
    }

    fn attack_entity(&self, host: &mut dyn ServerHost, event: &mut AttackEntityEvent<'_>) -> Flow {
        self.teleport.on_attack_entity(host, event);
        Flow::Continue
    }
}

fn instance_dir_to_path(dir: &InstanceDirectory) -> PathBuf {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        if let InstanceDirectory::Unix(bytes) = dir {
            return PathBuf::from(std::ffi::OsString::from_vec(bytes.clone()));
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStringExt;
        if let InstanceDirectory::Windows(units) = dir {
            return PathBuf::from(std::ffi::OsString::from_wide(units));
        }
    }
    PathBuf::from(".")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::{CommandFeedback, execute_akai_subcommand};
    use crate::db::SavedPosition;
    use mod_api::{
        CommandInvocation, CommandSource, DimensionKey, PermissionLevel, PlayerRef, Suggestion,
        Text, testing::FakeHost,
    };

    #[derive(Default)]
    struct CaptureFeedback {
        console: Vec<String>,
    }

    impl CommandFeedback for CaptureFeedback {
        fn tell_player(&mut self, _player: PlayerRef, line: Text) {
            self.console.push(line.plain());
        }

        fn feedback_console(&mut self, line: Text) {
            self.console.push(line.plain());
        }
    }

    #[test]
    fn register_node_commands_declares_expected_trees() {
        let akai = AkaiMod::default();
        let mut host = FakeHost::new();
        let mut cmds = Vec::new();
        let mut event = RegisterNodeCommandsEvent {
            commands: &mut cmds,
        };
        Hooks::register_node_commands(&akai, &mut host, &mut event);

        let usages: Vec<&str> = cmds.iter().map(|c| c.command.usage.as_str()).collect();
        assert!(usages.contains(&"akai status"));
        assert!(usages.contains(&"akai reload"));
        assert!(usages.contains(&"akai syncmatica delete <id:akai:syncmatica_id>"));
        assert!(usages.contains(&"tpa <player:player>"));
        assert!(usages.contains(&"home [name:akai:home_name]"));
        assert!(usages.contains(&"warp <name:akai:warp_name>"));
        assert!(usages.contains(&"rtp [world:id] [player:player]"));
        assert!(usages.contains(&"back"));
    }

    #[test]
    fn console_akai_status_and_reload_and_tab_complete() {
        let tmp = std::env::temp_dir().join(format!("akai_root_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let db_path = tmp.join("data.db");

        let akai = AkaiMod::default();
        let cfg_mgr = akai.ensure_config(&tmp);
        let db = Arc::new(Database::open(&db_path, true).unwrap());
        let alice = 0x1111u128;
        db.upsert_player(alice, "Alice").unwrap();
        let sample_pos = SavedPosition {
            world: "minecraft:overworld".to_string(),
            x: 10.5,
            y: 64.0,
            z: -5.5,
            yaw: 0.0,
            pitch: 0.0,
        };
        db.upsert_home(alice, "base", &sample_pos, Some(10), true, true)
            .unwrap();
        db.upsert_home(alice, "h", &sample_pos, Some(10), true, true)
            .unwrap();
        db.upsert_warp(
            alice,
            "spawn",
            &sample_pos,
            Some("Spawn"),
            Some(5),
            true,
            true,
            true,
        )
        .unwrap();
        akai.position_cache.reload_warps(&db);
        akai.position_cache.refresh_player_homes(&db, alice);
        *akai.db.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::clone(&db));

        let console = CommandSource::Console {
            permission: PermissionLevel::Owners,
        };
        let dim = DimensionKey::OVERWORLD;

        // /akai status
        let mut fb = CaptureFeedback::default();
        let status_cmd = CommandInvocation::new(
            vec!["akai".to_string(), "status".to_string()],
            Vec::new(),
            dim,
            [0.0, 64.0, 0.0],
        );
        execute_akai_subcommand(
            &console,
            &status_cmd,
            true,
            Some(&cfg_mgr),
            Some(&db),
            &akai.position_cache,
            &akai.syncmatica,
            &cfg_mgr.snapshot(),
            &mut fb,
        );
        assert!(fb.console[0].contains("Tab信息=ON"));
        assert!(fb.console[0].contains("数据库=v1"));
        assert!(fb.console[0].contains("地标数=1"));

        // /akai reload with bad TOML preserves previous config
        let toml_path = tmp.join("config").join("akai.toml");
        std::fs::write(&toml_path, "this is not valid toml [[[").unwrap();
        fb.console.clear();
        let reload_cmd = CommandInvocation::new(
            vec!["akai".to_string(), "reload".to_string()],
            Vec::new(),
            dim,
            [0.0, 64.0, 0.0],
        );
        execute_akai_subcommand(
            &console,
            &reload_cmd,
            true,
            Some(&cfg_mgr),
            Some(&db),
            &akai.position_cache,
            &akai.syncmatica,
            &cfg_mgr.snapshot(),
            &mut fb,
        );
        assert!(fb.console[0].contains("重载失败"));

        // tab_complete reads cached homes and warps accurately (including `/home h`)
        let mut host = FakeHost::new();
        let mut suggestions = Vec::new();
        let mut tc_home_h = TabCompleteEvent {
            player: alice,
            name: "home",
            command: "/home h",
            range: [6, 7],
            suggestions: &mut suggestions,
        };
        Hooks::tab_complete(&akai, &mut host, &mut tc_home_h);
        assert_eq!(suggestions, vec![Suggestion::new((6, 7), "h")]);

        suggestions.clear();
        let mut tc_home = TabCompleteEvent {
            player: alice,
            name: "home",
            command: "/home ba",
            range: [6, 8],
            suggestions: &mut suggestions,
        };
        Hooks::tab_complete(&akai, &mut host, &mut tc_home);
        assert_eq!(suggestions, vec![Suggestion::new((6, 8), "base")]);

        suggestions.clear();
        let mut tc_warp = TabCompleteEvent {
            player: alice,
            name: "warp",
            command: "/warp sp",
            range: [6, 8],
            suggestions: &mut suggestions,
        };
        Hooks::tab_complete(&akai, &mut host, &mut tc_warp);
        assert_eq!(suggestions, vec![Suggestion::new((6, 8), "spawn")]);

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
