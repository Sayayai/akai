use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::RwLock;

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
    pub servux: ServuxConfig,
    pub syncmatica: SyncmaticaConfig,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct GeneralConfig {
    pub database_path: String,
    pub wal_mode: bool,
    pub message_prefix: String,
    pub debug: bool,
    pub language: String,
}

impl Default for GeneralConfig {
    fn default() -> Self {
        Self {
            database_path: "data.db".to_string(),
            wal_mode: true,
            message_prefix: "[Akai] ".to_string(),
            debug: false,
            language: "zh_cn".to_string(),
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

pub struct ConfigManager {
    path: PathBuf,
    current: RwLock<AkaiConfig>,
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
            let default_cfg = AkaiConfig::default();
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).map_err(|e| {
                    format!("failed to create config dir {}: {e}", parent.display())
                })?;
            }
            let rendered = render_default_toml(&default_cfg)?;
            fs::write(&path, rendered)
                .map_err(|e| format!("failed to write default config {}: {e}", path.display()))?;
            default_cfg
        };

        crate::util::i18n::reload_from_config(&path, &cfg.general.language);
        Ok(Self {
            path,
            current: RwLock::new(cfg),
        })
    }

    pub fn in_memory(cfg: AkaiConfig) -> Self {
        let sanitized = cfg.sanitized();
        crate::util::i18n::set_language(&sanitized.general.language);
        Self {
            path: PathBuf::new(),
            current: RwLock::new(sanitized),
        }
    }

    pub fn reload(&self) -> Result<AkaiConfig, String> {
        if self.path.as_os_str().is_empty() {
            return Ok(self.snapshot());
        }
        let text = fs::read_to_string(&self.path)
            .map_err(|e| format!("failed to read config {}: {e}", self.path.display()))?;
        let parsed: AkaiConfig = toml::from_str(&text)
            .map_err(|e| format!("failed to parse config {}: {e}", self.path.display()))?;
        let sanitized = parsed.sanitized();
        crate::util::i18n::reload_from_config(&self.path, &sanitized.general.language);
        *self.current.write().unwrap_or_else(|e| e.into_inner()) = sanitized.clone();
        Ok(sanitized)
    }

    pub fn snapshot(&self) -> AkaiConfig {
        self.current
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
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
        }
        if self.teleport_common.move_cancel_distance <= 0.0
            || !self.teleport_common.move_cancel_distance.is_finite()
        {
            self.teleport_common.move_cancel_distance = 0.2;
        }
        if self.rtp.max_radius <= self.rtp.min_radius {
            self.rtp.max_radius = self.rtp.min_radius.saturating_add(100);
        }
        if self.rtp.max_attempts == 0 {
            self.rtp.max_attempts = 16;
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
        self.servux.tweaks_stackable_shulkers_max =
            self.servux.tweaks_stackable_shulkers_max.clamp(1, 99);
        self
    }
}

/// 将默认配置渲染为带中文注释的 TOML 文本，保持与 `AkaiConfig::default()` 完全一致的反序列化结果。
pub fn render_default_toml(cfg: &AkaiConfig) -> Result<String, String> {
    let raw = toml::to_string_pretty(cfg)
        .map_err(|e| format!("failed to serialize default config: {e}"))?;

    let mut out = String::with_capacity(raw.len() + 1024);
    out.push_str("# =============================================================================\n");
    out.push_str("# Akai 服务端综合模组 - 统一配置文件 (config/akai.toml)\n");
    out.push_str("# 支持通过 `/akai reload` 或原版 `/reload` 热重载配置\n");
    out.push_str("# 若配置文件存在语法错误，服务端会自动保留当前生效配置而不会中断运行\n");
    out.push_str("# =============================================================================\n\n");

    for line in raw.lines() {
        let comment = match line.trim() {
            "[general]" => Some(
                "# 通用设置：数据库路径（SQLite WAL）、聊天前缀、调试开关与默认语言（zh_cn / en_us）",
            ),
            "[quick_shulker]" => Some(
                "# 快捷盒子（QuickShulker）：手持或背包内右键打开潜影盒、末影箱与各类原版工作站",
            ),
            "[quick_villager]" => Some(
                "# 快捷村民（QuickVillager）：潜行空手右键将村民/僵尸村民/流浪商人收为头颅物品并随时放置",
            ),
            "[quick_villager.textures]" => Some(
                "# 快捷村民头颅皮肤纹理（已内置 Mojang 官方村民/僵尸村民/流浪商人皮肤哈希，可按需覆盖）",
            ),
            "[teleport_common]" => Some(
                "# 传送通用设置：冷却/预热通用规则、移动或受击打断阈值、传送后无敌保护时间与 /back 记录",
            ),
            "[tpa]" => Some(
                "# 玩家互传（/tpa、/tpahere、/tpaccept、/tpdeny、/tpacancel、/tptoggle）",
            ),
            "[home]" => Some(
                "# 家系统（/home、/sethome、/delhome、/homes）：最大数量、冷却与跨维度设置",
            ),
            "[warp]" => Some(
                "# 地标系统（/warp、/setwarp、/delwarp、/warps）：公开/私有地标上限与冷却",
            ),
            "[rtp]" => Some(
                "# 随机传送（/rtp）：最小/最大半径、尝试次数、安全落点检查与允许维度",
            ),
            "[servux]" => Some(
                "# Servux 协议支持：供 MiniHUD / Litematica / Tweakeroo 客户端同步结构、HUD、实体与投影数据",
            ),
            "[syncmatica]" => Some(
                "# Syncmatica 协议支持：服务端共享投影存储目录、单文件/单人配额与修改/删除权限",
            ),
            _ => None,
        };
        if let Some(c) = comment {
            out.push_str(c);
            out.push('\n');
        }
        out.push_str(line);
        out.push('\n');
    }

    Ok(out)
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
        assert_eq!(mgr.snapshot(), AkaiConfig::default());

        let generated = fs::read_to_string(&path).expect("read generated config");
        assert!(generated.contains("Akai 服务端综合模组 - 统一配置文件"));
        assert!(generated.contains("快捷盒子（QuickShulker）"));
        assert!(generated.contains("快捷村民（QuickVillager）"));
        assert!(generated.contains("Servux 协议支持"));
        assert!(generated.contains("Syncmatica 协议支持"));
        let reparsed: AkaiConfig = toml::from_str(&generated).expect("reparse generated config");
        assert_eq!(reparsed, AkaiConfig::default());

        // Partial override picks up defaults for omitted sections.
        fs::write(
            &path,
            "[home]\nmax_homes = 12\n[warp]\nmax_warps_per_player = 7\n",
        )
        .unwrap();
        let reloaded = mgr.reload().expect("reload partial");
        assert_eq!(reloaded.home.max_homes, 12);
        assert_eq!(reloaded.warp.max_warps_per_player, 7);
        assert!(reloaded.quick_shulker.enabled);

        // Invalid TOML keeps previous valid config.
        fs::write(&path, "[home\nbroken = ==").unwrap();
        assert!(mgr.reload().is_err());
        assert_eq!(mgr.snapshot().home.max_homes, 12);

        let _ = fs::remove_file(&path);
    }
}
