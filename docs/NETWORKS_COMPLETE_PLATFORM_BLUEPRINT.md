# Akai 全组件生存网络平台施工蓝图（41×41 精确坐标版）

> 本文档为 **Complete All-Components Survival Network Platform** 的精确逐格施工蓝图，既可供生存玩家 1:1 复刻，也可直接作为实机 E2E 自动化测试脚本（`minecraft-mod-mcp` / Survival E2E）的逐块搭建与全界面点击验证规范。

---

## 1. 平台总览与坐标体系

- **平台尺寸**：`41 × 41`（`x ∈ [-20, +20]`，`z ∈ [-20, +20]`）
- **地板高度**：`y = 63`（主甲板 `minecraft:smooth_stone`，外圈边框 `minecraft:polished_deepslate`，每隔 8 格嵌入 `minecraft:sea_lantern` 防刷怪照明）
- **机器层高度**：主要机器与网桥位于 `y = 64`，顶部监视器/挂壁网格/高阶扩展层位于 `y = 65`
- **出生点与主干原点**：玩家观测出生点 `(0, 64, -2)` 面向南，**核心控制器 `NTW_CONTROLLER` 位于 `(0, 64, 0)`**
- **拓扑连通性保证**：除刻意隔离的**无线接收器独立子网**（`z = 18`）与原版箱子/原版工作台外，其余所有网络节点均与十字网桥主干或其支路**六邻接（±X / ±Y / ±Z）直接连通**，无任何坐标冲突。

### 平台分区俯视示意图（上北 `-Z`，下南 `+Z`，左西 `-X`，右东 `+X`）

```text
                       北 (-Z)
   ┌──────────────────────┬──────────────────────┐
   │  Zone C: 网格与管理翼  │  Zone B: 原版补给与   │
   │  x=-10..-2, z=-11..-5 │  全系列工作台枢纽      │
   │  (Grids & Managers)  │  x=3..12, z=-15..-6  │
   ├──────────────────────┼──────────────────────┤
西 │  Zone D: 全层级存储翼  │ ★(0,64,0) 核心控制器  │ 东
(-X│  x=-17..-3, z=-1..5  │  Zone E: 物流与链式翼 │(+X)
   │  (Quantum/Drawer/Cell)│  x=3..16, z=-2..8   │
   ├──────────────────────┼──────────────────────┤
   │  Zone G: 装配与工具库  │  Zone F: 电力/自动合成│
   │  x=-7..-3, z=11..14  │  x=2..12, z=11..16   │
   │  (Assembly & Armory) │  ── 无线孤岛 z=18 ── │
   └──────────────────────┴──────────────────────┘
                       南 (+Z)
```

---

## 2. 逐区域精确坐标表

### Zone A：核心控制器与十字网桥主干（Core Controller & Bridge Spine）

| 坐标 `(x, y, z)` | 精确物品 ID | 中文名称 | 角色与连接说明 |
| :--- | :--- | :--- | :--- |
| `(0, 64, 0)` | `NTW_CONTROLLER` | 网络控制器 | 全平台唯一主控制器 |
| `(0, 65, 0)` | `NTW_POWER_DISPLAY` | 网络电表 | 控制器正上方，直接入网实时显示全网总电量 |
| `(0, 64, -1)` .. `(0, 64, -16)` | `NTW_BRIDGE` | 网桥（北主干） | 连接 Zone B（工作台）与 Zone C（网格/管理） |
| `(0, 64, 1)` .. `(0, 64, 16)` | `NTW_EXPANSION_BRIDGE_PURPLE` | 网桥(紫色)（南主干） | 连接 Zone F（电力/无线/自动合成）与 Zone G（装配） |
| `(-1, 64, 0)` .. `(-17, 64, 0)` | `NTW_EXPANSION_BRIDGE_CYAN` | 网桥(青色)（西主干） | 贯穿 Zone D（量子存储与抽屉阵列） |
| `(1, 64, 0)` .. `(15, 64, 0)` | `NTW_EXPANSION_BRIDGE_ORANGE` | 网桥(橙色)（东主干） | 贯穿 Zone E（直接入网/出网与清除/吸尘阵列） |
| `(0, 64, -5)` → `(-10, 64, -5)` & `(1..8, 64, -5)` | `NTW_EXPANSION_BRIDGE_WHITE` | 网桥支路（北 1） | 连接网格终端排与 CellNet 维护台 |
| `(-1, 64, -10)` .. `(-10, 64, -10)` | `NTW_EXPANSION_BRIDGE_LIGHT_BLUE` | 网桥支路（北 2） | 连接管理终端与监视器排 |
| `(1, 64, -9)` .. `(10, 64, -9)` | `NTW_EXPANSION_BRIDGE_LIME` | 网桥支路（东北） | 连接工作台与辅助机器排 |
| `(-1, 64, 1)` .. `(-1, 64, 4)` + `(-2..-10, 64, 4)` | `NTW_EXPANSION_BRIDGE_BLUE` | 网桥支路（西 2） | 连接 CellNet 驱动器与网络单元排 |
| `(1, 64, 1)` .. `(1, 64, 4)` + `(2..16, 64, 4)` | `NTW_EXPANSION_BRIDGE_YELLOW` | 网桥支路（东 2） | 连接直线传输与链式传输走廊 |
| `(1, 64, 12)` .. `(12, 64, 12)` | `NTW_EXPANSION_BRIDGE_RED` | 网桥支路（东南 1） | 连接电容、插口与无线发射器 |
| `(1, 64, 16)` .. `(12, 64, 16)` | `NTW_EXPANSION_BRIDGE_GREEN` | 网桥支路（东南 2） | 连接蓝图编码器与自动合成机排 |
| `(-1, 64, 12)` .. `(-8, 64, 12)` | `NTW_EXPANSION_BRIDGE_MAGENTA` | 网桥支路（西南） | 连接装配自动化排 |

---

### Zone B：原版补给与全系列工作台枢纽（Raw Vanilla Supply & Crafting Hub）

#### B1. 原版生存补给箱与原版工作台（不连网）

| 坐标 `(x, y, z)` | 方块 / 物品 | 预置内容 / 用途 |
| :--- | :--- | :--- |
| `(3, 64, -12)` | `minecraft:crafting_table` | 纯生存第一步：用 4 木板 + 5 绿宝石摆 X 型合成 `NTW_CRAFTING_TABLE` |
| `(4, 64, -15)` | `minecraft:chest`（补给箱 1） | 橡木木板 ×256、绿宝石 ×256、圆石 ×256、玻璃 ×512、铜锭 ×256 |
| `(6, 64, -15)` | `minecraft:chest`（补给箱 2） | 箱子 ×64、漏斗 ×64、末影箱 ×16、活塞 ×64、侦测器 ×64、发射器 ×64、投掷器 ×64 |
| `(8, 64, -15)` | `minecraft:chest`（补给箱 3） | 红石块 ×64、红石中继器 ×64、红石比较器 ×64、避雷针 ×32、阳光探测器 ×16、纸 ×128 |
| `(10, 64, -15)` | `minecraft:chest`（补给箱 4） | 下界之星 ×64、下界合金碎片 ×128、金锭 ×128、信标 ×16、末影水晶 ×32、末影珍珠 ×64 |
| `(12, 64, -15)` | `minecraft:chest`（补给箱 5） | 钻石镐 ×8、下界合金镐 ×8、钻石剑 ×8、熔岩桶 ×8、高炉 ×8、自动合成器（`crafter`）×16、蜜脾 ×32 |

#### B2. 核心工作台与辅助机器（紧贴 `z = -9` 与 `z = -5` 支路）

| 坐标 `(x, y, z)` | 精确物品 ID | 中文名称 | 交互类型 |
| :--- | :--- | :--- | :--- |
| `(4, 64, -10)` | `NTW_CRAFTING_TABLE` | 网络工作台（增强型工作台） | 54 格 `EnhancedCraftingTable` GUI |
| `(6, 64, -10)` | `NTW_EXPANSION_WORKBENCH` | 网络拓展工作台 | 54 格 `ExpansionWorkbench` GUI |
| `(8, 64, -10)` | `NTW_QUANTUM_WORKBENCH` | 网络量子工作台 | 54 格 `QuantumWorkbench` GUI |
| `(10, 64, -10)` | `NTW_EXPANSION_STORAGE_UPGRADE_TABLE` | 网络抽屉升级台 | 54 格 `StorageUnitUpgradeTable` GUI |
| `(4, 64, -8)` | `NTW_EXPANSION_STORAGE_CARD_CONVERTER` | 存储卡转换器 | 辅助转换机 |
| `(6, 64, -8)` | `NTW_EXPANSION_FACING_PRESETTER` | 方向预设器 | 朝向预设机 |
| `(8, 64, -8)` | `NTW_EXPANSION_ITEM_DIFFERENTER` | 物品差异指示器 | NBT 差异检查机 |
| `(10, 64, -8)` | `NTW_EXPANSION_CONTAINER_FILLER` | 自动灌装机 | 容器定时补货机 |
| `(4, 64, -6)` | `NTW_EXPANSION_CELL_CLEANER` | 元件清理台 | 清空存储元件数据 |
| `(6, 64, -6)` | `NTW_EXPANSION_CELL_CONVERTER` | 元件转运机 | 元件间数据迁移 |
| `(8, 64, -6)` | `NTW_EXPANSION_CELL_QUANTUM_CONVERTER` | 元件量子转换器 | 元件 ↔ 量子存储互转 |

---

### Zone C：网格终端与网络管理翼（Grid & Management Wing）

#### C1. 全系列网格终端（`z = -6`，紧贴 `z = -5` 支路）

| 坐标 `(x, y, z)` | 精确物品 ID | 中文名称 |
| :--- | :--- | :--- |
| `(-2, 64, -6)` | `NTW_GRID` | 网格 |
| `(-3, 64, -6)` | `NTW_CRAFTING_GRID` | 网格(带合成) |
| `(-4, 64, -6)` | `NTW_EXPANSION_GRID_NEW_STYLE` | 高级网格 |
| `(-5, 64, -6)` | `NTW_EXPANSION_CRAFTING_GRID_NEW_STYLE` | 高级网格（带合成） |
| `(-6, 64, -6)` | `NTW_EXPANSION_SMART_NETWORK_CRAFTING_GRID_NEW_STYLE` | 智能高级网格 (带合成) |
| `(-7, 64, -6)` | `NTW_EXPANSION_VISUAL_GRID` | 交互式网格 |
| `(-8, 64, -6)` | `NTW_EXPANSION_LINKER_GRID` | 逻辑链接网格 |
| `(-9, 65, -6)` | `NTW_EXPANSION_HANGING_GRID_NEW_STYLE` | 贴图版高级网格（附于 `(-9, 64, -6)` 支路网桥上方/侧面） |

#### C2. 网络管理与监视器排（`z = -11`，紧贴 `z = -10` 支路）

| 坐标 `(x, y, z)` | 精确物品 ID | 中文名称 |
| :--- | :--- | :--- |
| `(-2, 64, -11)` | `NTW_EXPANSION_ITEM_FLOW_VIEWER` | 物品流量查看器 |
| `(-3, 64, -11)` | `NTW_EXPANSION_QUANTUM_MANAGER` | 量子存储管理器 |
| `(-4, 64, -11)` | `NTW_EXPANSION_DRAWER_MANAGER` | 抽屉管理器 |
| `(-5, 64, -11)` | `NTW_EXPANSION_CRAFTER_MANAGER` | 合成机管理器 |
| `(-6, 64, -11)` | `NTW_EXPANSION_DUE_MACHINE` | 限流机 |
| `(-7, 64, -11)` | `NTW_EXPANSION_OFFSETTER` | 槽位对应机 |
| `(-8, 64, -11)` | `NTW_MONITOR` | 网络监视器 |
| `(-9, 64, -11)` | `NTW_INPUT_ONLY_MONITOR` | 网络监视器（仅输入） |
| `(-10, 64, -11)` | `NTW_OUTPUT_ONLY_MONITOR` | 网络监视器（仅输出） |
| `(-10, 65, -11)` | `NTW_EXPANSION_SWITCHING_MONITOR` | 交换监视器 |

---

### Zone D：全层级存储翼（Storage Wing）

#### D1. 量子存储全阶梯阵列（`z = -1`，紧贴 `z = 0` 西主干）

| 坐标 `(x, y, z)` | 精确物品 ID | 容量 | 坐标 `(x, y, z)` | 精确物品 ID | 容量 |
| :--- | :--- | ---: | :--- | :--- | ---: |
| `(-3, 64, -1)` | `NTW_QUANTUM_STORAGE_0` | 64 | `(-11, 64, -1)` | `NTW_QUANTUM_STORAGE_6` | 134M |
| `(-4, 64, -1)` | `NTW_QUANTUM_STORAGE_9` | 256 | `(-12, 64, -1)` | `NTW_QUANTUM_STORAGE_7` | 1B |
| `(-5, 64, -1)` | `NTW_QUANTUM_STORAGE_10` | 1K | `(-13, 64, -1)` | `NTW_QUANTUM_STORAGE_8` | 2.1B |
| `(-6, 64, -1)` | `NTW_QUANTUM_STORAGE_1` | 4K | `(-14, 64, -1)` | `NTW_QUANTUM_STORAGE_11` | 34.4B |
| `(-7, 64, -1)` | `NTW_QUANTUM_STORAGE_2` | 32K | `(-15, 64, -1)` | `NTW_QUANTUM_STORAGE_12` | 549.8B |
| `(-8, 64, -1)` | `NTW_QUANTUM_STORAGE_3` | 262K | `(-16, 64, -1)` | `NTW_QUANTUM_STORAGE_13` | 8.8T |
| `(-9, 64, -1)` | `NTW_QUANTUM_STORAGE_4` | 2M | `(-17, 64, -1)` | `NTW_QUANTUM_STORAGE_14` | 140.7T |
| `(-10, 64, -1)` | `NTW_QUANTUM_STORAGE_5` | 16M | `(-17, 65, -1)` | `NTW_EXPANSION_ADVANCED_QUANTUM_STORAGE` | 140.7T |

#### D2. 网络抽屉 T1–T13 阵列（`z = 1`，紧贴 `z = 0` 西主干）

- `(-3, 64, 1)` 至 `(-15, 64, 1)` 依次摆放 `NTW_EXPANSION_CARGO_STORAGE_UNIT_1` 至 `NTW_EXPANSION_CARGO_STORAGE_UNIT_13`（T1–T13）。

#### D3. 网络单元、简易箱与元件网络（`z = 5`，紧贴 `z = 4` 支路）

| 坐标 `(x, y, z)` | 精确物品 ID | 中文名称 | 预置/测试配置 |
| :--- | :--- | :--- | :--- |
| `(-3, 64, 5)` | `NTW_CELL` | 网络单元 | 54 格常规杂物存储 |
| `(-4, 64, 5)` | `NTW_EXPANSION_SIMPLE_STORAGE_CHEST` | 简易存储箱 | 45 格轻量杂物存储 |
| `(-6, 64, 5)` | `NTW_EXPANSION_CELL_DRIVE` | 元件驱动器 | 内置 `NTW_EXPANSION_CELL_1`、`NTW_EXPANSION_CELL_4`、`NTW_EXPANSION_VOID_CELL` |
| `(-7, 64, 5)` | `NTW_EXPANSION_DRIVE_MONITOR` | 驱动器监视器 | 监控元件驱动器占用率 |
| `(-8, 64, 5)` | `NTW_EXPANSION_ENDER_DRIVE` | 末影驱动器 #1 | 频道：`"survival_main"` |
| `(-9, 64, 5)` | `NTW_EXPANSION_ENDER_DRIVE` | 末影驱动器 #2 | 频道：`"survival_main"`（验证双驱同步） |

---

### Zone E：物品传输与链式物流翼（Cargo & Line-Transfer Wing）

#### E1. 直接原版箱子入网/出网闭环（机器 `z = -1` 朝北，原版箱子 `z = -2`）

| 机器坐标 `(x, y, z)` | 精确物品 ID | 朝向 | 对接原版箱子 `(x, y, z)` | 测试角色 |
| :--- | :--- | :---: | :--- | :--- |
| `(3, 64, -1)` | `NTW_IMPORT` | NORTH | `(3, 64, -2)` 原版源箱 #1 | 放入圆石 → 自动吸入网络 |
| `(5, 64, -1)` | `NTW_GRABBER` | NORTH | `(5, 64, -2)` 原版源箱 #2 | 放入铁锭 → 抓取入网 |
| `(7, 64, -1)` | `NTW_VANILLA_GRABBER` | NORTH | `(7, 64, -2)` 原版源箱 #3 | 原版容器专用抓取 |
| `(9, 64, -1)` | `NTW_EXPANSION_SMART_GRABBER` | NORTH | `(9, 64, -2)` 原版源箱 #4 | 智能过滤抓取 |
| `(11, 64, -1)` | `NTW_EXPORT` | NORTH | `(11, 64, -2)` 原版目标箱 #1 | 按模板从网络输出 |
| `(13, 64, -1)` | `NTW_PUSHER` | NORTH | `(13, 64, -2)` 原版目标箱 #2 | 推送网络物品至箱子 |
| `(15, 64, -1)` | `NTW_VANILLA_PUSHER` | NORTH | `(15, 64, -2)` 原版目标箱 #3 | 原版容器专用推送 |

#### E2. 清除、吸尘、阻断与剪切粘贴（`z = 1`，紧贴 `z = 0` 东主干）

| 坐标 `(x, y, z)` | 精确物品 ID | 中文名称 |
| :--- | :--- | :--- |
| `(3, 64, 1)` | `NTW_TRASH` | 网络清除器 |
| `(5, 64, 1)` | `NTW_EXPANSION_ADVANCED_PURGER` | 高级网络清除器 |
| `(7, 64, 1)` | `NTW_EXPANSION_SUPER_TRASH` | 超级垃圾桶 |
| `(9, 64, 1)` | `NTW_VACUUM` | 网络吸尘器（5 格范围） |
| `(11, 64, 1)` | `NTW_EXPANSION_ADVANCED_VACUUM` | 高级网络吸尘器（16 格范围） |
| `(13, 64, 1)` | `NTW_GREEDY_BLOCK` | 网络阻断器 |
| `(14, 64, 1)` | `NTW_CONTROL_X` | 网络剪切器 |
| `(15, 64, 1)` | `NTW_CONTROL_V` | 网络粘贴器 |

#### E3. 直线批量传输与链式传输走廊（机器 `z = 5` 朝南，紧贴 `z = 4` 支路）

| 机器坐标 `(x, y, z)` | 精确物品 ID | 朝向 / 绑定目标 | 对接原版箱子列 |
| :--- | :--- | :--- | :--- |
| `(4, 64, 5)` | `NTW_EXPANSION_LINE_TRANSFER_VANILLA_GRABBER` | SOUTH（32 格直线） | `(4, 64, 6)`, `(4, 64, 7)`, `(4, 64, 8)` 源箱列 |
| `(6, 64, 5)` | `NTW_EXPANSION_LINE_TRANSFER_VANILLA_PUSHER` | SOUTH（32 格直线） | `(6, 64, 6)`, `(6, 64, 7)`, `(6, 64, 8)` 目标箱列 |
| `(8, 64, 5)` | `NTW_EXPANSION_LINE_TRANSFER` | SOUTH（双向 32 格） | `(8, 64, 6)`, `(8, 64, 7)` 双向测试箱 |
| `(10, 64, 5)` | `NTW_EXPANSION_LINE_TRANSFER_PLUS` | SOUTH（双向 64 格） | `(10, 64, 6)`, `(10, 64, 7)` 高速双向箱 |
| `(12, 64, 5)` | `NTW_EXPANSION_CHAIN_GRABBER` | 链式绑定 `(12, 64, 7)` | `(12, 64, 7)` 链式源箱 |
| `(14, 64, 5)` | `NTW_EXPANSION_CHAIN_PUSHER` | 链式绑定 `(14, 64, 7)` | `(14, 64, 7)` 链式目标箱 |
| `(16, 64, 5)` | `NTW_EXPANSION_CHAIN_TRANSCEIVER` | 链式绑定 `(16, 64, 7)` | `(16, 64, 7)` 链式收发箱 |

---

### Zone F：电力、无线与自动合成翼（Power, Wireless & Automation Wing）

#### F1. 网络电力阵列（`z = 11`，紧贴 `z = 12` 支路）

| 坐标 `(x, y, z)` | 精确物品 ID | 参数 | 坐标 `(x, y, z)` | 精确物品 ID | 参数 |
| :--- | :--- | :--- | :--- | :--- | :--- |
| `(2, 64, 11)` | `NTW_CAPACITOR_1` | 1K J | `(7, 64, 11)` | `NTW_EXPANSION_CAPACITOR_6` | 2.1B J |
| `(3, 64, 11)` | `NTW_CAPACITOR_2` | 10K J | `(9, 64, 11)` | `NTW_POWER_OUTLET_1` | 500 J/t |
| `(4, 64, 11)` | `NTW_CAPACITOR_3` | 100K J | `(10, 64, 11)` | `NTW_POWER_OUTLET_2` | 2K J/t |
| `(5, 64, 11)` | `NTW_CAPACITOR_4` | 1M J | `(11, 64, 11)` | `NTW_EXPANSION_LINE_POWER_OUTLET_1` | 链式 64 J/t |
| `(6, 64, 11)` | `NTW_EXPANSION_CAPACITOR_5` | 100M J | `(12, 64, 11)` | `NTW_POWER_DISPLAY` | 翼区电表 |

#### F2. 无线传输对与独立接收子网

| 坐标 `(x, y, z)` | 精确物品 ID | 拓扑状态 | 说明 |
| :--- | :--- | :--- | :--- |
| `(2, 64, 13)` | `NTW_NETWORK_WIRELESS_TRANSMITTER` | 连入主网（紧贴 `z=12`） | 发射端 #1，绑定至 `(2, 64, 18)` |
| `(4, 64, 13)` | `NTW_EXPANSION_ADVANCED_WIRELESS_TRANSMITTER` | 连入主网（紧贴 `z=12`） | 高级发射端 #2 |
| `(2, 64, 18)` | `NTW_NETWORK_WIRELESS_RECEIVER` | **独立孤岛（不连主网）** | 接收端，接收来自 `(2, 64, 13)` 的无线物品 |
| `(3, 64, 18)` | `NTW_BRIDGE` | 孤岛子网 | 连接接收器与独立验证存储 |
| `(4, 64, 18)` | `NTW_QUANTUM_STORAGE_1` | 孤岛子网 | 验证无线送达后的入库数量 |

#### F3. 蓝图编码与自动合成产线（`z = 15`，紧贴 `z = 16` 支路）

| 坐标 `(x, y, z)` | 精确物品 ID | 中文名称 |
| :--- | :--- | :--- |
| `(2, 64, 15)` | `NTW_RECIPE_ENCODER` | 网络配方编码器 |
| `(3, 64, 15)` | `NTW_EXPANSION_BLUEPRINT_DECODER` | 网络蓝图解码器 |
| `(4, 64, 15)` | `NTW_AUTO_CRAFTER` | 网络自动合成机 |
| `(5, 64, 15)` | `NTW_AUTO_CRAFTER_WITHHOLDING` | 网络自动合成机 (预留版) |
| `(6, 64, 15)` | `NTW_EXPANSION_ADVANCED_AUTO_CRAFTING` | 高级网络自动合成机 |
| `(7, 64, 15)` | `NTW_EXPANSION_EXPANSION_WORKBENCH_RECIPE_ENCODER` | 网络拓展工作台配方编码器 |
| `(8, 64, 15)` | `NTW_EXPANSION_AUTO_EXPANSION_WORKBENCH` | 网络自动网络拓展工作台 |
| `(9, 64, 15)` | `NTW_EXPANSION_QUANTUM_WORKBENCH_RECIPE_ENCODER` | 网络量子工作台配方编码器 |
| `(10, 64, 15)` | `NTW_EXPANSION_AUTO_QUANTUM_WORKBENCH` | 网络自动量子工作台 |

---

### Zone G：装配自动化与全工具军械库（Assembly & Tool Armory）

| 坐标 `(x, y, z)` | 精确物品 ID / 方块 | 说明 |
| :--- | :--- | :--- |
| `(-3, 64, 11)` | `NTW_EXPANSION_ASSEMBLY_WORKSHOP` | 装配工坊（紧贴 `z=12` 支路） |
| `(-5, 64, 11)` | `NTW_EXPANSION_ASSEMBLY_DRIVE` | 装配驱动器（放入装配卡 + 超频/智能核心） |
| `(-7, 64, 11)` | `NTW_EXPANSION_ASSEMBLY_MONITOR` | 装配监控器 |
| `(-3, 64, 14)` | `minecraft:chest`（工具箱 1） | `NTW_PROBE`, `NTW_CRAYON`, `NTW_EXPANSION_INFO_TOOL`, `NTW_EXPANSION_STATUS_VIEWER`, `NTW_REMOTE`..`NTW_REMOTE_ULTIMATE`, `NTW_DEBUG_STICK` |
| `(-5, 64, 14)` | `minecraft:chest`（工具箱 2） | `NTW_CONFIGURATOR`, `NTW_WIRELESS_CONFIGURATOR`, `NTW_RAKE_1..3`, `NTW_EXPANSION_CARGO_NODE_QUICK_TOOL`, `NTW_EXPANSION_DUE_MACHINE_CONFIGURATOR`, `NTW_EXPANSION_ITEM_FRAME_PASTE_STICK`, `NTW_EXPANSION_ITEM_MOVER` |
| `(-7, 64, 14)` | `minecraft:chest`（工具箱 3） | `NTW_EXPANSION_CHAIN_CONFIGURATOR`, `NTW_EXPANSION_CHAIN_BRUSH`, `NTW_EXPANSION_CHANNEL_CONFIGURATOR`, `NTW_EXPANSION_ENDER_CHANNEL_CONTROLLER`, `NTW_EXPANSION_RUNE_COLLECT`, 6 种链式模块, 装配卡与超频/智能核心 |

---

## 3. 实机 E2E 全界面与按钮点击验收清单

每项 GUI 必须在真实客户端会话中打开并逐一点击对应槽位，验证界面状态更新、物品变动与无报错：

### 3.1 四大工作台 GUI（`workbench_gui.rs`，54 格）
逐一打开 `(4, 64, -10)` `NTW_CRAFTING_TABLE`、`(6, 64, -10)` `NTW_EXPANSION_WORKBENCH`、`(8, 64, -10)` `NTW_QUANTUM_WORKBENCH`、`(10, 64, -10)` `NTW_EXPANSION_STORAGE_UPGRADE_TABLE`：
- [ ] **槽位 `53`（下一页）** 与 **槽位 `45`（上一页）**：验证底部配方条翻页且槽位 `4` 页码同步变化。
- [ ] **槽位 `46..48 / 50..52`（快捷配方自动填充）**：点击任意配方图标，验证 3×3 矩阵（`10..30`）与预览槽（`23`）正确填充。
- [ ] **槽位 `32`（合成 x1）** 与 **槽位 `33`（合成 x64）**：背包备足材料后点击，验证扣料与产出正确入包。
- [ ] **槽位 `38`（清空合成槽）**：验证矩阵恢复空白。
- [ ] **槽位 `49`（关闭界面）**：验证界面干净关闭。

### 3.2 网络网格 GUI（`render_network_grid`，坐标 `(-2, 64, -6)` / `(-4, 64, -6)`）
- [ ] **槽位 `49`（一键存入 `DepositAll`）**：将背包物资存入网络。
- [ ] **槽位 `47`（排序切换 `SortToggle`）**：循环切换降序 / 升序 / 名称 / 物品 ID。
- [ ] **槽位 `48`（自定义取出数量 `CustomAmount`）**：触发聊天输入并设置数量（如 `16`）。
- [ ] **槽位 `46`（搜索过滤 `SearchFilter`）**：输入中文/拼音过滤（如 `lu` 或 `石`），再输入 `clear` 清除。
- [ ] **槽位 `0..44`（物品槽 `GridItem`）**：左键/右键点击取出物品至背包。
- [ ] **槽位 `53`（下一页）** / **槽位 `45`（上一页）** / **槽位 `50`（刷新 `Refresh`）**。

### 3.3 带合成网络网格 GUI（`render_crafting_grid`，坐标 `(-3, 64, -6)` / `(-5, 64, -6)` / `(-6, 64, -6)`）
- [ ] **槽位 `14..16 / 23..25 / 32..34`（3×3 合成矩阵）** 与 **槽位 `26`（产物槽 `CraftOutput`）**。
- [ ] **槽位 `5`（合成 x1 `CraftX1`）**、**槽位 `6`（合成 x64 `CraftX64`）**、**槽位 `7`（清空 `ClearCraftingGrid`）**。
- [ ] **槽位 `8`（智能补料开关 `ToggleSmartMode`）**：验证开关切换并在合成后自动从网络补料。
- [ ] **底栏槽位 `45`（上一页）、`46`（搜索）、`47`（排序）、`48`（下一页）、`49`（一键存入）、`53`（刷新）**。

### 3.4 存储类 GUI（量子存储 / 抽屉 / 元件驱动器 / 末影驱动器 / 元件浏览器）
- [ ] **量子存储**（`(-6, 64, -1)`）：依次点击 **槽位 `11`（快捷存入）**、**槽位 `15`（快捷取出）**、**槽位 `19`（锁定开关）**、**槽位 `21`（溢出销毁开关）**、**槽位 `23`（自定义上限）**、**槽位 `25`（刷新）**。
- [ ] **网络抽屉**（`(-3, 64, 1)`）：点击 **槽位 `0..N`（抽屉槽位）**、**槽位 `49`（全局锁定）**、**槽位 `50`（溢出销毁）**、**槽位 `45/53`（翻页）**。
- [ ] **元件驱动器**（`(-6, 64, 5)`）与 **元件浏览器（`CellBrowser`）**：点击元件槽插入/查看元件，在浏览器中测试 **槽位 `45/53`（翻页）**、**槽位 `46`（搜索）**、**槽位 `52`（返回驱动器）**。
- [ ] **末影驱动器**（`(-8, 64, 5)` 与 `(-9, 64, 5)`）：点击 **槽位 `4`（频道设置 `EnderChannel`）** 输入 `"survival_main"`，验证跨驱动器数据共享。

### 3.5 物流、自动合成、装配、流量与指南 GUI
- [ ] **货运配置（`CargoMachine`）**（`(3, 64, -1)` / `(11, 64, -1)` / `(4, 64, 5)`）：点击 **槽位 `10`（朝向）**、**槽位 `12`（白/黑名单）**、**槽位 `14`（匹配模式）**、**槽位 `16`（传输方向）**、**模板槽**、**槽位 `50`（刷新）**。
- [ ] **配方编码器（`BlueprintEncoder`）**（`(2, 64, 15)`）：放入配方与空白蓝图，点击 **槽位 `23`（写入合成蓝图 `EncodeBlueprint`）**。
- [ ] **自动合成机（`AutoCrafter`）**（`(4, 64, 15)`）：放入已编码蓝图，点击 **槽位 `22`（刷新）** 并验证自动消耗原料产出目标物品。
- [ ] **装配驱动器（`AssemblyDrive`）**（`(-5, 64, 11)`）：查看装配卡状态并点击 **槽位 `53`（刷新）**。
- [ ] **物品流量查看器（`ItemFlowViewer`）**（`(-2, 64, -11)`）：点击 **槽位 `49`（刷新流量）** 与 **槽位 `45/53`（翻页）**，确认物流测试后显示正负流量统计。
- [ ] **网络拓展指南（`ExpansionGuide`）**（`/networks guide`）：点击顶部 **分类槽** → 点击 **条目槽（`9+i`）** 进入配方详情 → 点击 **槽位 `45`（返回）** → 测试 **槽位 `45/53`（翻页）** → 点击 **槽位 `52`/`53`（关闭）**。

### 3.6 工具实机验证清单
- [ ] `NTW_PROBE` 右键 `(0, 64, 0)`：确认输出全网节点数、电量与存储种类。
- [ ] `NTW_CRAYON` 右键 `(0, 64, 0)`：开关网络粒子高亮。
- [ ] `NTW_WIRELESS_CONFIGURATOR` 依次右键 `(2, 64, 13)` 与 `(2, 64, 18)`：完成无线绑定并验证孤岛 `(4, 64, 18)` 收到物品。
- [ ] `NTW_REMOTE_ULTIMATE` 潜行右键 `(-4, 64, -6)` 绑定后，在远端直接右键打开高级网格。
- [ ] `NTW_CONFIGURATOR` 潜行右键 `(11, 64, -1)` 复制配置，右键粘贴至 `(13, 64, -1)`。
- [ ] `NTW_EXPANSION_CHAIN_BRUSH` + `NTW_EXPANSION_CHAIN_CONFIGURATOR` 绑定 `(12, 64, 7)` 至 `(12, 64, 5)`。
- [ ] `NTW_RAKE_1` 无损拆下一个测试存储节点并重放验证数据保留。
