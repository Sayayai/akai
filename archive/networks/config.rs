use serde::{Deserialize, Serialize};

/// Configuration for the NetworksExpansion (`networks`) module in `config/akai.toml`.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct NetworksConfig {
    pub enabled: bool,
    pub debug: bool,
    pub max_nodes_per_network: usize,
    pub grid_new_style_max_custom_amount: i32,
    pub ban_quantum_in_quantum: bool,
    pub drawer_auto_save_period_secs: u64,
    pub fast_interact_quantum: bool,
    pub enable_pinyin_search: bool,
    pub cellnet: CellnetConfig,
    pub cellnet_storage: CellnetStorageConfig,
    pub chain: ChainConfig,
    pub collect_rune_enabled: bool,
    pub record_gc_threshold: usize,
    pub record_gc_deadline_ms: u64,
    pub line_transfer_default_distance: i32,
    pub line_transfer_plus_distance: i32,
    pub tick_interval_ticks: u64,
}

impl Default for NetworksConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            debug: false,
            max_nodes_per_network: 8_000,
            grid_new_style_max_custom_amount: 2_304,
            ban_quantum_in_quantum: false,
            drawer_auto_save_period_secs: 300,
            fast_interact_quantum: true,
            enable_pinyin_search: true,
            cellnet: CellnetConfig::default(),
            cellnet_storage: CellnetStorageConfig::default(),
            chain: ChainConfig::default(),
            collect_rune_enabled: true,
            record_gc_threshold: 131_072,
            record_gc_deadline_ms: 120_000,
            line_transfer_default_distance: 32,
            line_transfer_plus_distance: 64,
            tick_interval_ticks: 10,
        }
    }
}

/// CellNet subsystem settings (`[networks.cellnet]`).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct CellnetConfig {
    pub max_item_types: usize,
    pub assembly_batch_fetch: bool,
}

impl Default for CellnetConfig {
    fn default() -> Self {
        Self {
            max_item_types: 64,
            assembly_batch_fetch: true,
        }
    }
}

/// CellNet SQLite persistence & backup settings (`[networks.cellnet_storage]`).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct CellnetStorageConfig {
    pub wal_mode: bool,
    pub checkpoint_interval_secs: u64,
    pub backup_enabled: bool,
    pub backup_keep: usize,
}

impl Default for CellnetStorageConfig {
    fn default() -> Self {
        Self {
            wal_mode: true,
            checkpoint_interval_secs: 60,
            backup_enabled: true,
            backup_keep: 10,
        }
    }
}

/// Chain transport framework settings (`[networks.chain]`).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct ChainConfig {
    pub base_distance: i32,
    pub distance_per_module: i32,
    pub max_distance: i32,
    pub cache_ttl_ticks: u64,
    pub idle_ttl_ticks: u64,
    pub work_interval_seconds: u64,
}

impl Default for ChainConfig {
    fn default() -> Self {
        Self {
            base_distance: 16,
            distance_per_module: 16,
            max_distance: 64,
            cache_ttl_ticks: 40,
            idle_ttl_ticks: 200,
            work_interval_seconds: 0,
        }
    }
}

impl NetworksConfig {
    /// Clamps and normalizes invalid or out-of-range values in place.
    pub fn sanitized(&mut self) {
        if self.max_nodes_per_network == 0 {
            self.max_nodes_per_network = 8_000;
        } else {
            self.max_nodes_per_network = self.max_nodes_per_network.clamp(10, 50_000);
        }

        if self.grid_new_style_max_custom_amount <= 0 {
            self.grid_new_style_max_custom_amount = 2_304;
        } else {
            self.grid_new_style_max_custom_amount =
                self.grid_new_style_max_custom_amount.clamp(1, 1_000_000);
        }

        if self.drawer_auto_save_period_secs == 0 {
            self.drawer_auto_save_period_secs = 300;
        } else {
            self.drawer_auto_save_period_secs = self.drawer_auto_save_period_secs.clamp(10, 86_400);
        }

        if self.cellnet.max_item_types == 0 {
            self.cellnet.max_item_types = 64;
        } else {
            self.cellnet.max_item_types = self.cellnet.max_item_types.clamp(1, 4_096);
        }

        if self.cellnet_storage.checkpoint_interval_secs == 0 {
            self.cellnet_storage.checkpoint_interval_secs = 60;
        } else {
            self.cellnet_storage.checkpoint_interval_secs = self
                .cellnet_storage
                .checkpoint_interval_secs
                .clamp(5, 86_400);
        }

        if self.chain.base_distance <= 0 {
            self.chain.base_distance = 16;
        } else {
            self.chain.base_distance = self.chain.base_distance.clamp(1, 256);
        }

        if self.chain.distance_per_module < 0 {
            self.chain.distance_per_module = 16;
        } else {
            self.chain.distance_per_module = self.chain.distance_per_module.clamp(0, 256);
        }

        if self.chain.max_distance < self.chain.base_distance {
            self.chain.max_distance = self.chain.base_distance.max(64);
        }
        self.chain.max_distance = self
            .chain
            .max_distance
            .clamp(self.chain.base_distance, 512);

        if self.chain.cache_ttl_ticks == 0 {
            self.chain.cache_ttl_ticks = 40;
        } else if self.chain.cache_ttl_ticks > 12_000 {
            self.chain.cache_ttl_ticks = 12_000;
        }
        if self.chain.idle_ttl_ticks == 0 {
            self.chain.idle_ttl_ticks = 200;
        } else if self.chain.idle_ttl_ticks > 72_000 {
            self.chain.idle_ttl_ticks = 72_000;
        }
        self.chain.work_interval_seconds = self.chain.work_interval_seconds.min(60);
        self.cellnet_storage.backup_keep = self.cellnet_storage.backup_keep.min(100);

        if self.record_gc_threshold == 0 {
            self.record_gc_threshold = 131_072;
        } else {
            self.record_gc_threshold = self.record_gc_threshold.clamp(1_024, 10_000_000);
        }

        if self.record_gc_deadline_ms == 0 {
            self.record_gc_deadline_ms = 120_000;
        } else {
            self.record_gc_deadline_ms = self.record_gc_deadline_ms.clamp(1_000, 86_400_000);
        }

        if self.line_transfer_default_distance <= 0 {
            self.line_transfer_default_distance = 32;
        } else {
            self.line_transfer_default_distance = self.line_transfer_default_distance.clamp(1, 256);
        }

        if self.line_transfer_plus_distance < self.line_transfer_default_distance {
            self.line_transfer_plus_distance = self.line_transfer_default_distance.max(64);
        }
        self.line_transfer_plus_distance = self
            .line_transfer_plus_distance
            .clamp(self.line_transfer_default_distance, 512);

        if self.tick_interval_ticks == 0 {
            self.tick_interval_ticks = 10;
        } else {
            self.tick_interval_ticks = self.tick_interval_ticks.clamp(1, 200);
        }
    }
}

/// Chinese section header comments for `config/akai.toml`.
pub fn section_comment_zh(section: &str) -> Option<&'static str> {
    match section {
        "[networks]" => Some(
            "# 网络拓展（NetworksExpansion）：量子存储、网络抽屉、元件网络、链式传输与自动合成系统，可独立开关",
        ),
        "[networks.cellnet]" => Some("# 元件网络（CellNet）设置：元件物品种类上限与装配驱动器批量取料"),
        "[networks.cellnet_storage]" => {
            Some("# 元件网络持久化（SQLite）设置：WAL 日志模式、检查点间隔与自动备份保留")
        }
        "[networks.chain]" => Some(
            "# 链式传输框架（Chain）设置：基础距离、模块加成、距离上限、缓存存活与工作间隔",
        ),
        _ => None,
    }
}

/// Chinese key-level comments for `config/akai.toml`.
pub fn key_comment_zh(section: &str, key: &str) -> Option<&'static str> {
    match (section, key) {
        ("[networks]", "enabled") => Some("【独立总开关】是否启用网络拓展（NetworksExpansion）模块"),
        ("[networks]", "debug") => Some("是否输出网络拓展详细调试日志"),
        ("[networks]", "max_nodes_per_network") => {
            Some("单个网络控制器允许连接的最大节点数量上限（10 ~ 50000，默认 8000）")
        }
        ("[networks]", "grid_new_style_max_custom_amount") => {
            Some("高级网格自定义单次提取数量上限（默认 2304，即 36 组）")
        }
        ("[networks]", "ban_quantum_in_quantum") => {
            Some("是否禁止将量子存储放入其他量子存储中（防套娃）")
        }
        ("[networks]", "drawer_auto_save_period_secs") => {
            Some("网络抽屉数据自动落盘保存周期（秒，默认 300）")
        }
        ("[networks]", "fast_interact_quantum") => {
            Some("是否允许手持物品快捷右键量子存储直接存取")
        }
        ("[networks]", "enable_pinyin_search") => {
            Some("是否启用网格物品拼音及拼音首字母搜索")
        }
        ("[networks]", "collect_rune_enabled") => {
            Some("是否启用网络符文[收纳]（武器/工具掉落物自动收入绑定网络）")
        }
        ("[networks]", "record_gc_threshold") => {
            Some("物品流量统计记录触发垃圾回收的条目数阈值（默认 131072）")
        }
        ("[networks]", "record_gc_deadline_ms") => {
            Some("物品流量统计记录的过期清理时间（毫秒，默认 120000）")
        }
        ("[networks]", "line_transfer_default_distance") => {
            Some("普通链式传输器默认最大搜索距离（格，默认 32）")
        }
        ("[networks]", "line_transfer_plus_distance") => {
            Some("链式传输器 Plus 默认最大搜索距离（格，默认 64）")
        }
        ("[networks]", "tick_interval_ticks") => {
            Some("网络逻辑主循环间隔（游戏刻，默认 10 tick = 0.5 秒，对应 1 SF Tick）")
        }

        ("[networks.cellnet]", "max_item_types") => {
            Some("单个存储元件可升级到的物品种类上限（默认 64）")
        }
        ("[networks.cellnet]", "assembly_batch_fetch") => {
            Some("装配驱动器是否启用批量取料（将一轮短缺材料合并为一次网络走查）")
        }

        ("[networks.cellnet_storage]", "wal_mode") => {
            Some("元件网络数据库是否启用 SQLite WAL 模式")
        }
        ("[networks.cellnet_storage]", "checkpoint_interval_secs") => {
            Some("SQLite WAL 检查点执行间隔（秒，默认 60）")
        }
        ("[networks.cellnet_storage]", "backup_enabled") => {
            Some("是否启用元件网络数据库自动备份")
        }
        ("[networks.cellnet_storage]", "backup_keep") => {
            Some("自动备份保留份数（0 表示不自动清理旧备份，默认 10）")
        }

        ("[networks.chain]", "base_distance") => Some("链式传输器基础传输距离（格，默认 16）"),
        ("[networks.chain]", "distance_per_module") => {
            Some("每片链式距离模块增加的传输距离（格，默认 16）")
        }
        ("[networks.chain]", "max_distance") => Some("链式传输距离硬上限（格，默认 64）"),
        ("[networks.chain]", "cache_ttl_ticks") => {
            Some("链式传输目标缓存存活时间（网络刻，默认 40）")
        }
        ("[networks.chain]", "idle_ttl_ticks") => {
            Some("链式传输空线休眠存活时间（网络刻，默认 200）")
        }
        ("[networks.chain]", "work_interval_seconds") => {
            Some("链式传输工作间隔（秒；0 为满效率运行，范围 0 ~ 60）")
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
    #[serde(default)]
    struct Wrapper {
        networks: NetworksConfig,
    }

    #[test]
    fn defaults_match_networks_expansion_config() {
        let cfg = NetworksConfig::default();
        assert!(cfg.enabled);
        assert!(!cfg.debug);
        assert_eq!(cfg.max_nodes_per_network, 8_000);
        assert_eq!(cfg.grid_new_style_max_custom_amount, 2_304);
        assert!(!cfg.ban_quantum_in_quantum);
        assert_eq!(cfg.drawer_auto_save_period_secs, 300);
        assert!(cfg.fast_interact_quantum);
        assert!(cfg.enable_pinyin_search);
        assert_eq!(cfg.cellnet.max_item_types, 64);
        assert!(cfg.cellnet.assembly_batch_fetch);
        assert!(cfg.cellnet_storage.wal_mode);
        assert_eq!(cfg.cellnet_storage.checkpoint_interval_secs, 60);
        assert!(cfg.cellnet_storage.backup_enabled);
        assert_eq!(cfg.cellnet_storage.backup_keep, 10);
        assert_eq!(cfg.chain.base_distance, 16);
        assert_eq!(cfg.chain.distance_per_module, 16);
        assert_eq!(cfg.chain.max_distance, 64);
        assert_eq!(cfg.chain.cache_ttl_ticks, 40);
        assert_eq!(cfg.chain.idle_ttl_ticks, 200);
        assert_eq!(cfg.chain.work_interval_seconds, 0);
        assert!(cfg.collect_rune_enabled);
        assert_eq!(cfg.record_gc_threshold, 131_072);
        assert_eq!(cfg.record_gc_deadline_ms, 120_000);
        assert_eq!(cfg.line_transfer_default_distance, 32);
        assert_eq!(cfg.line_transfer_plus_distance, 64);
        assert_eq!(cfg.tick_interval_ticks, 10);
    }

    #[test]
    fn toml_roundtrip_and_partial_deserialization() {
        let wrapper = Wrapper::default();
        let rendered = toml::to_string_pretty(&wrapper).expect("serialize default config");
        let parsed: Wrapper = toml::from_str(&rendered).expect("reparse default config");
        assert_eq!(parsed, wrapper);

        let partial = r#"
[networks]
enabled = false
max_nodes_per_network = 12000

[networks.chain]
base_distance = 24
work_interval_seconds = 5
"#;
        let parsed_partial: Wrapper = toml::from_str(partial).expect("parse partial config");
        assert!(!parsed_partial.networks.enabled);
        assert_eq!(parsed_partial.networks.max_nodes_per_network, 12_000);
        assert_eq!(parsed_partial.networks.chain.base_distance, 24);
        assert_eq!(parsed_partial.networks.chain.work_interval_seconds, 5);
        assert_eq!(parsed_partial.networks.tick_interval_ticks, 10);
        assert_eq!(parsed_partial.networks.cellnet.max_item_types, 64);
    }

    #[test]
    fn sanitized_clamps_invalid_values() {
        let mut cfg = NetworksConfig {
            enabled: true,
            debug: false,
            max_nodes_per_network: 0,
            grid_new_style_max_custom_amount: -5,
            ban_quantum_in_quantum: false,
            drawer_auto_save_period_secs: 0,
            fast_interact_quantum: true,
            enable_pinyin_search: true,
            cellnet: CellnetConfig {
                max_item_types: 0,
                assembly_batch_fetch: false,
            },
            cellnet_storage: CellnetStorageConfig {
                wal_mode: true,
                checkpoint_interval_secs: 0,
                backup_enabled: true,
                backup_keep: 0,
            },
            chain: ChainConfig {
                base_distance: -10,
                distance_per_module: -4,
                max_distance: 4,
                cache_ttl_ticks: 0,
                idle_ttl_ticks: 0,
                work_interval_seconds: 999,
            },
            collect_rune_enabled: true,
            record_gc_threshold: 0,
            record_gc_deadline_ms: 0,
            line_transfer_default_distance: -1,
            line_transfer_plus_distance: 10,
            tick_interval_ticks: 0,
        };
        cfg.sanitized();

        assert_eq!(cfg.max_nodes_per_network, 8_000);
        assert_eq!(cfg.grid_new_style_max_custom_amount, 2_304);
        assert_eq!(cfg.drawer_auto_save_period_secs, 300);
        assert_eq!(cfg.cellnet.max_item_types, 64);
        assert_eq!(cfg.cellnet_storage.checkpoint_interval_secs, 60);
        assert_eq!(cfg.cellnet_storage.backup_keep, 0);
        assert_eq!(cfg.chain.base_distance, 16);
        assert_eq!(cfg.chain.distance_per_module, 16);
        assert_eq!(cfg.chain.max_distance, 64);
        assert_eq!(cfg.chain.cache_ttl_ticks, 40);
        assert_eq!(cfg.chain.idle_ttl_ticks, 200);
        assert_eq!(cfg.chain.work_interval_seconds, 60);
        assert_eq!(cfg.record_gc_threshold, 131_072);
        assert_eq!(cfg.record_gc_deadline_ms, 120_000);
        assert_eq!(cfg.line_transfer_default_distance, 32);
        assert_eq!(cfg.line_transfer_plus_distance, 64);
        assert_eq!(cfg.tick_interval_ticks, 10);

        cfg.max_nodes_per_network = 999_999;
        cfg.tick_interval_ticks = 9_999;
        cfg.sanitized();
        assert_eq!(cfg.max_nodes_per_network, 50_000);
        assert_eq!(cfg.tick_interval_ticks, 200);
    }

    #[test]
    fn all_serialized_sections_and_keys_have_zh_comments() {
        let wrapper = Wrapper::default();
        let raw = toml::to_string_pretty(&wrapper).expect("serialize wrapper");
        let mut current_section = String::new();
        for line in raw.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with('[') && trimmed.ends_with(']') {
                current_section = trimmed.to_string();
                assert!(
                    section_comment_zh(&current_section).is_some(),
                    "missing section_comment_zh for {current_section}"
                );
            } else if let Some((key, _)) = trimmed.split_once('=') {
                let key = key.trim();
                assert!(
                    key_comment_zh(&current_section, key).is_some(),
                    "missing key_comment_zh for ({current_section}, {key})"
                );
            }
        }
    }
}
