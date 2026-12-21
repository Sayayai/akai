use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct AkaiConfig {
    pub general: GeneralConfig,
    pub quick_shulker: QuickShulkerConfig,
    pub quick_villager: QuickVillagerConfig,
    pub teleport_common: TeleportCommonConfig,
    pub tpa: TpaConfig,
    pub home: HomeConfig,
    pub warp: WarpConfig,
    pub rtp: RtpConfig,
    pub info: InfoConfig,
    pub servux: ServuxConfig,
    pub syncmatica: SyncmaticaConfig,
    pub realm: RealmConfig,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct GeneralConfig {
    pub database_path: String,
    pub wal_mode: bool,
    pub message_prefix: String,
    pub debug: bool,
}

impl Default for GeneralConfig {
    fn default() -> Self {
        Self {
            database_path: "data.db".to_string(),
            wal_mode: true,
            message_prefix: "[Akai] ".to_string(),
            debug: false,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct QuickShulkerConfig {
    pub enabled: bool,
    pub right_click_in_hand: bool,
    pub require_sneak_in_hand: bool,
    pub right_click_in_inventory: bool,
    pub right_click_container_shulker: bool,
    pub right_click_close: bool,
    pub enable_bundling: bool,
    pub shulker_box: bool,
    pub ender_chest: bool,
    pub crafting_table: bool,
    pub stonecutter: bool,
    pub loom: bool,
    pub anvil: bool,
    pub grindstone: bool,
    pub smithing_table: bool,
    pub cartography_table: bool,
    pub prevent_nesting: bool,
    pub lock_source_slot: bool,
    pub play_sounds: bool,
}

impl Default for QuickShulkerConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            right_click_in_hand: true,
            require_sneak_in_hand: false,
            right_click_in_inventory: true,
            right_click_container_shulker: true,
            right_click_close: true,
            enable_bundling: true,
            shulker_box: true,
            ender_chest: true,
            crafting_table: true,
            stonecutter: true,
            loom: true,
            anvil: true,
            grindstone: true,
            smithing_table: true,
            cartography_table: true,
            prevent_nesting: true,
            lock_source_slot: true,
            play_sounds: true,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct QuickVillagerConfig {
    pub enabled: bool,
    pub allow_villager: bool,
    pub allow_baby_villager: bool,
    pub allow_zombie_villager: bool,
    pub allow_wandering_trader: bool,
    pub require_sneak: bool,
    pub require_shift_place: bool,
    pub allow_vehicle_placement: bool,
    pub cooldown_seconds: u64,
    pub max_pickup_distance: f64,
    pub allow_named_entities: bool,
    pub allow_curing_zombie_villager: bool,
    pub inventory_full_action: String,
    pub consume_in_creative: bool,
    pub use_head_textures: bool,
    pub show_trade_lore: bool,
    pub filter_relevant_trades: bool,
    pub max_trade_lore_lines: usize,
    pub max_nbt_bytes: usize,
    pub play_sounds: bool,
    pub textures: BTreeMap<String, String>,
}

impl Default for QuickVillagerConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            allow_villager: true,
            allow_baby_villager: true,
            allow_zombie_villager: true,
            allow_wandering_trader: true,
            require_sneak: true,
            require_shift_place: false,
            allow_vehicle_placement: true,
            cooldown_seconds: 0,
            max_pickup_distance: 5.0,
            allow_named_entities: true,
            allow_curing_zombie_villager: true,
            inventory_full_action: "deny".to_string(),
            consume_in_creative: true,
            use_head_textures: true,
            show_trade_lore: true,
            filter_relevant_trades: true,
            max_trade_lore_lines: 10,
            max_nbt_bytes: 65_536,
            play_sounds: true,
            textures: crate::modules::quick_villager::textures::default_textures_map(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct TeleportCommonConfig {
    pub enabled: bool,
    pub warmup_seconds: u32,
    pub cancel_on_move: bool,
    pub move_cancel_distance: f64,
    pub cancel_on_damage: bool,
    pub invulnerability_seconds: u32,
    pub allow_cross_dimension: bool,
    pub ops_bypass_rules: bool,
    pub enable_back: bool,
    pub back_on_death: bool,
    pub back_cooldown_seconds: u64,
    pub back_restricted_worlds: Vec<String>,
}

impl Default for TeleportCommonConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            warmup_seconds: 3,
            cancel_on_move: true,
            move_cancel_distance: 0.2,
            cancel_on_damage: true,
            invulnerability_seconds: 3,
            allow_cross_dimension: true,
            ops_bypass_rules: true,
            enable_back: true,
            back_on_death: true,
            back_cooldown_seconds: 10,
            back_restricted_worlds: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct TpaConfig {
    pub enabled: bool,
    pub request_timeout_seconds: u64,
    pub cooldown_seconds: u64,
    pub strict_tpahere: bool,
    pub strict_tpa: bool,
    pub max_pending_per_player: usize,
}

impl Default for TpaConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            request_timeout_seconds: 60,
            cooldown_seconds: 10,
            strict_tpahere: true,
            strict_tpa: false,
            max_pending_per_player: 10,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct HomeConfig {
    pub enabled: bool,
    pub max_homes: usize,
    pub allowed_worlds: Vec<String>,
    pub cooldown_seconds: u64,
    pub overwrite_existing: bool,
    pub case_insensitive: bool,
    pub restrict_names: bool,
    pub max_name_length: usize,
}

impl Default for HomeConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            max_homes: 5,
            allowed_worlds: vec![
                "minecraft:overworld".to_string(),
                "minecraft:the_nether".to_string(),
                "minecraft:the_end".to_string(),
            ],
            cooldown_seconds: 10,
            overwrite_existing: true,
            case_insensitive: true,
            restrict_names: true,
            max_name_length: 32,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct WarpConfig {
    pub enabled: bool,
    pub allow_player_create: bool,
    pub max_warps_per_player: usize,
    pub allowed_worlds: Vec<String>,
    pub cooldown_seconds: u64,
    pub only_creator_or_op_delete: bool,
    pub overwrite_existing: bool,
    pub case_insensitive: bool,
    pub restrict_names: bool,
    pub max_name_length: usize,
    pub max_description_length: usize,
}

impl Default for WarpConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            allow_player_create: true,
            max_warps_per_player: 3,
            allowed_worlds: vec![
                "minecraft:overworld".to_string(),
                "minecraft:the_nether".to_string(),
                "minecraft:the_end".to_string(),
            ],
            cooldown_seconds: 10,
            only_creator_or_op_delete: true,
            overwrite_existing: true,
            case_insensitive: true,
            restrict_names: true,
            max_name_length: 32,
            max_description_length: 256,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct RtpConfig {
    pub enabled: bool,
    pub allowed_worlds: Vec<String>,
    pub min_radius: u32,
    pub max_radius: u32,
    pub distribution: String,
    pub normal_mean: f64,
    pub normal_std_dev: f64,
    pub max_attempts: usize,
    pub cooldown_seconds: u64,
    pub blacklisted_blocks: Vec<String>,
    pub blacklisted_biomes: Vec<String>,
}

impl Default for RtpConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            allowed_worlds: vec![
                "minecraft:overworld".to_string(),
                "minecraft:the_nether".to_string(),
            ],
            min_radius: 500,
            max_radius: 5000,
            distribution: "uniform_area".to_string(),
            normal_mean: 0.5,
            normal_std_dev: 0.2,
            max_attempts: 16,
            cooldown_seconds: 300,
            blacklisted_blocks: vec![
                "minecraft:lava".to_string(),
                "minecraft:water".to_string(),
                "minecraft:magma_block".to_string(),
                "minecraft:cactus".to_string(),
                "minecraft:fire".to_string(),
                "minecraft:soul_fire".to_string(),
                "minecraft:campfire".to_string(),
                "minecraft:soul_campfire".to_string(),
                "minecraft:powder_snow".to_string(),
                "minecraft:sweet_berry_bush".to_string(),
                "minecraft:wither_rose".to_string(),
                "minecraft:pointed_dripstone".to_string(),
                "minecraft:cobweb".to_string(),
                "minecraft:nether_portal".to_string(),
                "minecraft:end_portal".to_string(),
                "minecraft:end_gateway".to_string(),
                "minecraft:bubble_column".to_string(),
                "minecraft:bedrock".to_string(),
            ],
            blacklisted_biomes: vec![
                "minecraft:ocean".to_string(),
                "minecraft:deep_ocean".to_string(),
                "minecraft:cold_ocean".to_string(),
                "minecraft:deep_cold_ocean".to_string(),
                "minecraft:frozen_ocean".to_string(),
                "minecraft:deep_frozen_ocean".to_string(),
                "minecraft:lukewarm_ocean".to_string(),
                "minecraft:deep_lukewarm_ocean".to_string(),
                "minecraft:warm_ocean".to_string(),
                "minecraft:river".to_string(),
                "minecraft:frozen_river".to_string(),
                "minecraft:the_void".to_string(),
            ],
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct InfoConfig {
    pub enabled: bool,
    pub update_interval_ticks: u64,
    pub show_tps_mspt: bool,
    pub show_mobcaps: bool,
    pub show_online_count: bool,
    pub header: String,
}

impl Default for InfoConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            update_interval_ticks: 20,
            show_tps_mspt: true,
            show_mobcaps: true,
            show_online_count: false,
            header: String::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct ServuxConfig {
    pub enabled: bool,
    pub structures_enabled: bool,
    pub structures_update_interval: u64,
    pub structures_timeout: u64,
    pub structures_blacklist: Vec<String>,
    pub structures_whitelist: Vec<String>,
    pub entities_enabled: bool,
    pub hud_enabled: bool,
    pub hud_update_interval: u64,
    pub hud_share_seed: bool,
    pub hud_loggers_enabled: bool,
    pub hud_logger_interval: u64,
    pub hud_tps_enabled: bool,
    pub hud_mob_caps_enabled: bool,
    pub litematics_enabled: bool,
    pub litematics_paste_enabled: bool,
    pub tweaks_enabled: bool,
    pub tweaks_update_interval: u64,
    pub tweaks_stackable_shulkers: bool,
    pub tweaks_stackable_shulkers_max: i32,
    pub sync_radius_padding: i32,
}

impl Default for ServuxConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            structures_enabled: true,
            structures_update_interval: 40,
            structures_timeout: 600,
            structures_blacklist: vec!["minecraft:buried_treasure".to_string()],
            structures_whitelist: Vec::new(),
            entities_enabled: true,
            hud_enabled: true,
            hud_update_interval: 40,
            hud_share_seed: false,
            hud_loggers_enabled: true,
            hud_logger_interval: 15,
            hud_tps_enabled: true,
            hud_mob_caps_enabled: true,
            litematics_enabled: true,
            litematics_paste_enabled: true,
            tweaks_enabled: true,
            tweaks_update_interval: 120,
            tweaks_stackable_shulkers: false,
            tweaks_stackable_shulkers_max: 64,
            sync_radius_padding: 2,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct SyncmaticaConfig {
    pub enabled: bool,
    pub storage_dir: String,
    pub max_file_size_bytes: u64,
    pub quota_enabled: bool,
    pub quota_limit_bytes: u64,
    pub max_placements_per_player: usize,
    pub max_placements_global: usize,
    pub only_owner_or_op_delete: bool,
    pub only_owner_or_op_modify: bool,
    pub debug_packet_logging: bool,
}

impl Default for SyncmaticaConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            storage_dir: "syncmatics".to_string(),
            max_file_size_bytes: 10_485_760,
            quota_enabled: false,
            quota_limit_bytes: 40_000_000,
            max_placements_per_player: 32,
            max_placements_global: 256,
            only_owner_or_op_delete: true,
            only_owner_or_op_modify: false,
            debug_packet_logging: false,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct RealmConfig {
    pub enabled: bool,
    pub rendezvous_url: String,
    pub room: String,
    pub fingerprint: String,
    pub target_addr: String,
    pub stun_servers: Vec<String>,
    pub local_udp_port: u16,
    pub heartbeat_seconds: u64,
}

impl Default for RealmConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            rendezvous_url: "realm://public@realm.hy2.io".to_string(),
            room: String::new(),
            fingerprint: String::new(),
            target_addr: "127.0.0.1:25565".to_string(),
            stun_servers: vec![
                "stun.nextcloud.com:3478".to_string(),
                "stun.sip.us:3478".to_string(),
                "global.stun.twilio.com:3478".to_string(),
            ],
            local_udp_port: 0,
            heartbeat_seconds: 25,
        }
    }
}

impl RealmConfig {
    pub fn ensure_identity(&mut self) {
        if self.room.trim().is_empty() {
            self.room = crate::modules::realm::random_room_name();
        }
        if self.fingerprint.trim().is_empty() {
            self.fingerprint = crate::modules::realm::random_fingerprint();
        }
    }
}

pub struct ConfigManager {
    path: PathBuf,
    current: RwLock<Arc<AkaiConfig>>,
}

impl ConfigManager {
    pub fn load_or_create(path: PathBuf) -> Result<Self, String> {
        let cfg = if path.exists() {
            let text = fs::read_to_string(&path)
                .map_err(|e| format!("failed to read config {}: {e}", path.display()))?;
            let parsed: AkaiConfig = toml::from_str(&text)
                .map_err(|e| format!("failed to parse config {}: {e}", path.display()))?;
            parsed.sanitized()
        } else {
            let mut default_cfg = AkaiConfig::default();
            default_cfg.realm.ensure_identity();
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).map_err(|e| {
                    format!("failed to create config dir {}: {e}", parent.display())
                })?;
            }
            let rendered = render_default_toml(&default_cfg)?;
            let tmp = path.with_extension("toml.tmp");
            fs::write(&tmp, rendered)
                .map_err(|e| format!("failed to write default config {}: {e}", tmp.display()))?;
            fs::rename(&tmp, &path)
                .map_err(|e| format!("failed to finalize default config {}: {e}", path.display()))?;
            default_cfg
        };

        crate::util::i18n::reload_overrides(&path);
        Ok(Self {
            path,
            current: RwLock::new(Arc::new(cfg)),
        })
    }

    pub fn in_memory(cfg: AkaiConfig) -> Self {
        let sanitized = cfg.sanitized();
        Self {
            path: PathBuf::new(),
            current: RwLock::new(Arc::new(sanitized)),
        }
    }

    pub fn with_path(path: PathBuf, cfg: AkaiConfig) -> Self {
        let sanitized = cfg.sanitized();
        crate::util::i18n::reload_overrides(&path);
        Self {
            path,
            current: RwLock::new(Arc::new(sanitized)),
        }
    }

    pub fn reload(&self) -> Result<Arc<AkaiConfig>, String> {
        if self.path.as_os_str().is_empty() {
            return Ok(self.snapshot());
        }
        let text = fs::read_to_string(&self.path)
            .map_err(|e| format!("failed to read config {}: {e}", self.path.display()))?;
        let parsed: AkaiConfig = toml::from_str(&text)
            .map_err(|e| format!("failed to parse config {}: {e}", self.path.display()))?;
        let sanitized = Arc::new(parsed.sanitized());
        crate::util::i18n::reload_overrides(&self.path);
        *self.current.write().unwrap_or_else(|e| e.into_inner()) = Arc::clone(&sanitized);
        Ok(sanitized)
    }

    pub fn snapshot(&self) -> Arc<AkaiConfig> {
        Arc::clone(&self.current.read().unwrap_or_else(|e| e.into_inner()))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn resolve_db_path(&self, world_dir: Option<&Path>, instance_dir: &Path) -> PathBuf {
        let cfg = self.snapshot();
        let raw = PathBuf::from(&cfg.general.database_path);
        if raw.is_absolute() {
            raw
        } else {
            world_dir.unwrap_or(instance_dir).join(raw)
        }
    }

    pub fn resolve_syncmatics_dir(&self, instance_dir: &Path) -> PathBuf {
        let cfg = self.snapshot();
        let raw = PathBuf::from(&cfg.syncmatica.storage_dir);
        if raw.is_absolute() {
            raw
        } else {
            instance_dir.join(raw)
        }
    }
}

impl AkaiConfig {
    pub fn sanitized(mut self) -> Self {
        if self.quick_villager.max_pickup_distance <= 0.0
            || !self.quick_villager.max_pickup_distance.is_finite()
        {
            self.quick_villager.max_pickup_distance = 5.0;
        }
        if self.quick_villager.max_nbt_bytes < 1024 {
            self.quick_villager.max_nbt_bytes = 65_536;
        } else {
            self.quick_villager.max_nbt_bytes = self.quick_villager.max_nbt_bytes.min(2_097_152);
        }
        self.home.max_name_length = self.home.max_name_length.clamp(1, 64);
        self.warp.max_name_length = self.warp.max_name_length.clamp(1, 64);
        self.warp.max_description_length = self.warp.max_description_length.clamp(1, 256);
        if self.syncmatica.max_file_size_bytes == 0 {
            self.syncmatica.max_file_size_bytes = 10 * 1024 * 1024;
        } else {
            self.syncmatica.max_file_size_bytes =
                self.syncmatica.max_file_size_bytes.min(100 * 1024 * 1024);
        }
        if self.teleport_common.move_cancel_distance <= 0.0
            || !self.teleport_common.move_cancel_distance.is_finite()
        {
            self.teleport_common.move_cancel_distance = 0.2;
        }
        if self.general.database_path.trim().is_empty() {
            self.general.database_path = "data.db".to_string();
        }
        if self.syncmatica.storage_dir.trim().is_empty() {
            self.syncmatica.storage_dir = "syncmatics".to_string();
        }
        if self.quick_villager.inventory_full_action.eq_ignore_ascii_case("drop") {
            self.quick_villager.inventory_full_action = "drop".to_string();
        } else {
            self.quick_villager.inventory_full_action = "deny".to_string();
        }
        self.rtp.min_radius = self.rtp.min_radius.min(29_999_900);
        if self.rtp.max_radius <= self.rtp.min_radius {
            self.rtp.max_radius = self.rtp.min_radius.saturating_add(100);
        }
        self.rtp.max_radius = self.rtp.max_radius.min(29_999_984);
        if !self.rtp.distribution.eq_ignore_ascii_case("normal") {
            self.rtp.distribution = "uniform_area".to_string();
        } else {
            self.rtp.distribution = "normal".to_string();
        }
        if self.rtp.max_attempts == 0 {
            self.rtp.max_attempts = 16;
        } else {
            self.rtp.max_attempts = self.rtp.max_attempts.min(64);
        }
        if !self.rtp.normal_mean.is_finite() || !(0.0..=1.0).contains(&self.rtp.normal_mean) {
            self.rtp.normal_mean = 0.5;
        }
        if !self.rtp.normal_std_dev.is_finite() || self.rtp.normal_std_dev <= 0.0 {
            self.rtp.normal_std_dev = 0.2;
        }
        if self.info.update_interval_ticks == 0 {
            self.info.update_interval_ticks = 20;
        }
        if self.servux.structures_update_interval == 0 {
            self.servux.structures_update_interval = 40;
        }
        if self.servux.structures_timeout < 40 {
            self.servux.structures_timeout = 40;
        }
        if self.servux.hud_update_interval == 0 {
            self.servux.hud_update_interval = 40;
        }
        if self.servux.hud_logger_interval == 0 {
            self.servux.hud_logger_interval = 15;
        }
        if self.servux.tweaks_update_interval == 0 {
            self.servux.tweaks_update_interval = 120;
        }
        self.servux.sync_radius_padding = self.servux.sync_radius_padding.clamp(-16, 16);
        self.servux.tweaks_stackable_shulkers_max =
            self.servux.tweaks_stackable_shulkers_max.clamp(1, 99);
        if self.realm.rendezvous_url.trim().is_empty() {
            self.realm.rendezvous_url = "realm://public@realm.hy2.io".to_string();
        }
        if self.realm.target_addr.trim().is_empty() {
            self.realm.target_addr = "127.0.0.1:25565".to_string();
        }
        if self.realm.heartbeat_seconds < 5 {
            self.realm.heartbeat_seconds = 25;
        }
        self
    }
}

pub fn render_default_toml(cfg: &AkaiConfig) -> Result<String, String> {
    let raw = toml::to_string_pretty(cfg)
        .map_err(|e| format!("failed to serialize default config: {e}"))?;

    let mut out = String::with_capacity(raw.len() + 4096);
    out.push_str("# =============================================================================\n");
    out.push_str("# Akai 服务端综合模组 - 统一配置文件 (config/akai.toml)\n");
    out.push_str("# 支持通过 `/akai reload` 或原版 `/reload` 热重载配置\n");
    out.push_str("# 所有模块均可独立开关（例如可仅开启快捷盒子，关闭其他全部模块）\n");
    out.push_str("# 玩家界面与提示文本自动跟随各自 Minecraft 客户端语言，无需手动配置语言选项\n");
    out.push_str("# 若配置文件存在语法错误，服务端会自动保留当前生效配置而不会中断运行\n");
    out.push_str("# =============================================================================\n\n");

    let mut current_section = String::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            current_section = trimmed.to_string();
            if let Some(section_comment) = section_comment_zh(trimmed) {
                out.push_str(section_comment);
                out.push('\n');
            }
            out.push_str(line);
            out.push('\n');
            continue;
        }

        if let Some((key, _)) = trimmed.split_once('=') {
            let key = key.trim();
            if let Some(key_comment) = key_comment_zh(&current_section, key) {
                out.push_str("# ");
                out.push_str(key_comment);
                out.push('\n');
            }
        }
        out.push_str(line);
        out.push('\n');
    }

    Ok(out)
}

fn section_comment_zh(section: &str) -> Option<&'static str> {
    match section {
        "[general]" => Some(
            "# 通用设置：SQLite 数据库路径、WAL 模式、聊天提示前缀与调试日志开关（语言自动跟随玩家客户端）",
        ),
        "[quick_shulker]" => Some(
            "# 快捷盒子（QuickShulker）：手持、背包或箱子等容器内右键打开潜影盒、末影箱与各类原版工作站",
        ),
        "[quick_villager]" => Some(
            "# 快捷村民（QuickVillager）：潜行空手右键将村民/僵尸村民/流浪商人收为头颅物品，交易预览自动本地化",
        ),
        "[quick_villager.textures]" => Some(
            "# 快捷村民头颅皮肤纹理（已内置 Mojang 官方村民/僵尸村民/流浪商人皮肤哈希，可按需覆盖）",
        ),
        "[teleport_common]" => Some(
            "# 传送套件通用设置：可一键总控关闭整个传送套件，也可配置预热、打断、无敌保护与 /back",
        ),
        "[tpa]" => Some(
            "# 玩家互传（/tpa、/tpahere、/tpaccept、/tpdeny、/tpacancel、/tptoggle），可独立开关",
        ),
        "[home]" => Some(
            "# 家系统（/home、/sethome、/delhome、/homes）：最大数量、冷却与允许维度，可独立开关",
        ),
        "[warp]" => Some(
            "# 公开地标系统（/warp、/setwarp、/delwarp、/warps）：上限、权限与冷却，可独立开关",
        ),
        "[rtp]" => Some(
            "# 随机传送（/rtp）：最小/最大半径、分布模式、安全落点黑名单与冷却，可独立开关",
        ),
        "[info]" => Some(
            "# Tab 状态信息显示（info/）：在 Tab 列表底部显示 TPS、MSPT 与 Carpet 风格刷怪上限，可独立开关",
        ),
        "[servux]" => Some(
            "# Servux 协议支持：供 MiniHUD / Litematica / Tweakeroo 客户端同步结构、HUD、实体与投影数据，可独立开关",
        ),
        "[syncmatica]" => Some(
            "# Syncmatica 协议支持：服务端共享投影存储、文件大小与配额限制、修改/删除权限，可独立开关",
        ),
        "[realm]" => Some(
            "# Realm 远程联机（Hysteria Realms UDP 打洞协议）：默认关闭；首次生成配置文件时自动生成随机房间名与随机指纹",
        ),
        _ => None,
    }
}

fn key_comment_zh(section: &str, key: &str) -> Option<&'static str> {
    match (section, key) {
        ("[general]", "database_path") => Some("SQLite 数据库文件路径（相对路径默认存放于存档目录下）"),
        ("[general]", "wal_mode") => Some("是否启用 SQLite WAL 日志模式（推荐开启以提升并发读写性能）"),
        ("[general]", "message_prefix") => Some("Akai 聊天消息前缀"),
        ("[general]", "debug") => Some("是否输出详细调试日志"),

        ("[quick_shulker]", "enabled") => Some("【独立总开关】是否启用快捷盒子模块"),
        ("[quick_shulker]", "right_click_in_hand") => Some("是否允许手持右键直接打开"),
        ("[quick_shulker]", "require_sneak_in_hand") => Some("手持打开时是否必须按住潜行键"),
        ("[quick_shulker]", "right_click_in_inventory") => Some("是否允许在背包界面内右键打开"),
        ("[quick_shulker]", "right_click_container_shulker") => Some("是否允许在箱子/木桶/末影箱等容器界面内直接右键打开潜影盒"),
        ("[quick_shulker]", "right_click_close") => Some("是否允许在已打开的界面中再次右键源槽位快速关闭"),
        ("[quick_shulker]", "enable_bundling") => Some("是否允许鼠标抓起物品后右键潜影盒快速装入（收纳袋式装盒）"),
        ("[quick_shulker]", "shulker_box") => Some("是否允许快捷打开潜影盒（含全部 17 种颜色）"),
        ("[quick_shulker]", "ender_chest") => Some("是否允许快捷打开随身末影箱"),
        ("[quick_shulker]", "crafting_table") => Some("是否允许快捷打开工作台"),
        ("[quick_shulker]", "stonecutter") => Some("是否允许快捷打开切石机"),
        ("[quick_shulker]", "loom") => Some("是否允许快捷打开织布机"),
        ("[quick_shulker]", "anvil") => Some("是否允许快捷打开铁砧（含 12% 原版损耗机制）"),
        ("[quick_shulker]", "grindstone") => Some("是否允许快捷打开砂轮"),
        ("[quick_shulker]", "smithing_table") => Some("是否允许快捷打开锻造台"),
        ("[quick_shulker]", "cartography_table") => Some("是否允许快捷打开制图台"),
        ("[quick_shulker]", "prevent_nesting") => Some("是否禁止潜影盒套娃（防止将潜影盒放入潜影盒）"),
        ("[quick_shulker]", "lock_source_slot") => Some("打开期间是否锁定源槽位（防止丢弃/换手刷物品）"),
        ("[quick_shulker]", "play_sounds") => Some("打开/关闭/装盒时是否播放原版音效"),

        ("[quick_villager]", "enabled") => Some("【独立总开关】是否启用快捷村民模块"),
        ("[quick_villager]", "allow_villager") => Some("是否允许收起普通村民"),
        ("[quick_villager]", "allow_baby_villager") => Some("是否允许收起幼年村民"),
        ("[quick_villager]", "allow_zombie_villager") => Some("是否允许收起僵尸村民"),
        ("[quick_villager]", "allow_wandering_trader") => Some("是否允许收起流浪商人"),
        ("[quick_villager]", "require_sneak") => Some("收起村民时是否必须潜行"),
        ("[quick_villager]", "require_shift_place") => Some("放出村民时是否必须潜行"),
        ("[quick_villager]", "allow_vehicle_placement") => Some("是否允许直接右键船/矿车/骆驼将村民放进载具"),
        ("[quick_villager]", "cooldown_seconds") => Some("收起村民的冷却时间（秒，0 为无冷却）"),
        ("[quick_villager]", "max_pickup_distance") => Some("允许收起的最大交互距离（格）"),
        ("[quick_villager]", "allow_named_entities") => Some("是否允许收起已命名（带命名牌）的实体"),
        ("[quick_villager]", "allow_curing_zombie_villager") => Some("是否允许收起正在治愈倒计时中的僵尸村民"),
        ("[quick_villager]", "inventory_full_action") => Some("背包满时的处理方式：deny（拒绝收起）或 drop（掉落在地上）"),
        ("[quick_villager]", "consume_in_creative") => Some("创造模式下放出村民时是否消耗手中头颅物品"),
        ("[quick_villager]", "use_head_textures") => Some("是否使用对应职业/种类的定制村民头颅纹理"),
        ("[quick_villager]", "show_trade_lore") => Some("是否在物品提示（Lore）中显示交易预览（自动跟随客户端语言）"),
        ("[quick_villager]", "filter_relevant_trades") => Some("图书管理员是否仅高亮预览附魔书交易"),
        ("[quick_villager]", "max_trade_lore_lines") => Some("交易预览最多显示的行数"),
        ("[quick_villager]", "max_nbt_bytes") => Some("单个收起实体允许的最大 NBT 字节数上限"),
        ("[quick_villager]", "play_sounds") => Some("收起/放出村民时是否播放音效"),

        ("[teleport_common]", "enabled") => Some("【传送总开关】设为 false 可一键关闭全部传送指令（TPA/家/地标/RTP/返回）"),
        ("[teleport_common]", "warmup_seconds") => Some("传送预热等待时间（秒，0 为立即传送）"),
        ("[teleport_common]", "cancel_on_move") => Some("预热期间移动是否打断传送"),
        ("[teleport_common]", "move_cancel_distance") => Some("触发移动打断的距离阈值（格）"),
        ("[teleport_common]", "cancel_on_damage") => Some("预热期间受到伤害是否打断传送"),
        ("[teleport_common]", "invulnerability_seconds") => Some("传送完成后的短暂无敌保护时间（秒）"),
        ("[teleport_common]", "allow_cross_dimension") => Some("是否允许跨维度传送"),
        ("[teleport_common]", "ops_bypass_rules") => Some("OP 管理员是否默认绕过冷却、预热与跨维限制"),
        ("[teleport_common]", "enable_back") => Some("【独立开关】是否启用 /back 返回上一个位置功能"),
        ("[teleport_common]", "back_on_death") => Some("玩家死亡时是否自动记录死亡点供 /back 返回"),
        ("[teleport_common]", "back_cooldown_seconds") => Some("/back 指令冷却时间（秒）"),
        ("[teleport_common]", "back_restricted_worlds") => Some("禁止 /back 返回的受限维度列表"),

        ("[tpa]", "enabled") => Some("【独立开关】是否启用玩家互传（TPA）功能"),
        ("[tpa]", "request_timeout_seconds") => Some("传送请求的过期时间（秒）"),
        ("[tpa]", "cooldown_seconds") => Some("TPA 传送冷却时间（秒）"),
        ("[tpa]", "strict_tpahere") => Some("/tpahere 是否启用严格校验"),
        ("[tpa]", "strict_tpa") => Some("/tpa 是否启用严格校验"),
        ("[tpa]", "max_pending_per_player") => Some("每名玩家最多同时保留的待处理传送请求数量"),

        ("[home]", "enabled") => Some("【独立开关】是否启用家（Home）功能"),
        ("[home]", "max_homes") => Some("默认每名玩家最多可设置的家数量"),
        ("[home]", "allowed_worlds") => Some("允许设置家的维度白名单（留空则不限制）"),
        ("[home]", "cooldown_seconds") => Some("传送回家冷却时间（秒）"),
        ("[home]", "overwrite_existing") => Some("同名家已存在时是否允许覆盖更新位置"),
        ("[home]", "case_insensitive") => Some("家名称是否忽略大小写"),
        ("[home]", "restrict_names") => Some("是否限制名称仅允许字母、数字、下划线和连字符"),
        ("[home]", "max_name_length") => Some("家名称最大长度"),

        ("[warp]", "enabled") => Some("【独立开关】是否启用公开地标（Warp）功能"),
        ("[warp]", "allow_player_create") => Some("是否允许普通玩家创建公开地标"),
        ("[warp]", "max_warps_per_player") => Some("每名玩家默认最多可创建的公开地标数量"),
        ("[warp]", "allowed_worlds") => Some("允许创建地标的维度白名单（留空则不限制）"),
        ("[warp]", "cooldown_seconds") => Some("地标传送冷却时间（秒）"),
        ("[warp]", "only_creator_or_op_delete") => Some("是否仅允许地标创建者或管理员删除/覆盖地标"),
        ("[warp]", "overwrite_existing") => Some("同名地标已存在时是否允许覆盖更新"),
        ("[warp]", "case_insensitive") => Some("地标名称是否忽略大小写"),
        ("[warp]", "restrict_names") => Some("是否限制地标名称仅允许字母、数字、下划线和连字符"),
        ("[warp]", "max_name_length") => Some("地标名称最大长度"),
        ("[warp]", "max_description_length") => Some("地标描述最大长度"),

        ("[rtp]", "enabled") => Some("【独立开关】是否启用随机传送（RTP）功能"),
        ("[rtp]", "allowed_worlds") => Some("允许随机传送的维度列表"),
        ("[rtp]", "min_radius") => Some("随机传送最小半径（格）"),
        ("[rtp]", "max_radius") => Some("随机传送最大半径（格）"),
        ("[rtp]", "distribution") => Some("坐标采样分布：uniform_area（等面积均匀）或 normal（正态分布）"),
        ("[rtp]", "normal_mean") => Some("正态分布均值（0.0 ~ 1.0）"),
        ("[rtp]", "normal_std_dev") => Some("正态分布标准差"),
        ("[rtp]", "max_attempts") => Some("单次随机传送寻找安全落点的最大尝试次数"),
        ("[rtp]", "cooldown_seconds") => Some("随机传送冷却时间（秒）"),
        ("[rtp]", "blacklisted_blocks") => Some("禁止作为落点的危险方块黑名单"),
        ("[rtp]", "blacklisted_biomes") => Some("禁止作为落点的生物群系黑名单"),

        ("[info]", "enabled") => Some("【独立总开关】是否启用 Tab 列表状态信息显示（info/ 模块）"),
        ("[info]", "update_interval_ticks") => Some("Tab 列表信息刷新间隔（游戏刻，20 tick = 1 秒）"),
        ("[info]", "show_tps_mspt") => Some("是否在 Tab 底部显示 TPS 与 MSPT（动态颜色指示）"),
        ("[info]", "show_mobcaps") => Some("是否在 Tab 底部显示当前维度的 8 类生物刷怪上限（Carpet 风格）"),
        ("[info]", "show_online_count") => Some("是否在 Tab 底部额外显示在线人数与延迟信息"),
        ("[info]", "header") => Some("自定义 Tab 列表顶部标题文本（留空则不显示顶部标题）"),

        ("[servux]", "enabled") => Some("【独立总开关】是否启用 Servux 协议支持（MiniHUD / Litematica / Tweakeroo）"),
        ("[servux]", "structures_enabled") => Some("是否启用结构边界框同步（servux:structures）"),
        ("[servux]", "structures_update_interval") => Some("结构边界框扫描更新间隔（tick）"),
        ("[servux]", "structures_timeout") => Some("结构边界框客户端缓存超时时间（tick）"),
        ("[servux]", "structures_blacklist") => Some("不向客户端同步的结构黑名单"),
        ("[servux]", "structures_whitelist") => Some("结构白名单（非空时仅同步白名单内结构）"),
        ("[servux]", "entities_enabled") => Some("是否启用实体/容器 NBT 同步（servux:entity_data）"),
        ("[servux]", "hud_enabled") => Some("是否启用 HUD 元数据同步（servux:hud_metadata）"),
        ("[servux]", "hud_update_interval") => Some("HUD 天气/出生点状态更新间隔（tick）"),
        ("[servux]", "hud_share_seed") => Some("是否允许向具备权限的客户端下发世界种子"),
        ("[servux]", "hud_loggers_enabled") => Some("是否启用 Servux 数据记录器（TPS / 刷怪上限）"),
        ("[servux]", "hud_logger_interval") => Some("Servux 数据记录器推送间隔（tick）"),
        ("[servux]", "hud_tps_enabled") => Some("是否允许订阅 TPS/MSPT 数据"),
        ("[servux]", "hud_mob_caps_enabled") => Some("是否允许订阅刷怪上限数据"),
        ("[servux]", "litematics_enabled") => Some("是否启用 Litematica 批量读取/投影同步（servux:litematics）"),
        ("[servux]", "litematics_paste_enabled") => Some("是否允许创造模式通过 Servux 直接粘贴投影"),
        ("[servux]", "tweaks_enabled") => Some("是否启用 Tweakeroo 服务端特性同步（servux:tweaks）"),
        ("[servux]", "tweaks_update_interval") => Some("Tweakeroo 特性同步间隔（tick）"),
        ("[servux]", "tweaks_stackable_shulkers") => Some("是否通知客户端开启空潜影盒可堆叠"),
        ("[servux]", "tweaks_stackable_shulkers_max") => Some("空潜影盒最大堆叠数量（1 ~ 99）"),
        ("[servux]", "sync_radius_padding") => Some("区块同步半径额外缓冲格数"),

        ("[syncmatica]", "enabled") => Some("【独立总开关】是否启用 Syncmatica 共享投影同步协议"),
        ("[syncmatica]", "storage_dir") => Some("共享投影 .litematic 文件存储目录"),
        ("[syncmatica]", "max_file_size_bytes") => Some("单个共享投影文件大小上限（字节，默认 10 MiB）"),
        ("[syncmatica]", "quota_enabled") => Some("是否启用单人累计上传配额限制"),
        ("[syncmatica]", "quota_limit_bytes") => Some("单人共享投影累计存储配额（字节）"),
        ("[syncmatica]", "max_placements_per_player") => Some("单名玩家最多可共享的投影放置数量"),
        ("[syncmatica]", "max_placements_global") => Some("全服共享投影放置总数上限"),
        ("[syncmatica]", "only_owner_or_op_delete") => Some("是否仅允许上传者或 OP 删除共享投影"),
        ("[syncmatica]", "only_owner_or_op_modify") => Some("是否仅允许上传者或 OP 修改共享投影位置/旋转"),
        ("[syncmatica]", "debug_packet_logging") => Some("是否输出 Syncmatica 数据包调试日志"),

        ("[realm]", "enabled") => Some("【独立总开关】是否启用 Realm 内网穿透远程联机（默认关闭）"),
        ("[realm]", "rendezvous_url") => Some("牵线/中继服务器地址（默认 realm://public@realm.hy2.io，服主可改为自建地址，测试用明文可用 realm+http://）"),
        ("[realm]", "room") => Some("随机房间名（首次运行自动生成，请勿轻易泄露给陌生人）"),
        ("[realm]", "fingerprint") => Some("随机连接指纹（64 位十六进制，首次运行自动生成，用于客户端鉴权与加密）"),
        ("[realm]", "target_addr") => Some("本地 Minecraft 服务端 TCP 转发目标地址"),
        ("[realm]", "stun_servers") => Some("STUN 公网地址探测服务器列表"),
        ("[realm]", "local_udp_port") => Some("本地 UDP 打洞监听端口（0 表示随机端口）"),
        ("[realm]", "heartbeat_seconds") => Some("向牵线服务器发送心跳保活的间隔（秒）"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::crypto::random_uuid;

    fn temp_config_path() -> PathBuf {
        std::env::temp_dir().join(format!("akai_cfg_{:032x}.toml", random_uuid()))
    }

    #[test]
    fn default_generation_and_partial_reload_preserve_on_error() {
        let path = temp_config_path();
        let mgr = ConfigManager::load_or_create(path.clone()).expect("create default config");
        assert!(path.exists());
        let first_snap = mgr.snapshot();
        assert!(!first_snap.realm.enabled);
        assert_eq!(first_snap.realm.rendezvous_url, "realm://public@realm.hy2.io");
        assert!(first_snap.realm.room.starts_with("akai-"));
        assert_eq!(first_snap.realm.fingerprint.len(), 64);

        let mut expected_default = AkaiConfig::default();
        expected_default.realm.room = first_snap.realm.room.clone();
        expected_default.realm.fingerprint = first_snap.realm.fingerprint.clone();
        assert_eq!(*first_snap, expected_default);

        let generated = fs::read_to_string(&path).expect("read generated config");
        assert!(generated.contains("Akai 服务端综合模组 - 统一配置文件"));
        assert!(generated.contains("快捷盒子（QuickShulker）"));
        assert!(generated.contains("快捷村民（QuickVillager）"));
        assert!(generated.contains("Tab 状态信息显示（info/）"));
        assert!(generated.contains("Servux 协议支持"));
        assert!(generated.contains("Syncmatica 协议支持"));
        assert!(generated.contains("Realm 远程联机"));
        assert!(generated.contains("【独立总开关】"));
        assert!(!generated.contains("language ="), "language option should not be emitted");

        let reparsed: AkaiConfig = toml::from_str(&generated).expect("reparse generated config");
        assert_eq!(reparsed, expected_default);

        let reloaded_same = ConfigManager::load_or_create(path.clone()).expect("reload existing");
        assert_eq!(reloaded_same.snapshot().realm.room, first_snap.realm.room);
        assert_eq!(
            reloaded_same.snapshot().realm.fingerprint,
            first_snap.realm.fingerprint
        );

        let legacy: AkaiConfig = toml::from_str("[general]\nlanguage = \"en_us\"\n")
            .expect("legacy language key should be ignored cleanly");
        assert_eq!(legacy, AkaiConfig::default());

        fs::write(
            &path,
            "[quick_shulker]\nenabled = true\n[quick_villager]\nenabled = false\n[teleport_common]\nenabled = false\n[info]\nenabled = false\n[servux]\nenabled = false\n[syncmatica]\nenabled = false\n",
        )
        .unwrap();
        let qs_only = mgr.reload().expect("reload quick_shulker only");
        assert!(qs_only.quick_shulker.enabled);
        assert!(!qs_only.quick_villager.enabled);
        assert!(!qs_only.teleport_common.enabled);
        assert!(!qs_only.info.enabled);
        assert!(!qs_only.servux.enabled);
        assert!(!qs_only.syncmatica.enabled);

        fs::write(
            &path,
            "[home]\nmax_homes = 12\n[warp]\nmax_warps_per_player = 7\n",
        )
        .unwrap();
        let reloaded = mgr.reload().expect("reload partial");
        assert_eq!(reloaded.home.max_homes, 12);
        assert_eq!(reloaded.warp.max_warps_per_player, 7);
        assert!(reloaded.quick_shulker.enabled);

        fs::write(&path, "[home\nbroken = ==").unwrap();
        assert!(mgr.reload().is_err());
        assert_eq!(mgr.snapshot().home.max_homes, 12);

        let _ = fs::remove_file(&path);
    }
}
