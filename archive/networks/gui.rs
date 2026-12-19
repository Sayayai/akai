use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use super::types::{
    AccessMode, BlockCoord, CraftType, Facing, FilterMode, ItemFlowRecord, ItemKey, MatchOption,
    NetworkMachineData, SortOrder, StoredItemStack, TransferDirection,
};

/// Maximum custom single-click withdraw amount in Advanced/NewStyle Grids (matches `config.yml`).
pub const MAX_CUSTOM_GRID_AMOUNT: i32 = 2304;
/// Maximum custom limit for Quantum Storage (matches `NetworksExpansion`).
pub const MAX_QUANTUM_CUSTOM_LIMIT: i64 = 140_737_488_355_328;

/// A single rendered slot in a 27-slot (3-row) or 54-slot (6-row) vanilla virtual chest menu.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuiSlotItem {
    /// Vanilla Minecraft item identifier used as icon (e.g. `"minecraft:diamond"`).
    pub material: String,
    /// Visual stack count (`1..=64`).
    pub count: i32,
    /// Formatted/colored display name shown to vanilla Java clients.
    pub name: String,
    /// Formatted/colored lore lines.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lore: Vec<String>,
    /// Whether to show enchantment glint for active toggles/selected tabs.
    #[serde(default)]
    pub glint: bool,
    /// Optional backing `ItemKey` when this slot represents a stored or recipe item.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_key: Option<ItemKey>,
    /// Optional semantic tag so click handlers don't rely solely on hardcoded slot numbers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<SlotTag>,
}

impl GuiSlotItem {
    pub fn icon(material: impl AsRef<str>, name: impl Into<String>) -> Self {
        Self {
            material: material.as_ref().to_string(),
            count: 1,
            name: name.into(),
            lore: Vec::new(),
            glint: false,
            item_key: None,
            tag: None,
        }
    }

    pub fn with_count(mut self, count: i32) -> Self {
        self.count = count.clamp(1, 64);
        self
    }

    pub fn with_lore(mut self, lore: Vec<String>) -> Self {
        self.lore = lore;
        self
    }

    pub fn with_glint(mut self, glint: bool) -> Self {
        self.glint = glint;
        self
    }

    pub fn with_item_key(mut self, key: ItemKey) -> Self {
        self.item_key = Some(key);
        self
    }

    pub fn with_tag(mut self, tag: SlotTag) -> Self {
        self.tag = Some(tag);
        self
    }

    pub fn filler_pane(material: &str) -> Self {
        Self::icon(material, " ")
    }
}

/// Semantic tag attached to interactive slots for reliable click routing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SlotTag {
    GridItem { index: usize },
    PrevPage,
    NextPage,
    SearchFilter,
    SortToggle,
    CustomAmount,
    DepositAll,
    Refresh,
    Back,
    Close,
    CraftMatrix { matrix_index: usize },
    CraftOutput,
    CraftX1,
    CraftX64,
    ClearCraftingGrid,
    ToggleSmartMode,
    QuantumLock,
    QuantumVoid,
    QuantumCustomLimit,
    QuantumDeposit,
    QuantumWithdraw,
    DrawerSlot { slot_index: usize },
    DrawerLock,
    DrawerVoid,
    CellSlot { slot_index: usize, cell_uuid: Option<String> },
    EnderChannel,
    CargoFacing,
    CargoFilterMode,
    CargoMatchOption,
    CargoDirection,
    CargoTemplate { template_index: usize },
    EncodeBlueprint,
    GuideCategory { category_index: usize },
    GuideEntry { item_id: String },
}

/// 100% vanilla-compatible 3-row (27-slot) or 6-row (54-slot) virtual chest menu view.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuiView {
    pub title: String,
    /// Strictly 3 (27 slots) or 6 (54 slots) for vanilla Java client compatibility.
    pub rows: u8,
    pub slots: Vec<Option<GuiSlotItem>>,
}

impl GuiView {
    pub fn new(title: impl Into<String>, rows: u8) -> Self {
        let normalized_rows = if rows <= 3 { 3 } else { 6 };
        let total = usize::from(normalized_rows) * 9;
        Self {
            title: title.into(),
            rows: normalized_rows,
            slots: vec![None; total],
        }
    }

    pub fn slot_count(&self) -> usize {
        self.slots.len()
    }

    pub fn set_slot(&mut self, index: usize, item: GuiSlotItem) {
        if index < self.slots.len() {
            self.slots[index] = Some(item);
        }
    }

    pub fn fill_empty_with_pane(&mut self, pane_material: &str) {
        for slot in &mut self.slots {
            if slot.is_none() {
                *slot = Some(GuiSlotItem::filler_pane(pane_material));
            }
        }
    }

    pub fn fill_row_with_pane(&mut self, row: usize, pane_material: &str) {
        let start = row * 9;
        let end = (start + 9).min(self.slots.len());
        for idx in start..end {
            if self.slots[idx].is_none() {
                self.slots[idx] = Some(GuiSlotItem::filler_pane(pane_material));
            }
        }
    }
}

/// All NetworksExpansion GUI screen kinds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GuiKind {
    NetworkGrid {
        controller: BlockCoord,
        page: usize,
        sort: SortOrder,
        filter: Option<String>,
        custom_amount: i32,
        is_new_style: bool,
    },
    NetworkCraftingGrid {
        controller: BlockCoord,
        page: usize,
        sort: SortOrder,
        filter: Option<String>,
        grid_slots: [Option<ItemKey>; 9],
        smart_mode: bool,
    },
    QuantumStorage {
        coord: BlockCoord,
    },
    NetworksDrawer {
        coord: BlockCoord,
        page: usize,
    },
    CellDrive {
        coord: BlockCoord,
    },
    EnderDrive {
        coord: BlockCoord,
    },
    CellBrowser {
        cell_uuid: String,
        drive_coord: Option<BlockCoord>,
        page: usize,
        filter: Option<String>,
    },
    CargoMachine {
        coord: BlockCoord,
    },
    AutoCrafter {
        coord: BlockCoord,
    },
    BlueprintEncoder {
        coord: BlockCoord,
    },
    AssemblyDrive {
        coord: BlockCoord,
    },
    ItemFlowViewer {
        controller: BlockCoord,
        page: usize,
    },
    ExpansionGuide {
        category_index: usize,
        page: usize,
        viewing_recipe_for: Option<String>,
    },
}

// ---------------------------------------------------------------------------
// Decoupled Data Snapshots for Rendering
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
pub struct GridSnapshot {
    pub items: Vec<StoredItemStack>,
    pub power_stored: i64,
    pub power_capacity: i64,
}

#[derive(Clone, Debug, Default)]
pub struct CraftingGridSnapshot {
    pub grid: GridSnapshot,
    pub output: Option<StoredItemStack>,
    pub last_crafted: Option<(String, i32)>,
}

#[derive(Clone, Debug)]
pub struct QuantumStorageSnapshot {
    pub coord: BlockCoord,
    pub tier: u8,
    pub stored: Option<StoredItemStack>,
    pub limit: i64,
    pub custom_limit: Option<i64>,
    pub locked: bool,
    pub void_excess: bool,
}

#[derive(Clone, Debug)]
pub struct DrawerSnapshot {
    pub coord: BlockCoord,
    pub tier: u8,
    pub slots: Vec<Option<StoredItemStack>>,
    pub slot_capacity: i64,
    pub locked: bool,
    pub void_excess: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CellSlotSummary {
    pub cell_uuid: String,
    pub display_name: String,
    pub material: String,
    pub used_types: usize,
    pub max_types: usize,
    pub used_bytes: i64,
    pub max_bytes: i64,
}

#[derive(Clone, Debug)]
pub struct CellDriveSnapshot {
    pub coord: BlockCoord,
    pub cells: Vec<Option<CellSlotSummary>>,
    pub power_stored: i64,
    pub is_ender: bool,
    pub channel_id: Option<String>,
}

#[derive(Clone, Debug)]
pub struct CellBrowserSnapshot {
    pub cell_uuid: String,
    pub cell_name: String,
    pub items: Vec<StoredItemStack>,
    pub used_types: usize,
    pub max_types: usize,
    pub used_bytes: i64,
    pub max_bytes: i64,
}

#[derive(Clone, Debug)]
pub struct CargoMachineSnapshot {
    pub machine: NetworkMachineData,
    pub target_block_name: Option<String>,
    pub status_message: String,
}

#[derive(Clone, Debug)]
pub struct AutoCrafterSnapshot {
    pub coord: BlockCoord,
    pub craft_type: CraftType,
    pub blueprint_name: Option<String>,
    pub blueprint_output: Option<ItemKey>,
    pub is_advanced: bool,
    pub status_message: String,
    pub buffer_items: Vec<Option<ItemKey>>,
}

#[derive(Clone, Debug)]
pub struct BlueprintEncoderSnapshot {
    pub coord: BlockCoord,
    pub craft_type: CraftType,
    pub recipe_slots: [Option<ItemKey>; 9],
    pub output: Option<ItemKey>,
    pub has_blank_blueprint: bool,
}

#[derive(Clone, Debug)]
pub struct AssemblyRecipeSummary {
    pub blueprint_name: String,
    pub output: ItemKey,
    pub target_stock: i64,
    pub current_stock: i64,
    pub active: bool,
}

#[derive(Clone, Debug)]
pub struct AssemblyDriveSnapshot {
    pub coord: BlockCoord,
    pub recipes: Vec<AssemblyRecipeSummary>,
    pub active_tasks: usize,
    pub power_stored: i64,
}

#[derive(Clone, Debug)]
pub struct ItemFlowSnapshot {
    pub controller: BlockCoord,
    pub records: Vec<ItemFlowRecord>,
}

// ---------------------------------------------------------------------------
// Built-in Guide Book Catalog (Slimefun-style Categories + 3x3 Recipes)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuideRecipeEntry {
    pub item_id: String,
    pub display_name: String,
    pub icon_material: String,
    pub craft_type: CraftType,
    pub description: Vec<String>,
    /// 3x3 crafting grid (row-major, 9 slots). Each slot is an optional item_id or display label.
    pub recipe: [Option<String>; 9],
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuideCategory {
    pub id: String,
    pub display_name: String,
    pub icon_material: String,
    pub entries: Vec<GuideRecipeEntry>,
}

#[derive(Clone, Debug)]
pub struct GuideCatalog {
    pub categories: Vec<GuideCategory>,
}

impl Default for GuideCatalog {
    fn default() -> Self {
        Self::builtin_default()
    }
}

impl GuideCatalog {
    /// Returns a comprehensive default NetworksExpansion guide catalog for vanilla Java players.
    pub fn builtin_default() -> Self {
        let s = |v: &str| Some(v.to_string());
        Self {
            categories: vec![
                GuideCategory {
                    id: "core".to_string(),
                    display_name: "§b核心网络方块 / Core Network".to_string(),
                    icon_material: "minecraft:beacon".to_string(),
                    entries: vec![
                        GuideRecipeEntry {
                            item_id: "NTW_CONTROLLER".to_string(),
                            display_name: "§b网络控制器 (Network Controller)".to_string(),
                            icon_material: "minecraft:beacon".to_string(),
                            craft_type: CraftType::EnhancedCraftingTable,
                            description: vec![
                                "§7每个网络的核心中枢，每个网络仅允许放置 1 个。".to_string(),
                                "§7连接桥接器、网格、存储和自动化机器。".to_string(),
                            ],
                            recipe: [
                                s("minecraft:netherite_ingot"),
                                s("minecraft:redstone_block"),
                                s("minecraft:netherite_ingot"),
                                s("minecraft:diamond_block"),
                                s("minecraft:beacon"),
                                s("minecraft:diamond_block"),
                                s("minecraft:netherite_ingot"),
                                s("minecraft:redstone_block"),
                                s("minecraft:netherite_ingot"),
                            ],
                        },
                        GuideRecipeEntry {
                            item_id: "NTW_BRIDGE".to_string(),
                            display_name: "§f网络桥接器 (Network Bridge)".to_string(),
                            icon_material: "minecraft:white_stained_glass".to_string(),
                            craft_type: CraftType::CraftingTable,
                            description: vec!["§7延伸网络连接范围的基础线缆方块。".to_string()],
                            recipe: [
                                s("minecraft:glass"),
                                s("minecraft:iron_ingot"),
                                s("minecraft:glass"),
                                s("minecraft:iron_ingot"),
                                s("minecraft:redstone"),
                                s("minecraft:iron_ingot"),
                                s("minecraft:glass"),
                                s("minecraft:iron_ingot"),
                                s("minecraft:glass"),
                            ],
                        },
                        GuideRecipeEntry {
                            item_id: "NTW_GRID".to_string(),
                            display_name: "§b网络网格 (Network Grid)".to_string(),
                            icon_material: "minecraft:observer".to_string(),
                            craft_type: CraftType::EnhancedCraftingTable,
                            description: vec!["§7以箱子界面浏览、搜索与存取整个网络的物品。".to_string()],
                            recipe: [
                                s("minecraft:iron_ingot"),
                                s("minecraft:glass_pane"),
                                s("minecraft:iron_ingot"),
                                s("minecraft:chest"),
                                s("NTW_BRIDGE"),
                                s("minecraft:chest"),
                                s("minecraft:iron_ingot"),
                                s("minecraft:redstone"),
                                s("minecraft:iron_ingot"),
                            ],
                        },
                        GuideRecipeEntry {
                            item_id: "NTW_CRAFTING_GRID".to_string(),
                            display_name: "§b网络合成网格 (Crafting Grid)".to_string(),
                            icon_material: "minecraft:crafting_table".to_string(),
                            craft_type: CraftType::EnhancedCraftingTable,
                            description: vec!["§7内置 3x3 合成与智能补料的网络网格。".to_string()],
                            recipe: [
                                s("minecraft:crafting_table"),
                                s("NTW_GRID"),
                                s("minecraft:crafting_table"),
                                s("minecraft:redstone"),
                                s("minecraft:diamond"),
                                s("minecraft:redstone"),
                                None,
                                None,
                                None,
                            ],
                        },
                    ],
                },
                GuideCategory {
                    id: "storage".to_string(),
                    display_name: "§6量子存储与抽屉 / Storage".to_string(),
                    icon_material: "minecraft:ender_chest".to_string(),
                    entries: vec![
                        GuideRecipeEntry {
                            item_id: "NTW_QUANTUM_STORAGE_1".to_string(),
                            display_name: "§6量子存储 I (Quantum Storage I)".to_string(),
                            icon_material: "minecraft:white_terracotta".to_string(),
                            craft_type: CraftType::QuantumWorkbench,
                            description: vec!["§7单种类海量存储，支持锁定与溢出销毁。".to_string()],
                            recipe: [
                                s("minecraft:iron_ingot"),
                                s("minecraft:chest"),
                                s("minecraft:iron_ingot"),
                                s("minecraft:chest"),
                                s("minecraft:ender_pearl"),
                                s("minecraft:chest"),
                                s("minecraft:iron_ingot"),
                                s("minecraft:chest"),
                                s("minecraft:iron_ingot"),
                            ],
                        },
                        GuideRecipeEntry {
                            item_id: "NTW_EXPANSION_DRAWER_1".to_string(),
                            display_name: "§6网络抽屉 I (Networks Drawer I)".to_string(),
                            icon_material: "minecraft:barrel".to_string(),
                            craft_type: CraftType::ExpansionWorkbench,
                            description: vec!["§7多槽位大容量网络抽屉，支持批量存取。".to_string()],
                            recipe: [
                                s("minecraft:oak_planks"),
                                s("minecraft:barrel"),
                                s("minecraft:oak_planks"),
                                s("minecraft:barrel"),
                                s("NTW_BRIDGE"),
                                s("minecraft:barrel"),
                                s("minecraft:oak_planks"),
                                s("minecraft:barrel"),
                                s("minecraft:oak_planks"),
                            ],
                        },
                        GuideRecipeEntry {
                            item_id: "NTW_EXPANSION_CELL_DRIVE".to_string(),
                            display_name: "§3元件驱动器 (Cell Drive)".to_string(),
                            icon_material: "minecraft:chiseled_bookshelf".to_string(),
                            craft_type: CraftType::ExpansionWorkbench,
                            description: vec!["§7插入存储元件将海量物品接入网络。".to_string()],
                            recipe: [
                                s("minecraft:iron_block"),
                                s("NTW_BRIDGE"),
                                s("minecraft:iron_block"),
                                s("minecraft:redstone_block"),
                                s("minecraft:ender_chest"),
                                s("minecraft:redstone_block"),
                                s("minecraft:iron_block"),
                                s("NTW_BRIDGE"),
                                s("minecraft:iron_block"),
                            ],
                        },
                    ],
                },
                GuideCategory {
                    id: "cargo".to_string(),
                    display_name: "§e货运与链式传输 / Cargo & Chain".to_string(),
                    icon_material: "minecraft:hopper".to_string(),
                    entries: vec![
                        GuideRecipeEntry {
                            item_id: "NTW_PUSHER".to_string(),
                            display_name: "§e网络推送器 (Network Pusher)".to_string(),
                            icon_material: "minecraft:dispenser".to_string(),
                            craft_type: CraftType::CraftingTable,
                            description: vec!["§7将网络中的物品推送到目标容器。".to_string()],
                            recipe: [
                                s("minecraft:iron_ingot"),
                                s("minecraft:piston"),
                                s("minecraft:iron_ingot"),
                                s("minecraft:redstone"),
                                s("NTW_BRIDGE"),
                                s("minecraft:redstone"),
                                None,
                                s("minecraft:hopper"),
                                None,
                            ],
                        },
                        GuideRecipeEntry {
                            item_id: "NTW_GRABBER".to_string(),
                            display_name: "§e网络抓取器 (Network Grabber)".to_string(),
                            icon_material: "minecraft:dropper".to_string(),
                            craft_type: CraftType::CraftingTable,
                            description: vec!["§7从目标容器抓取物品存入网络。".to_string()],
                            recipe: [
                                s("minecraft:iron_ingot"),
                                s("minecraft:sticky_piston"),
                                s("minecraft:iron_ingot"),
                                s("minecraft:redstone"),
                                s("NTW_BRIDGE"),
                                s("minecraft:redstone"),
                                None,
                                s("minecraft:hopper"),
                                None,
                            ],
                        },
                        GuideRecipeEntry {
                            item_id: "NTW_EXPANSION_CHAIN_PUSHER".to_string(),
                            display_name: "§e链式推送器 (Chain Pusher)".to_string(),
                            icon_material: "minecraft:chain".to_string(),
                            craft_type: CraftType::ExpansionWorkbench,
                            description: vec!["§7按轮询/优先级/均衡模式向多个链式目标推送物品。".to_string()],
                            recipe: [
                                s("minecraft:chain"),
                                s("NTW_PUSHER"),
                                s("minecraft:chain"),
                                s("minecraft:ender_pearl"),
                                s("NTW_BRIDGE"),
                                s("minecraft:ender_pearl"),
                                None,
                                None,
                                None,
                            ],
                        },
                    ],
                },
                GuideCategory {
                    id: "automation".to_string(),
                    display_name: "§a自动化与蓝图 / Automation".to_string(),
                    icon_material: "minecraft:crafter".to_string(),
                    entries: vec![
                        GuideRecipeEntry {
                            item_id: "NTW_AUTO_CRAFTER".to_string(),
                            display_name: "§a网络自动合成机 (Auto Crafter)".to_string(),
                            icon_material: "minecraft:crafter".to_string(),
                            craft_type: CraftType::EnhancedCraftingTable,
                            description: vec!["§7放入编码后的蓝图即可自动从网络取料合成。".to_string()],
                            recipe: [
                                s("minecraft:iron_ingot"),
                                s("minecraft:crafting_table"),
                                s("minecraft:iron_ingot"),
                                s("minecraft:redstone"),
                                s("NTW_BRIDGE"),
                                s("minecraft:redstone"),
                                s("minecraft:iron_ingot"),
                                s("minecraft:hopper"),
                                s("minecraft:iron_ingot"),
                            ],
                        },
                        GuideRecipeEntry {
                            item_id: "NTW_BLUEPRINT_ENCODER".to_string(),
                            display_name: "§9蓝图编码器 (Blueprint Encoder)".to_string(),
                            icon_material: "minecraft:cartography_table".to_string(),
                            craft_type: CraftType::CraftingTable,
                            description: vec!["§7将 3x3 配方写入空白蓝图。".to_string()],
                            recipe: [
                                s("minecraft:paper"),
                                s("minecraft:lapis_lazuli"),
                                s("minecraft:paper"),
                                s("minecraft:crafting_table"),
                                s("NTW_BRIDGE"),
                                s("minecraft:crafting_table"),
                                None,
                                None,
                                None,
                            ],
                        },
                    ],
                },
                GuideCategory {
                    id: "tools".to_string(),
                    display_name: "§d网络工具 / Tools".to_string(),
                    icon_material: "minecraft:blaze_rod".to_string(),
                    entries: vec![
                        GuideRecipeEntry {
                            item_id: "NTW_PROBE".to_string(),
                            display_name: "§b网络探针 (Network Probe)".to_string(),
                            icon_material: "minecraft:spyglass".to_string(),
                            craft_type: CraftType::CraftingTable,
                            description: vec!["§7右键网络控制器查看节点数、能源与存储统计。".to_string()],
                            recipe: [
                                None,
                                s("minecraft:amethyst_shard"),
                                None,
                                None,
                                s("minecraft:copper_ingot"),
                                None,
                                None,
                                s("NTW_BRIDGE"),
                                None,
                            ],
                        },
                        GuideRecipeEntry {
                            item_id: "NTW_REMOTE".to_string(),
                            display_name: "§a网络遥控器 I (Network Remote I)".to_string(),
                            icon_material: "minecraft:recovery_compass".to_string(),
                            craft_type: CraftType::EnhancedCraftingTable,
                            description: vec!["§7绑定网络网格后在 150 格范围内远程打开。".to_string()],
                            recipe: [
                                s("minecraft:iron_ingot"),
                                s("minecraft:ender_pearl"),
                                s("minecraft:iron_ingot"),
                                s("minecraft:redstone"),
                                s("NTW_GRID"),
                                s("minecraft:redstone"),
                                s("minecraft:iron_ingot"),
                                s("minecraft:compass"),
                                s("minecraft:iron_ingot"),
                            ],
                        },
                        GuideRecipeEntry {
                            item_id: "NTW_CONFIGURATOR".to_string(),
                            display_name: "§e网络配置器 (Network Configurator)".to_string(),
                            icon_material: "minecraft:stick".to_string(),
                            craft_type: CraftType::CraftingTable,
                            description: vec!["§7潜行右键复制定向机器配置，右键粘贴至另一台机器。".to_string()],
                            recipe: [
                                None,
                                s("minecraft:redstone"),
                                s("minecraft:diamond"),
                                None,
                                s("minecraft:stick"),
                                s("minecraft:redstone"),
                                s("minecraft:stick"),
                                None,
                                None,
                            ],
                        },
                        GuideRecipeEntry {
                            item_id: "NTW_EXPANSION_COLLECT_RUNE".to_string(),
                            display_name: "§d网络符文[收纳] (Collect Rune)".to_string(),
                            icon_material: "minecraft:nether_star".to_string(),
                            craft_type: CraftType::ExpansionWorkbench,
                            description: vec!["§7绑定网络控制器后，打怪/挖矿掉落物自动收入网络。".to_string()],
                            recipe: [
                                s("minecraft:ender_pearl"),
                                s("minecraft:hopper"),
                                s("minecraft:ender_pearl"),
                                s("minecraft:diamond"),
                                s("NTW_CONTROLLER"),
                                s("minecraft:diamond"),
                                s("minecraft:ender_pearl"),
                                s("minecraft:hopper"),
                                s("minecraft:ender_pearl"),
                            ],
                        },
                    ],
                },
            ],
        }
    }

    pub fn find_entry(&self, item_id: &str) -> Option<&GuideRecipeEntry> {
        self.categories
            .iter()
            .flat_map(|c| c.entries.iter())
            .find(|e| e.item_id.eq_ignore_ascii_case(item_id))
    }

    pub fn all_item_ids(&self) -> Vec<String> {
        self.categories
            .iter()
            .flat_map(|c| c.entries.iter().map(|e| e.item_id.clone()))
            .collect()
    }
}

// ---------------------------------------------------------------------------
// GridSearchEngine (Substring + Lightweight Built-in Chinese Pinyin Matching)
// ---------------------------------------------------------------------------

/// Case-insensitive substring + lightweight built-in Chinese Pinyin (full & initial) search engine.
#[derive(Clone, Debug)]
pub struct GridSearchEngine {
    pub enable_pinyin_search: bool,
}

impl Default for GridSearchEngine {
    fn default() -> Self {
        Self {
            enable_pinyin_search: true,
        }
    }
}

#[inline]
fn contains_ascii_ci(haystack: &str, needle_lower: &[u8]) -> bool {
    let h = haystack.as_bytes();
    let nlen = needle_lower.len();
    if nlen == 0 {
        return true;
    }
    if h.len() < nlen {
        return false;
    }
    let first = needle_lower[0];
    let first_upper = first.to_ascii_uppercase();
    let last_start = h.len() - nlen;
    let mut i = 0usize;
    while i <= last_start {
        let b = h[i];
        if b == first || b == first_upper {
            let mut j = 1usize;
            while j < nlen && h[i + j].to_ascii_lowercase() == needle_lower[j] {
                j += 1;
            }
            if j == nlen {
                return true;
            }
        }
        i += 1;
    }
    false
}

#[inline]
fn is_legacy_format_code(c: char) -> bool {
    matches!(
        c,
        '0'..='9' | 'a'..='f' | 'A'..='F' | 'k'..='o' | 'K'..='O' | 'r' | 'R' | 'x' | 'X'
    )
}

#[inline]
fn has_color_marker(s: &str) -> bool {
    let b = s.as_bytes();
    // '§' in UTF-8 is [0xC2, 0xA7]; '&' is 0x26.
    b.contains(&b'&') || b.contains(&0xA7)
}

#[inline]
fn strip_color_codes_into<'a>(s: &'a str, scratch: &'a mut String) -> &'a str {
    if !has_color_marker(s) {
        return s;
    }
    scratch.clear();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if (c == '§' || c == '&')
            && let Some(&next) = chars.peek()
            && is_legacy_format_code(next)
        {
            let _ = chars.next();
            continue;
        }
        scratch.push(c);
    }
    scratch.as_str()
}

/// Cached normalized search metadata per `ItemKey::fingerprint` (thread-local, lock-free, bounded).
struct CachedSearchMeta {
    clean_lower: String,
    pinyin_full: String,
    pinyin_initials: String,
    has_cjk: bool,
}

thread_local! {
    static SEARCH_META_CACHE: std::cell::RefCell<super::types::FxHashMap<u64, CachedSearchMeta>> =
        std::cell::RefCell::new(super::types::FxHashMap::default());
}

#[inline]
fn get_or_build_search_meta<R>(
    key: &ItemKey,
    f: impl FnOnce(&CachedSearchMeta) -> R,
) -> R {
    SEARCH_META_CACHE.with(|cell| {
        let mut map = cell.borrow_mut();
        if let Some(meta) = map.get(&key.fingerprint) {
            return f(meta);
        }
        if map.len() >= 65_536 {
            map.clear();
        }
        let raw = key.display_name.as_deref().unwrap_or(
            key.custom_item_id.as_deref().unwrap_or(key.item_id.as_ref()),
        );
        let clean = strip_color_codes(raw);
        let clean_lower = clean.to_ascii_lowercase();
        let mut pinyin_full = String::new();
        let mut pinyin_initials = String::new();
        let mut has_cjk = false;
        if !clean.is_ascii() {
            for ch in clean.chars() {
                if ch.is_ascii_alphanumeric() {
                    let lo = ch.to_ascii_lowercase();
                    pinyin_full.push(lo);
                    pinyin_initials.push(lo);
                } else if ('\u{4E00}'..='\u{9FFF}').contains(&ch) {
                    has_cjk = true;
                    if let Some(py) = lookup_char_pinyin(ch) {
                        pinyin_full.push_str(py);
                        if let Some(&first) = py.as_bytes().first() {
                            pinyin_initials.push(first as char);
                        }
                    }
                }
            }
        }
        let meta = CachedSearchMeta {
            clean_lower,
            pinyin_full,
            pinyin_initials,
            has_cjk,
        };
        let r = f(&meta);
        map.insert(key.fingerprint, meta);
        r
    })
}

#[derive(Default)]
struct SearchScratch {
    clean: String,
}

impl GridSearchEngine {
    pub fn new(enable_pinyin_search: bool) -> Self {
        Self {
            enable_pinyin_search,
        }
    }

    #[inline]
    fn matches_normalized(
        &self,
        key: &ItemKey,
        q_lower: &str,
        q_is_ascii: bool,
        scratch: &mut SearchScratch,
    ) -> bool {
        if q_lower.is_empty() {
            return true;
        }

        // 1. Zero-alloc ASCII fast path on item_id, custom_item_id, and display_name
        if q_is_ascii {
            let qb = q_lower.as_bytes();
            if contains_ascii_ci(&key.item_id, qb) {
                return true;
            }
            if let Some(cid) = &key.custom_item_id {
                if contains_ascii_ci(cid, qb) {
                    return true;
                }
            }
            if key.display_name.is_some() {
                let _ = scratch;
                let enable_py = self.enable_pinyin_search;
                return get_or_build_search_meta(key, |meta| {
                    if meta.clean_lower.contains(q_lower) {
                        return true;
                    }
                    if enable_py && meta.has_cjk {
                        return meta.pinyin_initials.contains(q_lower)
                            || meta.pinyin_full.contains(q_lower);
                    }
                    false
                });
            }
            return false;
        }

        // Non-ASCII query (e.g. CJK): check display_name / searchable_name directly
        if let Some(dn) = &key.display_name {
            let clean = strip_color_codes_into(dn, &mut scratch.clean);
            if clean.contains(q_lower) || clean.to_lowercase().contains(q_lower) {
                return true;
            }
        } else {
            let searchable_raw = key.searchable_name();
            let clean = strip_color_codes_into(&searchable_raw, &mut scratch.clean);
            if clean.contains(q_lower) || clean.to_lowercase().contains(q_lower) {
                return true;
            }
        }
        false
    }

    /// Returns true if `key` matches `query` (empty query always matches).
    pub fn matches(&self, key: &ItemKey, query: &str) -> bool {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return true;
        }
        let q_is_ascii = trimmed.is_ascii();
        let q_lower = if q_is_ascii {
            trimmed.to_ascii_lowercase()
        } else {
            trimmed.to_lowercase()
        };
        let mut scratch = SearchScratch::default();
        self.matches_normalized(key, &q_lower, q_is_ascii, &mut scratch)
    }

    /// Filters and sorts a slice of `StoredItemStack` for Grid / CraftingGrid / CellBrowser display.
    pub fn filter_and_sort(
        &self,
        items: &[StoredItemStack],
        query: Option<&str>,
        sort: SortOrder,
    ) -> Vec<StoredItemStack> {
        let normalized_q = query
            .map(str::trim)
            .filter(|q| !q.is_empty())
            .map(|q| {
                let is_ascii = q.is_ascii();
                let lower = if is_ascii {
                    q.to_ascii_lowercase()
                } else {
                    q.to_lowercase()
                };
                (lower, is_ascii)
            });

        let mut scratch = SearchScratch {
            clean: String::with_capacity(64),
        };
        let mut idxs: Vec<usize> = Vec::with_capacity(items.len().min(256));
        for (idx, s) in items.iter().enumerate() {
            if s.is_empty() {
                continue;
            }
            if let Some((q_lower, is_ascii)) = &normalized_q {
                if !self.matches_normalized(&s.key, q_lower, *is_ascii, &mut scratch) {
                    continue;
                }
            }
            idxs.push(idx);
        }

        match sort {
            SortOrder::AmountDesc => idxs.sort_by(|&ia, &ib| {
                let a = &items[ia];
                let b = &items[ib];
                b.amount.cmp(&a.amount).then_with(|| {
                    let an = a.key.display_name.as_deref().unwrap_or(
                        a.key.custom_item_id.as_deref().unwrap_or(&a.key.item_id),
                    );
                    let bn = b.key.display_name.as_deref().unwrap_or(
                        b.key.custom_item_id.as_deref().unwrap_or(&b.key.item_id),
                    );
                    an.cmp(bn)
                })
            }),
            SortOrder::AmountAsc => idxs.sort_by(|&ia, &ib| {
                let a = &items[ia];
                let b = &items[ib];
                a.amount.cmp(&b.amount).then_with(|| {
                    let an = a.key.display_name.as_deref().unwrap_or(
                        a.key.custom_item_id.as_deref().unwrap_or(&a.key.item_id),
                    );
                    let bn = b.key.display_name.as_deref().unwrap_or(
                        b.key.custom_item_id.as_deref().unwrap_or(&b.key.item_id),
                    );
                    an.cmp(bn)
                })
            }),
            SortOrder::Alphabetical => {
                // Pre-populate search meta cache once per matched item, then sort with a single borrow!
                SEARCH_META_CACHE.with(|cell| {
                    {
                        let mut map = cell.borrow_mut();
                        if map.len() > 65_536 {
                            map.clear();
                        }
                        for &i in &idxs {
                            let key = &items[i].key;
                            map.entry(key.fingerprint).or_insert_with(|| {
                                let raw = key.display_name.as_deref().unwrap_or(
                                    key.custom_item_id.as_deref().unwrap_or(key.item_id.as_ref()),
                                );
                                let clean = strip_color_codes(raw);
                                let clean_lower = clean.to_ascii_lowercase();
                                let mut pinyin_full = String::new();
                                let mut pinyin_initials = String::new();
                                let mut has_cjk = false;
                                if !clean.is_ascii() {
                                    for ch in clean.chars() {
                                        if ch.is_ascii_alphanumeric() {
                                            let lo = ch.to_ascii_lowercase();
                                            pinyin_full.push(lo);
                                            pinyin_initials.push(lo);
                                        } else if ('\u{4E00}'..='\u{9FFF}').contains(&ch) {
                                            has_cjk = true;
                                            if let Some(py) = lookup_char_pinyin(ch) {
                                                pinyin_full.push_str(py);
                                                if let Some(&first) = py.as_bytes().first() {
                                                    pinyin_initials.push(first as char);
                                                }
                                            }
                                        }
                                    }
                                }
                                CachedSearchMeta {
                                    clean_lower,
                                    pinyin_full,
                                    pinyin_initials,
                                    has_cjk,
                                }
                            });
                        }
                    }
                    let map = cell.borrow();
                    // Build (idx, &str, amount) slice ONCE inside the Ref borrow: ZERO HashMap lookups during O(N log N) sort!
                    let mut keyed: Vec<(usize, &str, i64)> = Vec::with_capacity(idxs.len());
                    for &i in &idxs {
                        let s = &items[i];
                        let label: &str = match map.get(&s.key.fingerprint) {
                            Some(m) => m.clean_lower.as_str(),
                            None => s.key.display_name.as_deref().unwrap_or(
                                s.key.custom_item_id.as_deref().unwrap_or(s.key.item_id.as_ref()),
                            ),
                        };
                        keyed.push((i, label, s.amount));
                    }
                    keyed.sort_unstable_by(|a, b| a.1.cmp(b.1).then_with(|| b.2.cmp(&a.2)));
                    idxs.clear();
                    idxs.extend(keyed.into_iter().map(|(i, _, _)| i));
                });
            }
            SortOrder::ItemId => idxs.sort_by(|&ia, &ib| {
                let a = &items[ia];
                let b = &items[ib];
                a.key
                    .custom_item_id
                    .as_deref()
                    .unwrap_or(&a.key.item_id)
                    .cmp(b.key.custom_item_id.as_deref().unwrap_or(&b.key.item_id))
                    .then_with(|| b.amount.cmp(&a.amount))
            }),
        }
        idxs.into_iter().map(|i| items[i].clone()).collect()
    }

    /// Pagination-aware O(N + k log k) partial-sort variant of [`Self::filter_and_sort`].
    /// Uses `select_nth_unstable_by` to select ONLY the items visible on `page` (e.g. 36-45 slots)
    /// and clones only those visible items, returning `(page_items, total_matched_count)`.
    pub fn filter_and_sort_page(
        &self,
        items: &[StoredItemStack],
        query: Option<&str>,
        sort: SortOrder,
        page: usize,
        page_size: usize,
    ) -> (Vec<StoredItemStack>, usize) {
        if page_size == 0 {
            return (Vec::new(), 0);
        }
        let normalized_q = query
            .map(str::trim)
            .filter(|q| !q.is_empty())
            .map(|q| {
                let is_ascii = q.is_ascii();
                let lower = if is_ascii {
                    q.to_ascii_lowercase()
                } else {
                    q.to_lowercase()
                };
                (lower, is_ascii)
            });

        let mut scratch = SearchScratch {
            clean: String::with_capacity(64),
        };
        let mut idxs: Vec<usize> = Vec::with_capacity(items.len().min(256));
        for (idx, s) in items.iter().enumerate() {
            if s.is_empty() {
                continue;
            }
            if let Some((q_lower, is_ascii)) = &normalized_q {
                if !self.matches_normalized(&s.key, q_lower, *is_ascii, &mut scratch) {
                    continue;
                }
            }
            idxs.push(idx);
        }

        let total = idxs.len();
        if total == 0 {
            return (Vec::new(), 0);
        }
        let start = page.saturating_mul(page_size);
        if start >= total {
            return (Vec::new(), total);
        }
        let end = (start + page_size).min(total);

        // Helper closure to partial-sort any slice in O(N + k log k)
        fn select_page<T, F>(slice: &mut [T], start: usize, end: usize, mut cmp: F)
        where
            F: FnMut(&T, &T) -> std::cmp::Ordering,
        {
            let len = slice.len();
            if end < len {
                slice.select_nth_unstable_by(end, &mut cmp);
            }
            let prefix = &mut slice[..end];
            if start > 0 && start < end {
                prefix.select_nth_unstable_by(start, &mut cmp);
            }
            prefix[start..end].sort_unstable_by(cmp);
        }

        match sort {
            SortOrder::AmountDesc => {
                select_page(&mut idxs, start, end, |&ia, &ib| {
                    let a = &items[ia];
                    let b = &items[ib];
                    b.amount.cmp(&a.amount).then_with(|| {
                        let an = a.key.display_name.as_deref().unwrap_or(
                            a.key.custom_item_id.as_deref().unwrap_or(&a.key.item_id),
                        );
                        let bn = b.key.display_name.as_deref().unwrap_or(
                            b.key.custom_item_id.as_deref().unwrap_or(&b.key.item_id),
                        );
                        an.cmp(bn)
                    })
                });
                let page_out = idxs[start..end].iter().map(|&i| items[i].clone()).collect();
                (page_out, total)
            }
            SortOrder::AmountAsc => {
                select_page(&mut idxs, start, end, |&ia, &ib| {
                    let a = &items[ia];
                    let b = &items[ib];
                    a.amount.cmp(&b.amount).then_with(|| {
                        let an = a.key.display_name.as_deref().unwrap_or(
                            a.key.custom_item_id.as_deref().unwrap_or(&a.key.item_id),
                        );
                        let bn = b.key.display_name.as_deref().unwrap_or(
                            b.key.custom_item_id.as_deref().unwrap_or(&b.key.item_id),
                        );
                        an.cmp(bn)
                    })
                });
                let page_out = idxs[start..end].iter().map(|&i| items[i].clone()).collect();
                (page_out, total)
            }
            SortOrder::ItemId => {
                select_page(&mut idxs, start, end, |&ia, &ib| {
                    let a = &items[ia];
                    let b = &items[ib];
                    a.key
                        .custom_item_id
                        .as_deref()
                        .unwrap_or(&a.key.item_id)
                        .cmp(b.key.custom_item_id.as_deref().unwrap_or(&b.key.item_id))
                        .then_with(|| b.amount.cmp(&a.amount))
                });
                let page_out = idxs[start..end].iter().map(|&i| items[i].clone()).collect();
                (page_out, total)
            }
            SortOrder::Alphabetical => SEARCH_META_CACHE.with(|cell| {
                {
                    let mut map = cell.borrow_mut();
                    if map.len() > 65_536 {
                        map.clear();
                    }
                    for &i in &idxs {
                        let key = &items[i].key;
                        map.entry(key.fingerprint).or_insert_with(|| {
                            let raw = key.display_name.as_deref().unwrap_or(
                                key.custom_item_id.as_deref().unwrap_or(key.item_id.as_ref()),
                            );
                            let clean = strip_color_codes(raw);
                            let clean_lower = clean.to_ascii_lowercase();
                            let mut pinyin_full = String::new();
                            let mut pinyin_initials = String::new();
                            let mut has_cjk = false;
                            if !clean.is_ascii() {
                                for ch in clean.chars() {
                                    if ch.is_ascii_alphanumeric() {
                                        let lo = ch.to_ascii_lowercase();
                                        pinyin_full.push(lo);
                                        pinyin_initials.push(lo);
                                    } else if ('\u{4E00}'..='\u{9FFF}').contains(&ch) {
                                        has_cjk = true;
                                        if let Some(py) = lookup_char_pinyin(ch) {
                                            pinyin_full.push_str(py);
                                            if let Some(&first) = py.as_bytes().first() {
                                                pinyin_initials.push(first as char);
                                            }
                                        }
                                    }
                                }
                            }
                            CachedSearchMeta {
                                clean_lower,
                                pinyin_full,
                                pinyin_initials,
                                has_cjk,
                            }
                        });
                    }
                }
                let map = cell.borrow();
                let mut keyed: Vec<(usize, &str, i64)> = Vec::with_capacity(idxs.len());
                for &i in &idxs {
                    let s = &items[i];
                    let label: &str = match map.get(&s.key.fingerprint) {
                        Some(m) => m.clean_lower.as_str(),
                        None => s.key.display_name.as_deref().unwrap_or(
                            s.key.custom_item_id.as_deref().unwrap_or(s.key.item_id.as_ref()),
                        ),
                    };
                    keyed.push((i, label, s.amount));
                }
                select_page(&mut keyed, start, end, |a, b| {
                    a.1.cmp(b.1).then_with(|| b.2.cmp(&a.2))
                });
                let page_out = keyed[start..end]
                    .iter()
                    .map(|&(i, _, _)| items[i].clone())
                    .collect();
                (page_out, total)
            }),
        }
    }
}

/// Strips legacy `§x` / `&x` formatting codes from display names before searching.
pub fn strip_color_codes(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if (c == '§' || c == '&')
            && let Some(&next) = chars.peek()
            && is_legacy_format_code(next)
        {
            let _ = chars.next();
            continue;
        }
        out.push(c);
    }
    out
}

#[inline]
fn to_pinyin_full_and_initials_into(text: &str, full: &mut String, initials: &mut String) {
    full.clear();
    initials.clear();
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() {
            let lower = ch.to_ascii_lowercase();
            full.push(lower);
            initials.push(lower);
        } else if let Some(py) = lookup_char_pinyin(ch) {
            full.push_str(py);
            if let Some(&first) = py.as_bytes().first() {
                initials.push(first as char);
            }
        }
    }
}

/// Converts common Minecraft & NetworksExpansion Chinese characters to `(full_pinyin, initials)`.
pub fn to_pinyin_full_and_initials(text: &str) -> (String, String) {
    let mut full = String::with_capacity(text.len());
    let mut initials = String::with_capacity(text.len() / 2);
    to_pinyin_full_and_initials_into(text, &mut full, &mut initials);
    (full, initials)
}

fn lookup_char_pinyin(ch: char) -> Option<&'static str> {
    Some(match ch {
        // Common Minecraft ores, materials & blocks
        '钻' => "zuan",
        '石' => "shi",
        '铁' => "tie",
        '金' => "jin",
        '铜' => "tong",
        '锭' => "ding",
        '块' => "kuai",
        '矿' => "kuang",
        '红' => "hong",
        '煤' => "mei",
        '炭' => "tan",
        '绿' => "lv",
        '宝' => "bao",
        '青' => "qing",
        '下' => "xia",
        '界' => "jie",
        '合' => "he",
        '圆' => "yuan",
        '头' => "tou",
        '深' => "shen",
        '板' => "ban",
        '岩' => "yan",
        '木' => "mu",
        '原' => "yuan",
        '橡' => "xiang",
        '白' => "bai",
        '桦' => "hua",
        '云' => "yun",
        '杉' => "shan",
        '玻' => "bo",
        '璃' => "li",
        '砂' => "sha",
        '沙' => "sha",
        '土' => "tu",
        '泥' => "ni",
        '草' => "cao",
        '水' => "shui",
        '桶' => "tong",
        '熔' => "rong",
        '炉' => "lu",
        '箱' => "xiang",
        '子' => "zi",
        '末' => "mo",
        '影' => "ying",
        '珍' => "zhen",
        '珠' => "zhu",
        '眼' => "yan",
        '潜' => "qian",
        '盒' => "he",
        '火' => "huo",
        '药' => "yao",
        '把' => "ba",
        '骨' => "gu",
        '粉' => "fen",
        '线' => "xian",
        '弓' => "gong",
        '箭' => "jian",
        '剑' => "jian",
        '镐' => "gao",
        '斧' => "fu",
        '锹' => "qiao",
        '锄' => "chu",
        '盔' => "kui",
        '甲' => "jia",
        '靴' => "xue",
        '书' => "shu",
        '附' => "fu",
        '魔' => "mo",
        '台' => "tai",
        '工' => "gong",
        '作' => "zuo",
        '漏' => "lou",
        '斗' => "dou",
        '活' => "huo",
        '塞' => "sai",
        '粘' => "zhan",
        '液' => "ye",
        '球' => "qiu",
        '观' => "guan",
        '察' => "cha",
        '者' => "zhe",
        '发' => "fa",
        '射' => "she",
        '投' => "tou",
        '掷' => "zhi",
        '中' => "zhong",
        '继' => "ji",
        '比' => "bi",
        '较' => "jiao",
        '灯' => "deng",
        '荧' => "ying",
        '海' => "hai",
        '晶' => "jing",
        '紫' => "zi",
        '黑' => "hei",
        '曜' => "yao",
        '信' => "xin",
        '标' => "biao",
        '星' => "xing",
        '龙' => "long",
        '蛋' => "dan",
        '鞘' => "qiao",
        '翅' => "chi",
        '图' => "tu",
        '腾' => "teng",
        '苹' => "ping",
        '果' => "guo",
        '面' => "mian",
        '包' => "bao",
        '牛' => "niu",
        '排' => "pai",
        '猪' => "zhu",
        '羊' => "yang",
        '毛' => "mao",
        '纸' => "zhi",
        '皮' => "pi",
        '革' => "ge",
        // Networks & NetworksExpansion terminology
        '网' => "wang",
        '络' => "luo",
        '拓' => "tuo",
        '展' => "zhan",
        '控' => "kong",
        '制' => "zhi",
        '器' => "qi",
        '桥' => "qiao",
        '接' => "jie",
        '格' => "ge",
        '成' => "cheng",
        '蓝' => "lan",
        '量' => "liang",
        '存' => "cun",
        '储' => "chu",
        '抽' => "chou",
        '屉' => "ti",
        '元' => "yuan",
        '件' => "jian",
        '驱' => "qu",
        '动' => "dong",
        '货' => "huo",
        '运' => "yun",
        '推' => "tui",
        '送' => "song",
        '抓' => "zhua",
        '取' => "qu",
        '无' => "wu",
        '遥' => "yao",
        '链' => "lian",
        '式' => "shi",
        '装' => "zhuang",
        '配' => "pei",
        '能' => "neng",
        '源' => "yuan",
        '真' => "zhen",
        '空' => "kong",
        '清' => "qing",
        '除' => "chu",
        '指' => "zhi",
        '南' => "nan",
        '符' => "fu",
        '文' => "wen",
        '收' => "shou",
        '纳' => "na",
        '探' => "tan",
        '针' => "zhen",
        '蜡' => "la",
        '笔' => "bi",
        '置' => "zhi",
        '耙' => "pa",
        '管' => "guan",
        '理' => "li",
        '监' => "jian",
        '视' => "shi",
        '流' => "liu",
        '高' => "gao",
        '级' => "ji",
        '自' => "zi",
        '编' => "bian",
        '码' => "ma",
        '解' => "jie",
        '频' => "pin",
        '道' => "dao",
        '容' => "rong",
        '填' => "tian",
        '充' => "chong",
        '转' => "zhuan",
        '移' => "yi",
        '刷' => "shua",
        '棒' => "bang",
        '示' => "shi",
        '框' => "kuang",
        '贴' => "tie",
        '定' => "ding",
        '时' => "shi",
        '机' => "ji",
        '状' => "zhuang",
        '态' => "tai",
        '查' => "cha",
        '看' => "kan",
        '剪' => "jian",
        '切' => "qie",
        '输' => "shu",
        '入' => "ru",
        '出' => "chu",
        '单' => "dan",
        '向' => "xiang",
        '双' => "shuang",
        '智' => "zhi",
        '贪' => "tan",
        '婪' => "lan",
        '方' => "fang",
        '导' => "dao",
        _ => return None,
    })
}

// ---------------------------------------------------------------------------
// Screen Renderers (All 3-row 27-slot or 6-row 54-slot Vanilla Chest Menus)
// ---------------------------------------------------------------------------

pub fn render_network_grid(
    kind: &GuiKind,
    snapshot: &GridSnapshot,
    search: &GridSearchEngine,
) -> GuiView {
    let GuiKind::NetworkGrid {
        page,
        sort,
        filter,
        custom_amount,
        is_new_style,
        ..
    } = kind
    else {
        return GuiView::new("§bNetwork Grid", 6);
    };

    let filtered = search.filter_and_sort(&snapshot.items, filter.as_deref(), *sort);
    let per_page = 45usize;
    let total_pages = (filtered.len().max(1) + per_page - 1) / per_page;
    let cur_page = (*page).min(total_pages.saturating_sub(1));

    let title = if *is_new_style {
        format!("§b高级网络网格 ({}/{})", cur_page + 1, total_pages)
    } else {
        format!("§b网络网格 ({}/{})", cur_page + 1, total_pages)
    };
    let mut view = GuiView::new(title, 6);

    let start = cur_page * per_page;
    for (slot_idx, entry) in filtered.iter().skip(start).take(per_page).enumerate() {
        let lore = vec![
            format!("§7数量: §f{}", format_amount(entry.amount)),
            format!("§7ID: §8{}", entry.key.custom_item_id.as_deref().unwrap_or(&entry.key.item_id)),
            "§e左键: 取出 1 个 | Shift+左键: 取出 1 组".to_string(),
            format!("§e右键: 取出自定义数量 ({})", custom_amount),
        ];
        view.set_slot(
            slot_idx,
            GuiSlotItem::icon(entry.key.item_id.clone(), entry.key.searchable_name())
                .with_count(entry.amount.clamp(1, 64) as i32)
                .with_lore(lore)
                .with_item_key(entry.key.clone())
                .with_tag(SlotTag::GridItem {
                    index: start + slot_idx,
                }),
        );
    }

    // Bottom bar (slots 45..54)
    view.set_slot(
        45,
        GuiSlotItem::icon("minecraft:arrow", "§e上一页")
            .with_lore(vec![format!("§7当前: 第 {}/{} 页", cur_page + 1, total_pages)])
            .with_tag(SlotTag::PrevPage),
    );
    view.set_slot(
        46,
        GuiSlotItem::icon(
            "minecraft:oak_sign",
            match filter {
                Some(f) if !f.is_empty() => format!("§a搜索过滤: §f{f}"),
                _ => "§a搜索过滤".to_string(),
            },
        )
        .with_lore(vec![
            "§7点击在聊天栏输入搜索词（支持拼音）".to_string(),
            "§7右键清除当前过滤".to_string(),
        ])
        .with_glint(filter.as_ref().is_some_and(|f| !f.is_empty()))
        .with_tag(SlotTag::SearchFilter),
    );
    view.set_slot(
        47,
        GuiSlotItem::icon("minecraft:hopper", format!("§b排序方式: {}", sort_label(*sort)))
            .with_lore(vec!["§7点击切换排序方式".to_string()])
            .with_tag(SlotTag::SortToggle),
    );
    view.set_slot(
        48,
        GuiSlotItem::icon(
            "minecraft:repeater",
            format!("§e自定义取出数量: {}", custom_amount),
        )
        .with_lore(vec![format!(
            "§7点击在聊天栏输入 1~{}",
            MAX_CUSTOM_GRID_AMOUNT
        )])
        .with_tag(SlotTag::CustomAmount),
    );
    view.set_slot(
        49,
        GuiSlotItem::icon("minecraft:chest", "§a一键存入匹配物品")
            .with_lore(vec![
                format!("§7网络能源: §e{}/{} J", snapshot.power_stored, snapshot.power_capacity),
                format!("§7物品种类: §f{}", filtered.len()),
            ])
            .with_tag(SlotTag::DepositAll),
    );
    view.set_slot(
        50,
        GuiSlotItem::icon("minecraft:clock", "§b刷新网格")
            .with_lore(vec!["§7重新同步网络库存".to_string()])
            .with_tag(SlotTag::Refresh),
    );
    view.set_slot(
        53,
        GuiSlotItem::icon("minecraft:arrow", "§e下一页")
            .with_lore(vec![format!("§7当前: 第 {}/{} 页", cur_page + 1, total_pages)])
            .with_tag(SlotTag::NextPage),
    );
    view.fill_row_with_pane(5, "minecraft:black_stained_glass_pane");
    view
}

/// Slot indices for the 3x3 crafting matrix inside `NetworkCraftingGrid` (columns 5..=7, rows 1..=3).
pub const CRAFTING_MATRIX_SLOTS: [usize; 9] = [14, 15, 16, 23, 24, 25, 32, 33, 34];
/// Left-side network item area inside `NetworkCraftingGrid` (columns 0..=3, rows 0..=4 => 20 slots).
pub const CRAFTING_ITEM_SLOTS: [usize; 20] = [
    0, 1, 2, 3, 9, 10, 11, 12, 18, 19, 20, 21, 27, 28, 29, 30, 36, 37, 38, 39,
];

pub fn render_crafting_grid(
    kind: &GuiKind,
    snapshot: &CraftingGridSnapshot,
    search: &GridSearchEngine,
) -> GuiView {
    let GuiKind::NetworkCraftingGrid {
        page,
        sort,
        filter,
        grid_slots,
        smart_mode,
        ..
    } = kind
    else {
        return GuiView::new("§b网络合成网格", 6);
    };

    let filtered = search.filter_and_sort(&snapshot.grid.items, filter.as_deref(), *sort);
    let per_page = CRAFTING_ITEM_SLOTS.len();
    let total_pages = (filtered.len().max(1) + per_page - 1) / per_page;
    let cur_page = (*page).min(total_pages.saturating_sub(1));

    let mut view = GuiView::new(
        format!("§b网络合成网格 ({}/{})", cur_page + 1, total_pages),
        6,
    );

    // Left 4x5 network items
    let start = cur_page * per_page;
    for (idx, &slot_pos) in CRAFTING_ITEM_SLOTS.iter().enumerate() {
        if let Some(entry) = filtered.get(start + idx) {
            view.set_slot(
                slot_pos,
                GuiSlotItem::icon(entry.key.item_id.clone(), entry.key.searchable_name())
                    .with_count(entry.amount.clamp(1, 64) as i32)
                    .with_lore(vec![
                        format!("§7数量: §f{}", format_amount(entry.amount)),
                        "§e左键: 取出 1 个 | Shift+左键: 取出 1 组".to_string(),
                    ])
                    .with_item_key(entry.key.clone())
                    .with_tag(SlotTag::GridItem { index: start + idx }),
            );
        }
    }

    // Vertical divider on column 4 (slots 4, 13, 22, 31, 40)
    for r in 0..5 {
        view.set_slot(r * 9 + 4, GuiSlotItem::filler_pane("minecraft:gray_stained_glass_pane"));
    }

    // 3x3 crafting matrix on columns 5..=7, rows 1..=3
    for (m_idx, &slot_pos) in CRAFTING_MATRIX_SLOTS.iter().enumerate() {
        if let Some(key) = &grid_slots[m_idx] {
            view.set_slot(
                slot_pos,
                GuiSlotItem::icon(key.item_id.clone(), key.searchable_name())
                    .with_lore(vec!["§7点击从合成槽移除".to_string()])
                    .with_item_key(key.clone())
                    .with_tag(SlotTag::CraftMatrix { matrix_index: m_idx }),
            );
        } else {
            view.set_slot(
                slot_pos,
                GuiSlotItem::icon("minecraft:light_gray_stained_glass_pane", "§7合成槽")
                    .with_tag(SlotTag::CraftMatrix { matrix_index: m_idx }),
            );
        }
    }

    // Output slot at slot 26 (row 2, col 8)
    if let Some(out) = &snapshot.output {
        let mut lore = vec![
            format!("§7产物数量: §a{}", out.amount),
            "§e左键合成 x1 | Shift+左键合成 x64".to_string(),
        ];
        if let Some((last_name, last_qty)) = &snapshot.last_crafted {
            lore.push(format!("§8上次合成: {} x{}", last_name, last_qty));
        }
        view.set_slot(
            26,
            GuiSlotItem::icon(out.key.item_id.clone(), out.key.searchable_name())
                .with_count(out.amount.clamp(1, 64) as i32)
                .with_lore(lore)
                .with_glint(true)
                .with_item_key(out.key.clone())
                .with_tag(SlotTag::CraftOutput),
        );
    } else {
        view.set_slot(
            26,
            GuiSlotItem::icon("minecraft:barrier", "§7无匹配配方")
                .with_tag(SlotTag::CraftOutput),
        );
    }

    // Top-right crafting controls (row 0, cols 5..=8)
    view.set_slot(
        5,
        GuiSlotItem::icon("minecraft:lime_dye", "§a合成 x1")
            .with_lore(vec!["§7从网络自动扣料并合成 1 次".to_string()])
            .with_tag(SlotTag::CraftX1),
    );
    view.set_slot(
        6,
        GuiSlotItem::icon("minecraft:emerald", "§a合成 x64")
            .with_lore(vec!["§7尽可能连续合成最多 64 次".to_string()])
            .with_tag(SlotTag::CraftX64),
    );
    view.set_slot(
        7,
        GuiSlotItem::icon("minecraft:red_dye", "§c清空合成槽")
            .with_lore(vec!["§7将 3x3 合成槽清空并归还网络".to_string()])
            .with_tag(SlotTag::ClearCraftingGrid),
    );
    view.set_slot(
        8,
        GuiSlotItem::icon(
            if *smart_mode { "minecraft:amethyst_shard" } else { "minecraft:flint" },
            format!("§d智能补料: {}", if *smart_mode { "§a开启" } else { "§c关闭" }),
        )
        .with_glint(*smart_mode)
        .with_tag(SlotTag::ToggleSmartMode),
    );

    // Bottom navigation bar (row 5)
    view.set_slot(45, GuiSlotItem::icon("minecraft:arrow", "§e上一页").with_tag(SlotTag::PrevPage));
    view.set_slot(46, GuiSlotItem::icon("minecraft:oak_sign", "§a搜索过滤").with_tag(SlotTag::SearchFilter));
    view.set_slot(47, GuiSlotItem::icon("minecraft:hopper", format!("§b排序: {}", sort_label(*sort))).with_tag(SlotTag::SortToggle));
    view.set_slot(48, GuiSlotItem::icon("minecraft:arrow", "§e下一页").with_tag(SlotTag::NextPage));
    view.set_slot(49, GuiSlotItem::icon("minecraft:chest", "§a一键存入").with_tag(SlotTag::DepositAll));
    view.set_slot(53, GuiSlotItem::icon("minecraft:clock", "§b刷新").with_tag(SlotTag::Refresh));

    view.fill_empty_with_pane("minecraft:black_stained_glass_pane");
    view
}

pub fn render_quantum_storage(snapshot: &QuantumStorageSnapshot) -> GuiView {
    let mut view = GuiView::new(format!("§6量子存储 (Tier {})", snapshot.tier), 3);

    let effective_limit = snapshot.custom_limit.unwrap_or(snapshot.limit);
    let (item_mat, item_name, amount) = match &snapshot.stored {
        Some(s) => (s.key.item_id.to_string(), s.key.searchable_name(), s.amount),
        None => ("minecraft:barrier".to_string(), "§7空".to_string(), 0),
    };

    // Center display slot (13)
    let mut center = GuiSlotItem::icon(item_mat, format!("§f{item_name}"))
        .with_count(amount.clamp(1, 64) as i32)
        .with_lore(vec![
            format!("§7当前数量: §f{} §7/ §e{}", format_amount(amount), format_amount(effective_limit)),
            format!("§7存储等级: §bTier {}", snapshot.tier),
            format!("§7锁定状态: {}", if snapshot.locked { "§a已锁定" } else { "§7未锁定" }),
            format!("§7溢出销毁: {}", if snapshot.void_excess { "§c开启" } else { "§7关闭" }),
        ]);
    if let Some(s) = &snapshot.stored {
        center = center.with_item_key(s.key.clone());
    } else {
        center = center.with_tag(SlotTag::QuantumDeposit);
    }
    view.set_slot(13, center);

    // Quick deposit (11) & quick withdraw (15)
    let deposit_lore = if snapshot.stored.is_some() {
        vec!["§7左键存入 1 组 | Shift+左键存入全部匹配".to_string()]
    } else {
        vec![
            "§7左键存入 1 组 | Shift+左键存入全部匹配".to_string(),
            "§a空存储时点击将自动绑定并存入背包首个物品".to_string(),
        ]
    };
    view.set_slot(
        11,
        GuiSlotItem::icon("minecraft:lime_concrete", "§a快捷存入")
            .with_lore(deposit_lore)
            .with_tag(SlotTag::QuantumDeposit),
    );
    view.set_slot(
        15,
        GuiSlotItem::icon("minecraft:yellow_concrete", "§e快捷取出")
            .with_lore(vec!["§7左键取出 1 个 | Shift+左键取出 1 组".to_string()])
            .with_tag(SlotTag::QuantumWithdraw),
    );

    // Bottom toggles (19: lock, 21: void, 23: custom limit, 25: refresh)
    view.set_slot(
        19,
        GuiSlotItem::icon(
            if snapshot.locked { "minecraft:tripwire_hook" } else { "minecraft:iron_bars" },
            format!("§e锁定物品: {}", if snapshot.locked { "§a开启" } else { "§c关闭" }),
        )
        .with_glint(snapshot.locked)
        .with_tag(SlotTag::QuantumLock),
    );
    view.set_slot(
        21,
        GuiSlotItem::icon(
            if snapshot.void_excess { "minecraft:lava_bucket" } else { "minecraft:bucket" },
            format!("§c溢出销毁: {}", if snapshot.void_excess { "§a开启" } else { "§c关闭" }),
        )
        .with_glint(snapshot.void_excess)
        .with_tag(SlotTag::QuantumVoid),
    );
    view.set_slot(
        23,
        GuiSlotItem::icon(
            "minecraft:anvil",
            format!("§6自定义上限: §e{}", format_amount(effective_limit)),
        )
        .with_lore(vec!["§7点击在聊天栏输入新的存储上限".to_string()])
        .with_tag(SlotTag::QuantumCustomLimit),
    );
    view.set_slot(
        25,
        GuiSlotItem::icon("minecraft:clock", "§b刷新").with_tag(SlotTag::Refresh),
    );

    view.fill_empty_with_pane("minecraft:gray_stained_glass_pane");
    view
}

pub fn render_networks_drawer(snapshot: &DrawerSnapshot, page: usize) -> GuiView {
    let per_page = 36usize;
    let total_pages = (snapshot.slots.len().max(1) + per_page - 1) / per_page;
    let cur_page = page.min(total_pages.saturating_sub(1));

    let mut view = GuiView::new(
        format!("§6网络抽屉 Tier {} ({}/{})", snapshot.tier, cur_page + 1, total_pages),
        6,
    );

    let start = cur_page * per_page;
    for i in 0..per_page {
        let idx = start + i;
        if let Some(Some(stored)) = snapshot.slots.get(idx) {
            view.set_slot(
                i,
                GuiSlotItem::icon(stored.key.item_id.clone(), stored.key.searchable_name())
                    .with_count(stored.amount.clamp(1, 64) as i32)
                    .with_lore(vec![
                        format!("§7槽位 #{idx} | 数量: §f{}/{}", format_amount(stored.amount), format_amount(snapshot.slot_capacity)),
                        "§e左键取出 1 个 | Shift+左键取出 1 组".to_string(),
                    ])
                    .with_item_key(stored.key.clone())
                    .with_tag(SlotTag::DrawerSlot { slot_index: idx }),
            );
        }
    }

    view.set_slot(45, GuiSlotItem::icon("minecraft:arrow", "§e上一页").with_tag(SlotTag::PrevPage));
    view.set_slot(
        47,
        GuiSlotItem::icon("minecraft:barrel", format!("§b抽屉等级: Tier {}", snapshot.tier))
            .with_lore(vec![
                format!("§7总槽位: §f{}", snapshot.slots.len()),
                format!("§7单槽上限: §e{}", format_amount(snapshot.slot_capacity)),
            ]),
    );
    view.set_slot(
        49,
        GuiSlotItem::icon(
            "minecraft:tripwire_hook",
            format!("§e锁定抽屉: {}", if snapshot.locked { "§a开启" } else { "§c关闭" }),
        )
        .with_glint(snapshot.locked)
        .with_tag(SlotTag::DrawerLock),
    );
    view.set_slot(
        50,
        GuiSlotItem::icon(
            "minecraft:lava_bucket",
            format!("§c溢出销毁: {}", if snapshot.void_excess { "§a开启" } else { "§c关闭" }),
        )
        .with_glint(snapshot.void_excess)
        .with_tag(SlotTag::DrawerVoid),
    );
    view.set_slot(53, GuiSlotItem::icon("minecraft:arrow", "§e下一页").with_tag(SlotTag::NextPage));
    view.fill_row_with_pane(4, "minecraft:gray_stained_glass_pane");
    view.fill_row_with_pane(5, "minecraft:black_stained_glass_pane");
    view
}

pub fn render_cell_drive(snapshot: &CellDriveSnapshot) -> GuiView {
    let title = if snapshot.is_ender {
        format!(
            "§5末影驱动器 [{}]",
            snapshot.channel_id.as_deref().unwrap_or("default")
        )
    } else {
        "§3元件驱动器".to_string()
    };
    let mut view = GuiView::new(title, 3);

    // All 10 drive bays in a 3-row chest (slots 10..=16 + 1..=3, avoiding slot 4 channel & slot 22 power)
    const BAY_SLOTS: [usize; 10] = [10, 11, 12, 13, 14, 15, 16, 1, 2, 3];
    for (idx, &slot_pos) in BAY_SLOTS.iter().enumerate() {
        match snapshot.cells.get(idx).and_then(|c| c.as_ref()) {
            Some(cell) => {
                view.set_slot(
                    slot_pos,
                    GuiSlotItem::icon(cell.material.clone(), format!("§b{}", cell.display_name))
                        .with_lore(vec![
                            format!("§7物品种类: §f{}/{}", cell.used_types, cell.max_types),
                            format!("§7存储容量: §f{}/{}", format_amount(cell.used_bytes), format_amount(cell.max_bytes)),
                            "§e左键点击浏览元件内容".to_string(),
                        ])
                        .with_tag(SlotTag::CellSlot {
                            slot_index: idx,
                            cell_uuid: Some(cell.cell_uuid.clone()),
                        }),
                );
            }
            None => {
                view.set_slot(
                    slot_pos,
                    GuiSlotItem::icon("minecraft:light_gray_stained_glass_pane", format!("§7空驱动槽 #{}", idx + 1))
                        .with_tag(SlotTag::CellSlot {
                            slot_index: idx,
                            cell_uuid: None,
                        }),
                );
            }
        }
    }

    if snapshot.is_ender {
        view.set_slot(
            4,
            GuiSlotItem::icon(
                "minecraft:ender_eye",
                format!("§5频道: {}", snapshot.channel_id.as_deref().unwrap_or("default")),
            )
            .with_lore(vec!["§7点击在聊天栏设置新的末影频道名称".to_string()])
            .with_glint(true)
            .with_tag(SlotTag::EnderChannel),
        );
    }

    view.set_slot(
        22,
        GuiSlotItem::icon("minecraft:redstone", format!("§e网络能源: {} J", snapshot.power_stored)),
    );
    view.fill_empty_with_pane("minecraft:gray_stained_glass_pane");
    view
}

pub fn render_cell_browser(
    snapshot: &CellBrowserSnapshot,
    page: usize,
    filter: Option<&str>,
    search: &GridSearchEngine,
) -> GuiView {
    let filtered = search.filter_and_sort(&snapshot.items, filter, SortOrder::AmountDesc);
    let per_page = 45usize;
    let total_pages = (filtered.len().max(1) + per_page - 1) / per_page;
    let cur_page = page.min(total_pages.saturating_sub(1));

    let mut view = GuiView::new(
        format!("§3元件浏览器: {} ({}/{})", snapshot.cell_name, cur_page + 1, total_pages),
        6,
    );

    let start = cur_page * per_page;
    for (slot_idx, entry) in filtered.iter().skip(start).take(per_page).enumerate() {
        view.set_slot(
            slot_idx,
            GuiSlotItem::icon(entry.key.item_id.clone(), entry.key.searchable_name())
                .with_count(entry.amount.clamp(1, 64) as i32)
                .with_lore(vec![format!("§7数量: §f{}", format_amount(entry.amount))])
                .with_item_key(entry.key.clone())
                .with_tag(SlotTag::GridItem { index: start + slot_idx }),
        );
    }

    view.set_slot(45, GuiSlotItem::icon("minecraft:arrow", "§e上一页").with_tag(SlotTag::PrevPage));
    view.set_slot(46, GuiSlotItem::icon("minecraft:oak_sign", "§a搜索过滤").with_tag(SlotTag::SearchFilter));
    view.set_slot(
        49,
        GuiSlotItem::icon("minecraft:paper", format!("§b{}", snapshot.cell_name)).with_lore(vec![
            format!("§7种类: {}/{}", snapshot.used_types, snapshot.max_types),
            format!("§7容量: {}/{}", format_amount(snapshot.used_bytes), format_amount(snapshot.max_bytes)),
        ]),
    );
    view.set_slot(52, GuiSlotItem::icon("minecraft:barrier", "§7返回驱动器").with_tag(SlotTag::Back));
    view.set_slot(53, GuiSlotItem::icon("minecraft:arrow", "§e下一页").with_tag(SlotTag::NextPage));
    view.fill_row_with_pane(5, "minecraft:black_stained_glass_pane");
    view
}

pub fn render_cargo_machine(snapshot: &CargoMachineSnapshot) -> GuiView {
    let m = &snapshot.machine;
    let mut view = GuiView::new(format!("§e货运配置 - {}", m.item_id), 6);

    // Row 1 controls: Facing (10), FilterMode (12), MatchOption (14), TransferDirection (16)
    view.set_slot(
        10,
        GuiSlotItem::icon("minecraft:compass", format!("§e朝向: {}", m.facing.as_str()))
            .with_lore(vec![
                format!("§7目标方块: {}", snapshot.target_block_name.as_deref().unwrap_or("无")),
                "§7点击切换朝向".to_string(),
            ])
            .with_tag(SlotTag::CargoFacing),
    );
    view.set_slot(
        12,
        GuiSlotItem::icon(
            match m.filter_mode {
                FilterMode::Whitelist => "minecraft:white_wool",
                FilterMode::Blacklist => "minecraft:black_wool",
            },
            format!(
                "§b过滤模式: {}",
                match m.filter_mode {
                    FilterMode::Whitelist => "§a白名单",
                    FilterMode::Blacklist => "§c黑名单",
                }
            ),
        )
        .with_tag(SlotTag::CargoFilterMode),
    );
    view.set_slot(
        14,
        GuiSlotItem::icon("minecraft:name_tag", format!("§b匹配模式: {}", match_option_label(m.match_option)))
            .with_lore(vec!["§7点击循环切换匹配规则".to_string()])
            .with_tag(SlotTag::CargoMatchOption),
    );
    view.set_slot(
        16,
        GuiSlotItem::icon(
            "minecraft:hopper",
            format!("§e传输方向: {}", transfer_direction_label(m.transport_mode)),
        )
        .with_lore(vec!["§7点击切换推送/抓取/双向".to_string()])
        .with_tag(SlotTag::CargoDirection),
    );

    // Template slots (row 3: slots 28..35 => up to 7 template slots)
    for i in 0..7 {
        let slot_pos = 28 + i;
        if let Some(Some(key)) = m.template_items.get(i) {
            view.set_slot(
                slot_pos,
                GuiSlotItem::icon(key.item_id.clone(), key.searchable_name())
                    .with_lore(vec![format!("§7模板槽 #{}", i + 1)])
                    .with_item_key(key.clone())
                    .with_tag(SlotTag::CargoTemplate { template_index: i }),
            );
        } else {
            view.set_slot(
                slot_pos,
                GuiSlotItem::icon("minecraft:light_gray_stained_glass_pane", format!("§7空模板槽 #{}", i + 1))
                    .with_tag(SlotTag::CargoTemplate { template_index: i }),
            );
        }
    }

    // Info row (row 5)
    view.set_slot(
        48,
        GuiSlotItem::icon("minecraft:spyglass", format!("§7最大传输距离: §e{} 格", m.max_distance))
            .with_lore(vec![
                format!("§7工作间隔: {} tick", m.tick_interval),
                format!("§7状态: {}", snapshot.status_message),
            ]),
    );
    view.set_slot(50, GuiSlotItem::icon("minecraft:clock", "§b刷新").with_tag(SlotTag::Refresh));

    view.fill_empty_with_pane("minecraft:gray_stained_glass_pane");
    view
}

pub fn render_auto_crafter(snapshot: &AutoCrafterSnapshot) -> GuiView {
    let title = if snapshot.is_advanced {
        "§a高级自动合成机"
    } else {
        "§a网络自动合成机"
    };
    let mut view = GuiView::new(title, 3);

    // Slot 11: Blueprint
    view.set_slot(
        11,
        GuiSlotItem::icon(
            "minecraft:filled_map",
            snapshot
                .blueprint_name
                .clone()
                .unwrap_or_else(|| "§7未放置蓝图".to_string()),
        )
        .with_lore(vec![
            format!("§7合成类型: {:?}", snapshot.craft_type),
            format!("§7状态: {}", snapshot.status_message),
        ]),
    );

    // Slot 15: Output preview
    if let Some(out) = &snapshot.blueprint_output {
        view.set_slot(
            15,
            GuiSlotItem::icon(out.item_id.clone(), out.searchable_name())
                .with_lore(vec!["§a蓝图产物预览".to_string()])
                .with_item_key(out.clone()),
        );
    } else {
        view.set_slot(15, GuiSlotItem::icon("minecraft:barrier", "§7无输出"));
    }

    view.set_slot(22, GuiSlotItem::icon("minecraft:clock", "§b刷新").with_tag(SlotTag::Refresh));
    view.fill_empty_with_pane("minecraft:gray_stained_glass_pane");
    view
}

pub fn render_blueprint_encoder(snapshot: &BlueprintEncoderSnapshot) -> GuiView {
    let mut view = GuiView::new("§9合成蓝图编码器", 6);

    // 3x3 recipe slots (cols 1..=3, rows 1..=3)
    let encoder_matrix = [10, 11, 12, 19, 20, 21, 28, 29, 30];
    for (idx, &slot_pos) in encoder_matrix.iter().enumerate() {
        if let Some(key) = &snapshot.recipe_slots[idx] {
            view.set_slot(
                slot_pos,
                GuiSlotItem::icon(key.item_id.clone(), key.searchable_name())
                    .with_item_key(key.clone())
                    .with_tag(SlotTag::CraftMatrix { matrix_index: idx }),
            );
        } else {
            view.set_slot(
                slot_pos,
                GuiSlotItem::icon("minecraft:light_gray_stained_glass_pane", format!("§7配方槽 #{}", idx + 1))
                    .with_tag(SlotTag::CraftMatrix { matrix_index: idx }),
            );
        }
    }

    // Encode button (23)
    view.set_slot(
        23,
        GuiSlotItem::icon(
            "minecraft:lime_dye",
            "§a写入合成蓝图",
        )
        .with_lore(vec![
            format!("§7配方类型: {:?}", snapshot.craft_type),
            format!(
                "§7空白蓝图: {}",
                if snapshot.has_blank_blueprint { "§a已就绪" } else { "§c缺少空白蓝图" }
            ),
        ])
        .with_glint(snapshot.has_blank_blueprint && snapshot.output.is_some())
        .with_tag(SlotTag::EncodeBlueprint),
    );

    // Output preview (25)
    if let Some(out) = &snapshot.output {
        view.set_slot(
            25,
            GuiSlotItem::icon(out.item_id.clone(), out.searchable_name())
                .with_item_key(out.clone()),
        );
    } else {
        view.set_slot(25, GuiSlotItem::icon("minecraft:barrier", "§7无匹配配方"));
    }

    view.fill_empty_with_pane("minecraft:gray_stained_glass_pane");
    view
}

pub fn render_assembly_drive(snapshot: &AssemblyDriveSnapshot) -> GuiView {
    let mut view = GuiView::new("§d装配驱动器", 6);

    for (idx, rec) in snapshot.recipes.iter().take(45).enumerate() {
        view.set_slot(
            idx,
            GuiSlotItem::icon(rec.output.item_id.clone(), format!("§d{}", rec.blueprint_name))
                .with_lore(vec![
                    format!("§7目标库存: §e{}", format_amount(rec.target_stock)),
                    format!("§7当前库存: §f{}", format_amount(rec.current_stock)),
                    format!("§7状态: {}", if rec.active { "§a运行中" } else { "§7待机" }),
                ])
                .with_glint(rec.active)
                .with_item_key(rec.output.clone()),
        );
    }

    view.set_slot(
        49,
        GuiSlotItem::icon("minecraft:redstone_torch", format!("§d活跃装配任务: {}", snapshot.active_tasks))
            .with_lore(vec![format!("§7网络能源: §e{} J", snapshot.power_stored)]),
    );
    view.set_slot(53, GuiSlotItem::icon("minecraft:clock", "§b刷新").with_tag(SlotTag::Refresh));
    view.fill_row_with_pane(5, "minecraft:black_stained_glass_pane");
    view
}

pub fn render_item_flow_viewer(snapshot: &ItemFlowSnapshot, page: usize) -> GuiView {
    let per_page = 45usize;
    let total_pages = (snapshot.records.len().max(1) + per_page - 1) / per_page;
    let cur_page = page.min(total_pages.saturating_sub(1));

    let mut view = GuiView::new(
        format!("§b物品流量监控 ({}/{})", cur_page + 1, total_pages),
        6,
    );

    let start = cur_page * per_page;
    for (slot_idx, rec) in snapshot.records.iter().skip(start).take(per_page).enumerate() {
        let net = rec.net_delta();
        let net_str = if net >= 0 {
            format!("§a+{}", format_amount(net))
        } else {
            format!("§c{}", format_amount(net))
        };
        view.set_slot(
            slot_idx,
            GuiSlotItem::icon(rec.key.item_id.clone(), rec.key.searchable_name())
                .with_lore(vec![
                    format!("§a输入: +{}", format_amount(rec.total_in)),
                    format!("§c输出: -{}", format_amount(rec.total_out)),
                    format!("§e净变化: {net_str}"),
                ])
                .with_item_key(rec.key.clone()),
        );
    }

    view.set_slot(45, GuiSlotItem::icon("minecraft:arrow", "§e上一页").with_tag(SlotTag::PrevPage));
    view.set_slot(49, GuiSlotItem::icon("minecraft:clock", "§b刷新流量").with_tag(SlotTag::Refresh));
    view.set_slot(53, GuiSlotItem::icon("minecraft:arrow", "§e下一页").with_tag(SlotTag::NextPage));
    view.fill_row_with_pane(5, "minecraft:black_stained_glass_pane");
    view
}

/// Returns survival crafting instructions (required workbench + command hint) for a `CraftType`.
pub fn survival_crafting_lore(craft_type: CraftType) -> Vec<String> {
    match craft_type {
        CraftType::CraftingTable => vec![
            "§7所需工作台: §f原版工作台 (Crafting Table)".to_string(),
            "§7在原版工作台中按 3x3 配方摆放材料即可合成。".to_string(),
        ],
        CraftType::EnhancedCraftingTable => vec![
            "§7所需工作台: §b增强型工作台 (Enhanced Crafting Table)".to_string(),
            "§a生存提示: 输入 §e/ntw craft §a(或 §e/networks wb§a) 打开增强型工作台".to_string(),
        ],
        CraftType::ExpansionWorkbench => vec![
            "§7所需工作台: §6网络拓展工作台 (Expansion Workbench)".to_string(),
            "§7放置并右键网络拓展工作台，按 3x3 配方合成。".to_string(),
        ],
        CraftType::QuantumWorkbench => vec![
            "§7所需工作台: §d量子工作台 (Quantum Workbench)".to_string(),
            "§7放置并右键量子工作台，按 3x3 配方合成。".to_string(),
        ],
        other => vec![
            format!("§7所需工作台: §e{other:?}"),
            "§7在对应工作台中按 3x3 配方摆放材料即可合成。".to_string(),
        ],
    }
}

pub fn render_expansion_guide(
    kind: &GuiKind,
    catalog: &GuideCatalog,
    is_op_or_creative: bool,
) -> GuiView {
    let GuiKind::ExpansionGuide {
        category_index,
        page,
        viewing_recipe_for,
    } = kind
    else {
        return GuiView::new("§6网络拓展指南", 6);
    };

    // Recipe detail view
    if let Some(target_id) = viewing_recipe_for
        && let Some(entry) = catalog.find_entry(target_id)
    {
        let mut view = GuiView::new(format!("§6配方: {}", strip_color_codes(&entry.display_name)), 6);
        let recipe_slots = [10, 11, 12, 19, 20, 21, 28, 29, 30];
        for (i, &slot_pos) in recipe_slots.iter().enumerate() {
            if let Some(ing) = &entry.recipe[i] {
                let mat = if ing.starts_with("minecraft:") {
                    ing.clone()
                } else {
                    catalog
                        .find_entry(ing)
                        .map(|e| e.icon_material.clone())
                        .unwrap_or_else(|| "minecraft:paper".to_string())
                };
                view.set_slot(
                    slot_pos,
                    GuiSlotItem::icon(mat, format!("§f{ing}"))
                        .with_lore(vec!["§7合成材料".to_string()]),
                );
            } else {
                view.set_slot(
                    slot_pos,
                    GuiSlotItem::icon("minecraft:light_gray_stained_glass_pane", " "),
                );
            }
        }

        // Craft type icon at slot 23
        let craft_lore = survival_crafting_lore(entry.craft_type);
        view.set_slot(
            23,
            GuiSlotItem::icon(
                "minecraft:crafting_table",
                format!("§e合成方式: {:?}", entry.craft_type),
            )
            .with_lore(craft_lore.clone()),
        );

        // Output item at slot 25
        let mut out_lore = entry.description.clone();
        out_lore.extend(craft_lore);
        if is_op_or_creative {
            out_lore.push("§eShift+左键点击直接获取该物品（OP/创造）".to_string());
        }
        view.set_slot(
            25,
            GuiSlotItem::icon(entry.icon_material.clone(), entry.display_name.clone())
                .with_lore(out_lore)
                .with_glint(true)
                .with_tag(SlotTag::GuideEntry {
                    item_id: entry.item_id.clone(),
                }),
        );

        view.set_slot(45, GuiSlotItem::icon("minecraft:arrow", "§7返回分类列表").with_tag(SlotTag::Back));
        view.set_slot(53, GuiSlotItem::icon("minecraft:barrier", "§c关闭指南").with_tag(SlotTag::Close));
        view.fill_empty_with_pane("minecraft:gray_stained_glass_pane");
        return view;
    }

    // Category & items view
    let cat_idx = (*category_index).min(catalog.categories.len().saturating_sub(1));
    let mut view = GuiView::new("§6网络拓展指南 (NetworksExpansion)", 6);

    // Row 0: category tabs (slots 0..9)
    for (idx, cat) in catalog.categories.iter().take(9).enumerate() {
        view.set_slot(
            idx,
            GuiSlotItem::icon(cat.icon_material.clone(), cat.display_name.clone())
                .with_lore(vec![format!("§7包含 {} 项物品", cat.entries.len())])
                .with_glint(idx == cat_idx)
                .with_tag(SlotTag::GuideCategory {
                    category_index: idx,
                }),
        );
    }

    // Rows 1..4 (slots 9..45 => 36 items per page)
    if let Some(cat) = catalog.categories.get(cat_idx) {
        let per_page = 36usize;
        let total_pages = (cat.entries.len().max(1) + per_page - 1) / per_page;
        let cur_page = (*page).min(total_pages.saturating_sub(1));
        let start = cur_page * per_page;
        for (i, entry) in cat.entries.iter().skip(start).take(per_page).enumerate() {
            let mut lore = entry.description.clone();
            lore.extend(survival_crafting_lore(entry.craft_type));
            lore.push("§7左键点击查看 3x3 合成配方".to_string());
            if is_op_or_creative {
                lore.push("§eShift+左键点击获取该物品（OP/创造）".to_string());
            }
            view.set_slot(
                9 + i,
                GuiSlotItem::icon(entry.icon_material.clone(), entry.display_name.clone())
                    .with_lore(lore)
                    .with_tag(SlotTag::GuideEntry {
                        item_id: entry.item_id.clone(),
                    }),
            );
        }
    }

    view.set_slot(45, GuiSlotItem::icon("minecraft:arrow", "§e上一页").with_tag(SlotTag::PrevPage));
    view.set_slot(49, GuiSlotItem::icon("minecraft:book", "§6NetworksExpansion 指南书"));
    view.set_slot(52, GuiSlotItem::icon("minecraft:barrier", "§c关闭").with_tag(SlotTag::Close));
    view.set_slot(53, GuiSlotItem::icon("minecraft:arrow", "§e下一页").with_tag(SlotTag::NextPage));
    view.fill_row_with_pane(5, "minecraft:black_stained_glass_pane");
    view
}

// ---------------------------------------------------------------------------
// GuiSessionManager, Click Dispatch & Chat Input State
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClickType {
    Left,
    Right,
    ShiftLeft,
    ShiftRight,
    Middle,
    Drop,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PendingChatInput {
    GridSearch {
        return_gui: GuiKind,
    },
    CustomAmount {
        return_gui: GuiKind,
        max_amount: i64,
    },
    ChannelName {
        coord: BlockCoord,
        return_gui: GuiKind,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GuiAction {
    WithdrawItem {
        controller: BlockCoord,
        key: ItemKey,
        amount: i64,
        match_option: MatchOption,
    },
    DepositAll {
        controller: BlockCoord,
    },
    CraftItem {
        controller: BlockCoord,
        grid_slots: [Option<ItemKey>; 9],
        times: i32,
    },
    ClearCraftingGrid,
    ToggleQuantumLock {
        coord: BlockCoord,
    },
    ToggleQuantumVoid {
        coord: BlockCoord,
    },
    QuantumDeposit {
        coord: BlockCoord,
        amount: i64,
    },
    QuantumWithdraw {
        coord: BlockCoord,
        amount: i64,
    },
    ToggleDrawerLock {
        coord: BlockCoord,
    },
    ToggleDrawerVoid {
        coord: BlockCoord,
    },
    DrawerWithdraw {
        coord: BlockCoord,
        slot_index: usize,
        amount: i64,
    },
    OpenCellBrowser {
        cell_uuid: String,
    },
    CellWithdraw {
        cell_uuid: String,
        key: ItemKey,
        amount: i64,
    },
    CycleCargoFacing {
        coord: BlockCoord,
    },
    ToggleCargoFilterMode {
        coord: BlockCoord,
    },
    CycleCargoMatchOption {
        coord: BlockCoord,
    },
    CycleCargoDirection {
        coord: BlockCoord,
    },
    EncodeBlueprint {
        coord: BlockCoord,
    },
    PromptChatInput {
        input: PendingChatInput,
        prompt_key: &'static str,
    },
    GiveGuideItem {
        item_id: String,
        amount: i32,
    },
    RefreshView,
    CloseMenu,
    NoOp,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChatInputResult {
    UpdatedFilter {
        gui: GuiKind,
        filter: Option<String>,
        i18n_key: &'static str,
    },
    UpdatedCustomAmount {
        gui: GuiKind,
        amount: i64,
        i18n_key: &'static str,
    },
    UpdatedChannelName {
        coord: BlockCoord,
        gui: GuiKind,
        channel: String,
        i18n_key: &'static str,
    },
    InvalidInput {
        gui: GuiKind,
        i18n_key: &'static str,
    },
}

#[derive(Clone, Debug)]
pub struct GuiSession {
    pub player_uuid: u128,
    pub kind: GuiKind,
    pub last_view: Option<GuiView>,
    pub window: Option<i32>,
}

/// Tracks open NetworksExpansion virtual chest sessions and pending chat-input prompts per player.
#[derive(Default, Debug)]
pub struct GuiSessionManager {
    sessions: HashMap<u128, GuiSession>,
    pending_inputs: HashMap<u128, PendingChatInput>,
}

impl GuiSessionManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn open_session(&mut self, player_uuid: u128, kind: GuiKind) {
        self.pending_inputs.remove(&player_uuid);
        self.sessions.insert(
            player_uuid,
            GuiSession {
                player_uuid,
                kind,
                last_view: None,
                window: None,
            },
        );
    }

    pub fn set_session_window(&mut self, player_uuid: u128, window: i32) {
        if let Some(session) = self.sessions.get_mut(&player_uuid) {
            session.window = Some(window);
        }
    }

    pub fn session_window(&self, player_uuid: u128) -> Option<i32> {
        self.sessions.get(&player_uuid).and_then(|s| s.window)
    }

    pub fn close_session_if_window(&mut self, player_uuid: u128, window: i32) -> Option<GuiSession> {
        if self.sessions.get(&player_uuid).and_then(|s| s.window) == Some(window) {
            self.sessions.remove(&player_uuid)
        } else {
            None
        }
    }

    pub fn set_rendered_view(&mut self, player_uuid: u128, view: GuiView) {
        if let Some(session) = self.sessions.get_mut(&player_uuid) {
            session.last_view = Some(view);
        }
    }

    pub fn get_session(&self, player_uuid: u128) -> Option<&GuiSession> {
        self.sessions.get(&player_uuid)
    }

    pub fn get_session_mut(&mut self, player_uuid: u128) -> Option<&mut GuiSession> {
        self.sessions.get_mut(&player_uuid)
    }

    pub fn close_session(&mut self, player_uuid: u128) -> Option<GuiSession> {
        self.sessions.remove(&player_uuid)
    }

    pub fn active_session_count(&self) -> usize {
        self.sessions.len()
    }

    pub fn clear_pending_input(&mut self, player_uuid: u128) {
        self.pending_inputs.remove(&player_uuid);
    }

    pub fn has_pending_input(&self, player_uuid: u128) -> bool {
        self.pending_inputs.contains_key(&player_uuid)
    }

    pub fn has_pending_chat_input(&self, player_uuid: u128) -> bool {
        self.pending_inputs.contains_key(&player_uuid)
    }

    pub fn peek_pending_chat_input(&self, player_uuid: u128) -> Option<&PendingChatInput> {
        self.pending_inputs.get(&player_uuid)
    }

    /// Dispatches a player's click on `slot` in their currently open GUI session.
    pub fn handle_click(
        &mut self,
        player_uuid: u128,
        slot: usize,
        click: ClickType,
        is_op_or_creative: bool,
    ) -> GuiAction {
        let Some(session) = self.sessions.get_mut(&player_uuid) else {
            return GuiAction::NoOp;
        };

        let clicked_item = session
            .last_view
            .as_ref()
            .and_then(|v| v.slots.get(slot))
            .and_then(|s| s.as_ref())
            .cloned();

        let Some(item) = clicked_item else {
            return GuiAction::NoOp;
        };
        let Some(tag) = item.tag.clone() else {
            return GuiAction::NoOp;
        };

        match tag {
            SlotTag::PrevPage => {
                match &mut session.kind {
                    GuiKind::NetworkGrid { page, .. }
                    | GuiKind::NetworkCraftingGrid { page, .. }
                    | GuiKind::NetworksDrawer { page, .. }
                    | GuiKind::CellBrowser { page, .. }
                    | GuiKind::ItemFlowViewer { page, .. }
                    | GuiKind::ExpansionGuide { page, .. } => {
                        *page = page.saturating_sub(1);
                    }
                    _ => {}
                }
                GuiAction::RefreshView
            }
            SlotTag::NextPage => {
                match &mut session.kind {
                    GuiKind::NetworkGrid { page, .. }
                    | GuiKind::NetworkCraftingGrid { page, .. }
                    | GuiKind::NetworksDrawer { page, .. }
                    | GuiKind::CellBrowser { page, .. }
                    | GuiKind::ItemFlowViewer { page, .. }
                    | GuiKind::ExpansionGuide { page, .. } => {
                        *page = page.saturating_add(1);
                    }
                    _ => {}
                }
                GuiAction::RefreshView
            }
            SlotTag::SortToggle => {
                match &mut session.kind {
                    GuiKind::NetworkGrid { sort, page, .. }
                    | GuiKind::NetworkCraftingGrid { sort, page, .. } => {
                        *sort = sort.cycle();
                        *page = 0;
                    }
                    _ => {}
                }
                GuiAction::RefreshView
            }
            SlotTag::SearchFilter => {
                if click == ClickType::Right {
                    match &mut session.kind {
                        GuiKind::NetworkGrid { filter, page, .. }
                        | GuiKind::NetworkCraftingGrid { filter, page, .. }
                        | GuiKind::CellBrowser { filter, page, .. } => {
                            *filter = None;
                            *page = 0;
                        }
                        _ => {}
                    }
                    return GuiAction::RefreshView;
                }
                let pending = PendingChatInput::GridSearch {
                    return_gui: session.kind.clone(),
                };
                self.pending_inputs.insert(player_uuid, pending.clone());
                GuiAction::PromptChatInput {
                    input: pending,
                    prompt_key: "networks.gui.search_prompt",
                }
            }
            SlotTag::CustomAmount => {
                let pending = PendingChatInput::CustomAmount {
                    return_gui: session.kind.clone(),
                    max_amount: i64::from(MAX_CUSTOM_GRID_AMOUNT),
                };
                self.pending_inputs.insert(player_uuid, pending.clone());
                GuiAction::PromptChatInput {
                    input: pending,
                    prompt_key: "networks.gui.custom_amount_prompt",
                }
            }
            SlotTag::DepositAll => match &session.kind {
                GuiKind::NetworkGrid { controller, .. }
                | GuiKind::NetworkCraftingGrid { controller, .. } => GuiAction::DepositAll {
                    controller: controller.clone(),
                },
                _ => GuiAction::NoOp,
            },
            SlotTag::Refresh => GuiAction::RefreshView,
            SlotTag::Close => {
                self.sessions.remove(&player_uuid);
                GuiAction::CloseMenu
            }
            SlotTag::Back => {
                match &mut session.kind {
                    GuiKind::ExpansionGuide {
                        viewing_recipe_for, ..
                    } => {
                        *viewing_recipe_for = None;
                        return GuiAction::RefreshView;
                    }
                    GuiKind::CellBrowser { drive_coord, .. } => {
                        if let Some(coord) = *drive_coord {
                            session.kind = GuiKind::CellDrive { coord };
                            return GuiAction::RefreshView;
                        }
                        return GuiAction::CloseMenu;
                    }
                    _ => return GuiAction::CloseMenu,
                }
            }
            SlotTag::GridItem { .. } => {
                let Some(key) = item.item_key else {
                    return GuiAction::NoOp;
                };
                match &session.kind {
                    GuiKind::NetworkGrid {
                        controller,
                        custom_amount,
                        ..
                    } => {
                        let amount = match click {
                            ClickType::Left => 1,
                            ClickType::ShiftLeft => i64::from(key.max_stack_size()),
                            ClickType::Right => i64::from((*custom_amount).max(1)),
                            ClickType::ShiftRight => i64::from(key.max_stack_size()) * 4,
                            _ => 1,
                        };
                        GuiAction::WithdrawItem {
                            controller: controller.clone(),
                            key,
                            amount,
                            match_option: MatchOption::Exact,
                        }
                    }
                    GuiKind::NetworkCraftingGrid { controller, .. } => {
                        let amount = match click {
                            ClickType::ShiftLeft => i64::from(key.max_stack_size()),
                            _ => 1,
                        };
                        GuiAction::WithdrawItem {
                            controller: controller.clone(),
                            key,
                            amount,
                            match_option: MatchOption::Exact,
                        }
                    }
                    GuiKind::CellBrowser { cell_uuid, .. } => {
                        let amount = match click {
                            ClickType::ShiftLeft => i64::from(key.max_stack_size()),
                            ClickType::Right => 16,
                            ClickType::ShiftRight => i64::from(key.max_stack_size()) * 4,
                            _ => 1,
                        };
                        GuiAction::CellWithdraw {
                            cell_uuid: cell_uuid.clone(),
                            key,
                            amount,
                        }
                    }
                    _ => GuiAction::NoOp,
                }
            }
            SlotTag::CraftMatrix { matrix_index } => {
                if let GuiKind::NetworkCraftingGrid { grid_slots, .. } = &mut session.kind
                    && matrix_index < 9
                {
                    grid_slots[matrix_index] = None;
                    return GuiAction::RefreshView;
                }
                GuiAction::NoOp
            }
            SlotTag::CraftOutput => {
                if let GuiKind::NetworkCraftingGrid {
                    controller,
                    grid_slots,
                    ..
                } = &session.kind
                {
                    let times = if click == ClickType::ShiftLeft { 64 } else { 1 };
                    return GuiAction::CraftItem {
                        controller: controller.clone(),
                        grid_slots: grid_slots.clone(),
                        times,
                    };
                }
                GuiAction::NoOp
            }
            SlotTag::CraftX1 => {
                if let GuiKind::NetworkCraftingGrid {
                    controller,
                    grid_slots,
                    ..
                } = &session.kind
                {
                    return GuiAction::CraftItem {
                        controller: controller.clone(),
                        grid_slots: grid_slots.clone(),
                        times: 1,
                    };
                }
                GuiAction::NoOp
            }
            SlotTag::CraftX64 => {
                if let GuiKind::NetworkCraftingGrid {
                    controller,
                    grid_slots,
                    ..
                } = &session.kind
                {
                    return GuiAction::CraftItem {
                        controller: controller.clone(),
                        grid_slots: grid_slots.clone(),
                        times: 64,
                    };
                }
                GuiAction::NoOp
            }
            SlotTag::ClearCraftingGrid => {
                if let GuiKind::NetworkCraftingGrid { grid_slots, .. } = &mut session.kind {
                    *grid_slots = Default::default();
                    return GuiAction::ClearCraftingGrid;
                }
                GuiAction::NoOp
            }
            SlotTag::ToggleSmartMode => {
                if let GuiKind::NetworkCraftingGrid { smart_mode, .. } = &mut session.kind {
                    *smart_mode = !*smart_mode;
                    return GuiAction::RefreshView;
                }
                GuiAction::NoOp
            }
            SlotTag::QuantumLock => {
                if let GuiKind::QuantumStorage { coord } = &session.kind {
                    return GuiAction::ToggleQuantumLock {
                        coord: coord.clone(),
                    };
                }
                GuiAction::NoOp
            }
            SlotTag::QuantumVoid => {
                if let GuiKind::QuantumStorage { coord } = &session.kind {
                    return GuiAction::ToggleQuantumVoid {
                        coord: coord.clone(),
                    };
                }
                GuiAction::NoOp
            }
            SlotTag::QuantumCustomLimit => {
                let pending = PendingChatInput::CustomAmount {
                    return_gui: session.kind.clone(),
                    max_amount: MAX_QUANTUM_CUSTOM_LIMIT,
                };
                self.pending_inputs.insert(player_uuid, pending.clone());
                GuiAction::PromptChatInput {
                    input: pending,
                    prompt_key: "networks.gui.custom_amount_prompt",
                }
            }
            SlotTag::QuantumDeposit => {
                if let GuiKind::QuantumStorage { coord } = &session.kind {
                    let amount = if click == ClickType::ShiftLeft { i64::MAX } else { 64 };
                    return GuiAction::QuantumDeposit {
                        coord: coord.clone(),
                        amount,
                    };
                }
                GuiAction::NoOp
            }
            SlotTag::QuantumWithdraw => {
                if let GuiKind::QuantumStorage { coord } = &session.kind {
                    let amount = if click == ClickType::ShiftLeft { 64 } else { 1 };
                    return GuiAction::QuantumWithdraw {
                        coord: coord.clone(),
                        amount,
                    };
                }
                GuiAction::NoOp
            }
            SlotTag::DrawerSlot { slot_index } => {
                if let GuiKind::NetworksDrawer { coord, .. } = &session.kind {
                    let amount = if click == ClickType::ShiftLeft { 64 } else { 1 };
                    return GuiAction::DrawerWithdraw {
                        coord: coord.clone(),
                        slot_index,
                        amount,
                    };
                }
                GuiAction::NoOp
            }
            SlotTag::DrawerLock => {
                if let GuiKind::NetworksDrawer { coord, .. } = &session.kind {
                    return GuiAction::ToggleDrawerLock {
                        coord: coord.clone(),
                    };
                }
                GuiAction::NoOp
            }
            SlotTag::DrawerVoid => {
                if let GuiKind::NetworksDrawer { coord, .. } = &session.kind {
                    return GuiAction::ToggleDrawerVoid {
                        coord: coord.clone(),
                    };
                }
                GuiAction::NoOp
            }
            SlotTag::CellSlot {
                cell_uuid: Some(uuid),
                ..
            } => {
                let drive_coord = match &session.kind {
                    GuiKind::CellDrive { coord } | GuiKind::EnderDrive { coord } => Some(*coord),
                    _ => None,
                };
                session.kind = GuiKind::CellBrowser {
                    cell_uuid: uuid.clone(),
                    drive_coord,
                    page: 0,
                    filter: None,
                };
                GuiAction::OpenCellBrowser { cell_uuid: uuid }
            }
            SlotTag::CellSlot {
                cell_uuid: None, ..
            } => GuiAction::NoOp,
            SlotTag::EnderChannel => {
                if let GuiKind::EnderDrive { coord } = &session.kind {
                    let pending = PendingChatInput::ChannelName {
                        coord: coord.clone(),
                        return_gui: session.kind.clone(),
                    };
                    self.pending_inputs.insert(player_uuid, pending.clone());
                    return GuiAction::PromptChatInput {
                        input: pending,
                        prompt_key: "networks.gui.channel_prompt",
                    };
                }
                GuiAction::NoOp
            }
            SlotTag::CargoFacing => {
                if let GuiKind::CargoMachine { coord } = &session.kind {
                    return GuiAction::CycleCargoFacing {
                        coord: coord.clone(),
                    };
                }
                GuiAction::NoOp
            }
            SlotTag::CargoFilterMode => {
                if let GuiKind::CargoMachine { coord } = &session.kind {
                    return GuiAction::ToggleCargoFilterMode {
                        coord: coord.clone(),
                    };
                }
                GuiAction::NoOp
            }
            SlotTag::CargoMatchOption => {
                if let GuiKind::CargoMachine { coord } = &session.kind {
                    return GuiAction::CycleCargoMatchOption {
                        coord: coord.clone(),
                    };
                }
                GuiAction::NoOp
            }
            SlotTag::CargoDirection => {
                if let GuiKind::CargoMachine { coord } = &session.kind {
                    return GuiAction::CycleCargoDirection {
                        coord: coord.clone(),
                    };
                }
                GuiAction::NoOp
            }
            SlotTag::CargoTemplate { .. } => GuiAction::RefreshView,
            SlotTag::EncodeBlueprint => {
                if let GuiKind::BlueprintEncoder { coord } = &session.kind {
                    return GuiAction::EncodeBlueprint {
                        coord: coord.clone(),
                    };
                }
                GuiAction::NoOp
            }
            SlotTag::GuideCategory { category_index } => {
                if let GuiKind::ExpansionGuide {
                    category_index: cur,
                    page,
                    viewing_recipe_for,
                } = &mut session.kind
                {
                    *cur = category_index;
                    *page = 0;
                    *viewing_recipe_for = None;
                    return GuiAction::RefreshView;
                }
                GuiAction::NoOp
            }
            SlotTag::GuideEntry { item_id } => {
                if is_op_or_creative && click == ClickType::ShiftLeft {
                    return GuiAction::GiveGuideItem {
                        item_id,
                        amount: 1,
                    };
                }
                if let GuiKind::ExpansionGuide {
                    viewing_recipe_for, ..
                } = &mut session.kind
                {
                    *viewing_recipe_for = Some(item_id);
                    return GuiAction::RefreshView;
                }
                GuiAction::NoOp
            }
        }
    }

    /// Consumes a chat message from a player who has a `PendingChatInput` prompt active.
    pub fn handle_chat_input(&mut self, player_uuid: u128, raw_text: &str) -> Option<ChatInputResult> {
        let pending = self.pending_inputs.remove(&player_uuid)?;
        let trimmed = raw_text.trim();

        match pending {
            PendingChatInput::GridSearch { mut return_gui } => {
                let new_filter = if trimmed.is_empty()
                    || trimmed.eq_ignore_ascii_case("clear")
                    || trimmed == "清除"
                {
                    None
                } else {
                    Some(trimmed.to_string())
                };
                match &mut return_gui {
                    GuiKind::NetworkGrid { filter, page, .. }
                    | GuiKind::NetworkCraftingGrid { filter, page, .. }
                    | GuiKind::CellBrowser { filter, page, .. } => {
                        *filter = new_filter.clone();
                        *page = 0;
                    }
                    _ => {}
                }
                self.open_session(player_uuid, return_gui.clone());
                let key = if new_filter.is_some() {
                    "networks.gui.filter_updated"
                } else {
                    "networks.gui.filter_cleared"
                };
                Some(ChatInputResult::UpdatedFilter {
                    gui: return_gui,
                    filter: new_filter,
                    i18n_key: key,
                })
            }
            PendingChatInput::CustomAmount {
                mut return_gui,
                max_amount,
            } => {
                let Ok(val) = trimmed.parse::<i64>() else {
                    self.open_session(player_uuid, return_gui.clone());
                    return Some(ChatInputResult::InvalidInput {
                        gui: return_gui,
                        i18n_key: "networks.error.invalid_amount",
                    });
                };
                if val < 1 || val > max_amount {
                    self.open_session(player_uuid, return_gui.clone());
                    return Some(ChatInputResult::InvalidInput {
                        gui: return_gui,
                        i18n_key: "networks.error.invalid_amount",
                    });
                }
                if let GuiKind::NetworkGrid { custom_amount, .. } = &mut return_gui {
                    *custom_amount = val.min(i64::from(MAX_CUSTOM_GRID_AMOUNT)) as i32;
                }
                self.open_session(player_uuid, return_gui.clone());
                Some(ChatInputResult::UpdatedCustomAmount {
                    gui: return_gui,
                    amount: val,
                    i18n_key: "networks.gui.amount_updated",
                })
            }
            PendingChatInput::ChannelName { coord, return_gui } => {
                if trimmed.is_empty() {
                    self.open_session(player_uuid, return_gui.clone());
                    return Some(ChatInputResult::InvalidInput {
                        gui: return_gui,
                        i18n_key: "networks.error.empty_channel",
                    });
                }
                self.open_session(player_uuid, return_gui.clone());
                Some(ChatInputResult::UpdatedChannelName {
                    coord,
                    gui: return_gui,
                    channel: trimmed.to_string(),
                    i18n_key: "networks.gui.channel_updated",
                })
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Formatting helpers
// ---------------------------------------------------------------------------

pub fn format_amount(n: i64) -> String {
    let abs = n.unsigned_abs();
    let sign = if n < 0 { "-" } else { "" };
    if abs >= 1_000_000_000 {
        format!("{sign}{:.2}B", abs as f64 / 1_000_000_000.0)
    } else if abs >= 1_000_000 {
        format!("{sign}{:.2}M", abs as f64 / 1_000_000.0)
    } else if abs >= 10_000 {
        format!("{sign}{:.1}K", abs as f64 / 1_000.0)
    } else {
        format!("{n}")
    }
}

fn sort_label(sort: SortOrder) -> &'static str {
    match sort {
        SortOrder::AmountDesc => "数量降序",
        SortOrder::AmountAsc => "数量升序",
        SortOrder::Alphabetical => "名称排序",
        SortOrder::ItemId => "物品ID",
    }
}

fn match_option_label(opt: MatchOption) -> &'static str {
    match opt {
        MatchOption::Exact => "完全匹配",
        MatchOption::MaterialOnly => "仅材质",
        MatchOption::CustomIdOrMaterial => "自定义ID/材质",
        MatchOption::IgnoreLore => "忽略Lore",
    }
}

fn transfer_direction_label(dir: TransferDirection) -> &'static str {
    match dir {
        TransferDirection::Push => "仅推送",
        TransferDirection::Grab => "仅抓取",
        TransferDirection::Both => "双向传输",
    }
}

#[allow(dead_code)]
fn access_mode_label(mode: AccessMode) -> &'static str {
    match mode {
        AccessMode::ReadWrite => "读写",
        AccessMode::InputOnly => "仅输入",
        AccessMode::OutputOnly => "仅输出",
        AccessMode::Locked => "锁定",
    }
}

#[allow(dead_code)]
fn facing_label(f: Facing) -> &'static str {
    f.as_str()
}

// ---------------------------------------------------------------------------
// Unit Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::types::NodeType;

    fn sample_coord() -> BlockCoord {
        BlockCoord::new("minecraft:overworld", 10, 64, -20)
    }

    #[test]
    fn grid_search_substring_and_chinese_pinyin() {
        let engine = GridSearchEngine::new(true);
        let diamond = ItemKey::custom("minecraft:diamond", "VANILLA_DIAMOND", Some("§b钻石".to_string()));
        let quantum = ItemKey::custom(
            "minecraft:white_terracotta",
            "NTW_QUANTUM_STORAGE_1",
            Some("§6量子存储 I".to_string()),
        );
        let controller = ItemKey::custom(
            "minecraft:beacon",
            "NTW_CONTROLLER",
            Some("§b网络控制器".to_string()),
        );

        // Substring on item_id / custom_item_id / Chinese display name
        assert!(engine.matches(&diamond, "diamond"));
        assert!(engine.matches(&diamond, "钻石"));
        assert!(engine.matches(&quantum, "quantum"));

        // Full pinyin & initials matching
        assert!(engine.matches(&diamond, "zuanshi"));
        assert!(engine.matches(&diamond, "zs"));
        assert!(engine.matches(&quantum, "liangzicunchu"));
        assert!(engine.matches(&quantum, "lzcc"));
        assert!(engine.matches(&controller, "wlkzq"));
        assert!(engine.matches(&controller, "wangluokongzhiqi"));

        // Disabled pinyin should not match pinyin strings
        let no_py = GridSearchEngine::new(false);
        assert!(!no_py.matches(&diamond, "zuanshi"));
        assert!(no_py.matches(&diamond, "钻石"));
    }

    #[test]
    fn render_all_screens_are_valid_vanilla_27_or_54_slots() {
        let coord = sample_coord();
        let search = GridSearchEngine::default();
        let items = vec![
            StoredItemStack::new(ItemKey::vanilla("minecraft:diamond"), 128),
            StoredItemStack::new(ItemKey::vanilla("minecraft:iron_ingot"), 512),
        ];

        let grid_kind = GuiKind::NetworkGrid {
            controller: coord.clone(),
            page: 0,
            sort: SortOrder::AmountDesc,
            filter: None,
            custom_amount: 64,
            is_new_style: true,
        };
        let grid_view = render_network_grid(
            &grid_kind,
            &GridSnapshot {
                items: items.clone(),
                power_stored: 5000,
                power_capacity: 10000,
            },
            &search,
        );
        assert_eq!(grid_view.rows, 6);
        assert_eq!(grid_view.slot_count(), 54);
        assert_eq!(
            grid_view.slots[0].as_ref().unwrap().material,
            "minecraft:iron_ingot"
        );

        let craft_kind = GuiKind::NetworkCraftingGrid {
            controller: coord.clone(),
            page: 0,
            sort: SortOrder::AmountDesc,
            filter: None,
            grid_slots: Default::default(),
            smart_mode: true,
        };
        let craft_view = render_crafting_grid(
            &craft_kind,
            &CraftingGridSnapshot {
                grid: GridSnapshot {
                    items: items.clone(),
                    power_stored: 1000,
                    power_capacity: 5000,
                },
                output: Some(StoredItemStack::new(ItemKey::vanilla("minecraft:diamond_block"), 1)),
                last_crafted: None,
            },
            &search,
        );
        assert_eq!(craft_view.rows, 6);
        assert_eq!(craft_view.slot_count(), 54);
        assert_eq!(craft_view.slots[26].as_ref().unwrap().material, "minecraft:diamond_block");

        let quantum_view = render_quantum_storage(&QuantumStorageSnapshot {
            coord: coord.clone(),
            tier: 5,
            stored: Some(items[0].clone()),
            limit: 1_000_000,
            custom_limit: None,
            locked: true,
            void_excess: false,
        });
        assert_eq!(quantum_view.rows, 3);
        assert_eq!(quantum_view.slot_count(), 27);

        let drawer_view = render_networks_drawer(
            &DrawerSnapshot {
                coord: coord.clone(),
                tier: 3,
                slots: vec![Some(items[0].clone()), None],
                slot_capacity: 65536,
                locked: false,
                void_excess: true,
            },
            0,
        );
        assert_eq!(drawer_view.rows, 6);
        assert_eq!(drawer_view.slot_count(), 54);

        let drive_view = render_cell_drive(&CellDriveSnapshot {
            coord: coord.clone(),
            cells: vec![Some(CellSlotSummary {
                cell_uuid: "cell-1".to_string(),
                display_name: "64k 存储元件".to_string(),
                material: "minecraft:quartz".to_string(),
                used_types: 12,
                max_types: 64,
                used_bytes: 1024,
                max_bytes: 65536,
            })],
            power_stored: 2000,
            is_ender: true,
            channel_id: Some("main".to_string()),
        });
        assert_eq!(drive_view.rows, 3);
        assert_eq!(drive_view.slot_count(), 27);

        let cargo_view = render_cargo_machine(&CargoMachineSnapshot {
            machine: NetworkMachineData::new(coord.clone(), "NTW_PUSHER", NodeType::Pusher),
            target_block_name: Some("minecraft:chest".to_string()),
            status_message: "工作中".to_string(),
        });
        assert_eq!(cargo_view.rows, 6);
        assert_eq!(cargo_view.slot_count(), 54);

        let guide_view = render_expansion_guide(
            &GuiKind::ExpansionGuide {
                category_index: 0,
                page: 0,
                viewing_recipe_for: Some("NTW_CONTROLLER".to_string()),
            },
            &GuideCatalog::default(),
            true,
        );
        assert_eq!(guide_view.rows, 6);
        assert_eq!(guide_view.slot_count(), 54);
    }

    #[test]
    fn session_manager_click_dispatch_and_chat_input_flow() {
        let mut mgr = GuiSessionManager::new();
        let player = 0xCAFE_BABEu128;
        let coord = sample_coord();
        let search = GridSearchEngine::default();

        let kind = GuiKind::NetworkGrid {
            controller: coord.clone(),
            page: 0,
            sort: SortOrder::AmountDesc,
            filter: None,
            custom_amount: 32,
            is_new_style: true,
        };
        let view = render_network_grid(
            &kind,
            &GridSnapshot {
                items: vec![StoredItemStack::new(ItemKey::vanilla("minecraft:diamond"), 100)],
                power_stored: 500,
                power_capacity: 1000,
            },
            &search,
        );
        mgr.open_session(player, kind);
        mgr.set_rendered_view(player, view);

        // Click item slot 0 with Right click => withdraw custom_amount (32)
        let action = mgr.handle_click(player, 0, ClickType::Right, false);
        assert!(matches!(
            action,
            GuiAction::WithdrawItem { amount: 32, .. }
        ));

        // Click sort toggle (slot 47)
        let sort_action = mgr.handle_click(player, 47, ClickType::Left, false);
        assert_eq!(sort_action, GuiAction::RefreshView);
        if let GuiKind::NetworkGrid { sort, .. } = &mgr.get_session(player).unwrap().kind {
            assert_eq!(*sort, SortOrder::AmountAsc);
        } else {
            panic!("expected NetworkGrid");
        }

        // Click search filter (slot 46) => triggers PendingChatInput::GridSearch
        let filter_action = mgr.handle_click(player, 46, ClickType::Left, false);
        assert!(matches!(filter_action, GuiAction::PromptChatInput { .. }));
        assert!(mgr.has_pending_input(player));

        // Player types "zs" in chat
        let res = mgr.handle_chat_input(player, "zs").unwrap();
        assert!(matches!(
            res,
            ChatInputResult::UpdatedFilter {
                filter: Some(ref s),
                ..
            } if s == "zs"
        ));
        assert!(!mgr.has_pending_input(player));

        // Guide book OP Shift+Left click gives item
        let guide = GuiKind::ExpansionGuide {
            category_index: 0,
            page: 0,
            viewing_recipe_for: None,
        };
        let guide_view = render_expansion_guide(&guide, &GuideCatalog::default(), true);
        mgr.open_session(player, guide);
        mgr.set_rendered_view(player, guide_view);
        let give_action = mgr.handle_click(player, 9, ClickType::ShiftLeft, true);
        assert_eq!(
            give_action,
            GuiAction::GiveGuideItem {
                item_id: "NTW_CONTROLLER".to_string(),
                amount: 1
            }
        );
    }

    #[test]
    fn pending_chat_input_helpers_and_guide_survival_crafting_lore() {
        let mut mgr = GuiSessionManager::new();
        let player = 0xDEAD_BEEFu128;
        let coord = sample_coord();
        let search = GridSearchEngine::default();

        assert!(!mgr.has_pending_chat_input(player));
        assert!(mgr.peek_pending_chat_input(player).is_none());

        let kind = GuiKind::NetworkGrid {
            controller: coord,
            page: 0,
            sort: SortOrder::AmountDesc,
            filter: None,
            custom_amount: 16,
            is_new_style: true,
        };
        let view = render_network_grid(&kind, &GridSnapshot::default(), &search);
        mgr.open_session(player, kind);
        mgr.set_rendered_view(player, view);

        let _ = mgr.handle_click(player, 46, ClickType::Left, false);
        assert!(mgr.has_pending_chat_input(player));
        assert!(matches!(
            mgr.peek_pending_chat_input(player),
            Some(PendingChatInput::GridSearch { .. })
        ));

        let _ = mgr.handle_chat_input(player, "diamond");
        assert!(!mgr.has_pending_chat_input(player));
        assert!(mgr.peek_pending_chat_input(player).is_none());

        // EnhancedCraftingTable recipe shows workbench + /ntw craft hint in recipe & list views
        let catalog = GuideCatalog::default();
        let recipe_view = render_expansion_guide(
            &GuiKind::ExpansionGuide {
                category_index: 0,
                page: 0,
                viewing_recipe_for: Some("NTW_CONTROLLER".to_string()),
            },
            &catalog,
            false,
        );
        let craft_slot = recipe_view.slots[23].as_ref().expect("slot 23 craft icon");
        assert!(craft_slot.lore.iter().any(|l| l.contains("/ntw craft")));
        assert!(craft_slot
            .lore
            .iter()
            .any(|l| l.contains("Enhanced Crafting Table")));

        let output_slot = recipe_view.slots[25].as_ref().expect("slot 25 output");
        assert!(output_slot.lore.iter().any(|l| l.contains("/ntw craft")));

        let list_view = render_expansion_guide(
            &GuiKind::ExpansionGuide {
                category_index: 0,
                page: 0,
                viewing_recipe_for: None,
            },
            &catalog,
            false,
        );
        let controller_entry = list_view.slots[9].as_ref().expect("slot 9 controller");
        assert!(controller_entry.lore.iter().any(|l| l.contains("/ntw craft")));
    }
}
