# Akai 网络拓展（NetworksExpansion）纯生存完全指南

> 适用版本：Akai MC 26.3 内置 `Networks` / `NetworksExpansion` 模块（纯原版客户端可用，无需安装任何客户端 Mod，所有交互均通过原版 54 格箱子界面完成）。

本指南面向纯生存玩家，从**零命令合成第一张网络工作台**开始，一步步带你走完基础材料链、工作台进阶、最小可用网络搭建、全层级存储、物流与链式传输、网络电力、无线传输、蓝图自动合成、装配工坊，以及全部 24 种网络工具的实战用法。

---

## 目录

1. [第一步：纯生存获取「网络工作台」（无需任何命令）](#第一步纯生存获取网络工作台无需任何命令)
2. [第二步：工作台进阶与全材料合成路线](#第二步工作台进阶与全材料合成路线)
3. [第三步：搭建你的第一个可用网络（最小闭环）](#第三步搭建你的第一个可用网络最小闭环)
4. [第四步：全功能网络平台进阶模块指南](#第四步全功能网络平台进阶模块指南)
   - [4.1 量子存储、网络抽屉（T1–T13）与元件网络（CellNet）](#41-量子存储网络抽屉t1t13与元件网络cellnet)
   - [4.2 物品传输、链式传输与原版箱子对接](#42-物品传输链式传输与原版箱子对接)
   - [4.3 网络电力系统（电容、插口与电表）](#43-网络电力系统电容插口与电表)
   - [4.4 无线传输（发射器 + 接收器 + 无线配置器）](#44-无线传输发射器--接收器--无线配置器)
   - [4.5 蓝图编码、自动合成与装配自动化](#45-蓝图编码自动合成与装配自动化)
   - [4.6 网络管理与监控终端](#46-网络管理与监控终端)
   - [4.7 全部 24 种网络工具使用大全](#47-全部-24-种网络工具使用大全)
5. [附录：全部 16 大分类速查表](#附录全部-16-大分类速查表)

---

## 第一步：纯生存获取「网络工作台」（无需任何命令）

在纯生存模式下，你不需要管理员权限或任何斜杠指令即可开启网络拓展科技树。

### 1.1 在原版 3×3 工作台合成「网络工作台」

准备 **4 个任意木板（`#minecraft:planks`）** 与 **5 个绿宝石（`minecraft:emerald`）**，在原版工作台摆成 **X 型** 配方：

| 左列 | 中列 | 右列 |
| :---: | :---: | :---: |
| 绿宝石 (`E`) | 任意木板 (`P`) | 绿宝石 (`E`) |
| 任意木板 (`P`) | 绿宝石 (`E`) | 任意木板 (`P`) |
| 绿宝石 (`E`) | 任意木板 (`P`) | 绿宝石 (`E`) |

合成产物：**网络工作台（Network Crafting Table，`NTW_CRAFTING_TABLE`）** × 1。

### 1.2 放置与打开 54 格网络合成界面

1. 将 `NTW_CRAFTING_TABLE` 像普通工作台一样放置在地上。
2. **直接右键点击**该方块，即可打开原版 6 行（54 格）**增强型工作台（`EnhancedCraftingTable`）**合成界面。
3. （可选辅助）随时输入 `/networks guide` 也可打开内置的**网络拓展指南（Expansion Guide）**，分类浏览全部 16 大类、318 项物品及其 3×3 配方。

---

## 第二步：工作台进阶与全材料合成路线

### 2.1 四大核心工作台与辅助机器

Akai 网络拓展共有 **316 条**合成配方，分别由三大合成工作台承载，外加抽屉升级台与辅助机器：

| 中文名称 | 英文名称 | 精确物品 ID | 合成地点 | 核心用途 |
| :--- | :--- | :--- | :--- | :--- |
| **网络工作台** | Network Crafting Table | `NTW_CRAFTING_TABLE` | 原版 3×3 工作台（`E P E / P E P / E P E`） | 入口工作台，提供 `EnhancedCraftingTable`（增强型工作台，58 条基础配方） |
| **网络拓展工作台** | Networks Expansion Workbench | `NTW_EXPANSION_WORKBENCH` | 增强型工作台（8×光学玻璃 + 1×工作台） | 承载 243 条拓展配方（高级网格、抽屉、元件网络、链式传输、装配与管理机器） |
| **网络量子工作台** | Network Quantum Workbench | `NTW_QUANTUM_WORKBENCH` | 增强型工作台（4×光学玻璃 + 2×比较器 + 2×光缆 + 1×网桥） | 承载 15 条量子存储全系列（64 ~ 140.7T）配方 |
| **网络抽屉升级台** | Storage Unit Upgrade Table | `NTW_EXPANSION_STORAGE_UPGRADE_TABLE` | 网络拓展工作台（4×光学玻璃 + 4×简易纳米机器人 + 1×量子工作台） | 无损升级已存物品的网络抽屉等级（保留内部数据） |
| **存储卡转换器** | Storage Card Converter | `NTW_EXPANSION_STORAGE_CARD_CONVERTER` | 网络拓展工作台 | 在存储卡与存储单元之间转换数据 |
| **方向预设器** | Facing Presetter | `NTW_EXPANSION_FACING_PRESETTER` | 网络拓展工作台 | 预设物流机器放置时的默认朝向 |
| **物品差异指示器** | Item Differenter | `NTW_EXPANSION_ITEM_DIFFERENTER` | 网络拓展工作台 | 对比两件物品的 NBT / 自定义 ID 差异，排查过滤不匹配问题 |

### 2.2 54 格网络工作台界面操作说明

所有网络工作台（`EnhancedCraftingTable`、`ExpansionWorkbench`、`QuantumWorkbench`、`StorageUnitUpgradeTable`）采用统一的 54 格（6×9）标准界面：

- **顶部状态徽章（槽位 `4`）**：显示当前工作台名称、可用配方总数与当前页码。
- **左侧 3×3 合成矩阵（槽位 `10, 11, 12 / 19, 20, 21 / 28, 29, 30`）**：显示或手动放置 3×3 配方材料。
- **状态箭头（槽位 `22`）与实时产物预览（槽位 `23`）**：当矩阵匹配有效配方时显示目标产物与数量；直接点击产物槽亦可触发单次合成。
- **快捷合成按钮**：
  - **槽位 `32` — `合成 x1`**：原子检查背包材料并合成 1 次。
  - **槽位 `33` — `合成 x64`**：按背包现有材料批量合成最多 64 次。
- **清空合成槽（槽位 `38`）**：一键清空 3×3 矩阵（不会吞掉背包材料）。
- **底部配方翻页与一键自动填充栏（第 6 行）**：
  - **槽位 `45`**：`上一页`
  - **槽位 `46, 47, 48, 50, 51, 52`**：每页展示 6 个配方快捷图标；**左键点击任意配方图标**即可自动将该配方填入 3×3 矩阵，无需手动拖拽！
  - **槽位 `49`**：`关闭界面`
  - **槽位 `53`**：`下一页`

### 2.3 基础材料合成链（`Materials` 分类，共 12 项）

全部 12 种基础材料均在**网络工作台（增强型工作台）**合成，建议按以下科技阶梯逐步解锁：

```text
圆石 + 绿宝石
  └─► 人造绿宝石碎片 (NTW_SYNTHETIC_EMERALD_SHARD ×3)
        ├─► 光学玻璃 (NTW_OPTIC_GLASS ×8)  [8×玻璃 + 1×人造绿宝石碎片]
        └─► 光缆 (NTW_OPTIC_CABLE ×16)     [6×光学玻璃 + 2×铜锭 + 1×人造绿宝石碎片]
              └─► 光学之星 (NTW_OPTIC_STAR ×1) [4×光学玻璃 + 4×光缆 + 1×下界之星]
                    └─► 放射性光学之星 (NTW_RADIOACTIVE_OPTIC_STAR ×1) [6×下界合金碎片 + 2×光缆 + 1×光学之星]
                          └─► 缩小底座 (NTW_SHRINKING_BASE ×1) [4×金锭 + 1×漏斗 + 2×光缆 + 1×放射性光学之星 + 1×侦测器]
                                ├─► 简易纳米机器人 (NTW_SIMPLE_NANOBOTS ×64)   [缩小底座 + 发射器]
                                └─► 高级纳米机器人 (NTW_ADVANCED_NANOBOTS ×64) [缩小底座 + 信标]
                                      └─► 人工智能核心 (NTW_AI_CORE ×1)        [6×中继器 + 2×侦测器 + 1×高级纳米机器人]
                                            └─► 充能人工智能核心 (NTW_EMPOWERED_AI_CORE ×1) [6×比较器 + 2×放射性光学之星 + 1×AI核心]
                                                  └─► 古代人工智能核心 (NTW_PRISTINE_AI_CORE ×1) [6×末影水晶 + 钻石镐 + 充能AI核心 + 高炉]
                                                        └─► 跨跃维度的存在 (NTW_INTERDIMENSIONAL_PRESENCE ×1) [6×下界之星 + 下界合金镐 + 古代AI核心 + 信标]
```

> **生存省料小贴士**：
> - 前期只需**圆石、绿宝石、玻璃、铜锭、箱子、漏斗、末影箱**即可搭起整套控制器 + 网桥 + 量子存储基础网络；下界之星仅在制作 `NTW_GRID`（网络网格）和 `NTW_OPTIC_STAR` 时才需要。
> - `NTW_SIMPLE_NANOBOTS` 和 `NTW_ADVANCED_NANOBOTS` 每次合成都会产出 **64 个**，性价比极高。

---

## 第三步：搭建你的第一个可用网络（最小闭环）

一个可以正常存取物品的最小网络只需 **4 个核心方块**，彼此**六个面（上下左右前后）直接紧贴**即可自动组网（无需连线工具）：

| 顺序 | 组件 | 精确 ID | 关键合成材料 | 作用 |
| :---: | :--- | :--- | :--- | :--- |
| 1 | **网络控制器** | `NTW_CONTROLLER` | 4×光学玻璃 + 4×光缆 + 1×末影箱 | 整个网络的“大脑”。**每个独立网络有且仅有一个控制器**，默认单网最多容纳 **8,000** 个节点，逻辑刷新周期为 10 tick（0.5 秒）。 |
| 2 | **网桥** | `NTW_BRIDGE`（一次产出 8 个） | 4×光学玻璃 + 4×光缆 + 1×漏斗 | 网络骨架，用于把远处的存储、网格和机器连回控制器。还可在拓展工作台染色制作透明及 16 色网桥（`NTW_EXPANSION_BRIDGE_*`）。 |
| 3 | **量子存储** | `NTW_QUANTUM_STORAGE_0`（64）起步，推荐尽快升至 `NTW_QUANTUM_STORAGE_1`（4K） | 量子工作台合成：木板+箱子 → 逐级升级 | 存储单一种类的海量物品，右键可设置**锁定物品**、**溢出销毁**和**自定义上限**。 |
| 4 | **网格终端** | `NTW_GRID` 或 `NTW_EXPANSION_GRID_NEW_STYLE`（高级网格） | `NTW_GRID`：4×网桥 + 4×光缆 + 下界之星；高级网格在此基础上升级 | 玩家的统一仓库入口：支持翻页、**中文/拼音搜索过滤**、4 种排序、自定义单次取出数量与**一键存入**。 |

### 最小闭环摆放示例

```text
[NTW_QUANTUM_STORAGE_1] — [NTW_BRIDGE] — [NTW_CONTROLLER] — [NTW_BRIDGE] — [NTW_EXPANSION_GRID_NEW_STYLE]
```

摆放完成后：
1. 右键 `NTW_QUANTUM_STORAGE_1` 存入第一组物品（或在高级网格点击 **槽位 `49`「一键存入」**）。
2. 手持**网络探测器（`NTW_PROBE`）**右键控制器，聊天栏会显示节点数、总能源与物品种类数，确认组网成功。
3. （进阶体验）尽快将网格升级为 **高级网格（带合成）（`NTW_EXPANSION_CRAFTING_GRID_NEW_STYLE`）** 或 **智能高级网格（带合成）（`NTW_EXPANSION_SMART_NETWORK_CRAFTING_GRID_NEW_STYLE`）**，即可在仓库界面内直接联动全网库存进行合成并开启**智能补料模式**。

---

## 第四步：全功能网络平台进阶模块指南

### 4.1 量子存储、网络抽屉（T1–T13）与元件网络（CellNet）

Akai 网络拓展提供四大互补存储体系，按场景自由混搭：

#### 1. 量子存储（`Storage` 分类，单种类海量存储）
共有 **15 级标准量子存储 + 高级量子存储**，适合存放圆石、矿石、农场产物等单一海量物资：

| 物品 ID | 中文名称 | 单格容量 | 对应原版方块材质 |
| :--- | :--- | ---: | :--- |
| `NTW_QUANTUM_STORAGE_0` | 网络量子存储 (64) | 64 | 橙色陶瓦 |
| `NTW_QUANTUM_STORAGE_9` | 网络量子存储 (256) | 256 | 黄色陶瓦 |
| `NTW_QUANTUM_STORAGE_10` | 网络量子存储 (1K) | 1,024 | 黄绿色陶瓦 |
| `NTW_QUANTUM_STORAGE_1` | 网络量子存储 (4K) | 4,096 | 白色陶瓦 |
| `NTW_QUANTUM_STORAGE_2` | 网络量子存储 (32K) | 32,768 | 淡灰色陶瓦 |
| `NTW_QUANTUM_STORAGE_3` | 网络量子存储 (262K) | 262,144 | 灰色陶瓦 |
| `NTW_QUANTUM_STORAGE_4` | 网络量子存储 (2M) | 2,097,152 | 棕色陶瓦 |
| `NTW_QUANTUM_STORAGE_5` | 网络量子存储 (16M) | 16,777,216 | 黑色陶瓦 |
| `NTW_QUANTUM_STORAGE_6` | 网络量子存储 (134M) | 134,217,728 | 紫色陶瓦 |
| `NTW_QUANTUM_STORAGE_7` | 网络量子存储 (1B) | 1,073,741,824 | 品红色陶瓦 |
| `NTW_QUANTUM_STORAGE_8` | 网络量子存储 (2.1B) | 2,147,483,647 | 红色陶瓦 |
| `NTW_QUANTUM_STORAGE_11` | 网络量子存储 (34.4B) | 34,359,738,352 | 蓝色带釉陶瓦 |
| `NTW_QUANTUM_STORAGE_12` | 网络量子存储 (549.8B) | 549,755,813,888 | 黄绿色带釉陶瓦 |
| `NTW_QUANTUM_STORAGE_13` | 网络量子存储 (8.8T) | 8,796,093,022,208 | 黑色带釉陶瓦 |
| `NTW_QUANTUM_STORAGE_14` | 网络量子存储 (140.7T) | 140,737,488,355,328 | 红色带釉陶瓦 |
| `NTW_EXPANSION_ADVANCED_QUANTUM_STORAGE` | 高级量子存储 | 140,737,488,355,328 | 紫水晶块 |

> 同属 `Storage` 分类的杂物箱方案：**网络单元（`NTW_CELL`）**提供 54 格常规杂物存储；**简易存储箱（`NTW_EXPANSION_SIMPLE_STORAGE_CHEST`）**提供 45 格轻量杂物存储。

#### 2. 网络抽屉 T1–T13（`Drawers` 分类，多槽位高密度存储）
网络抽屉在单方块内提供多槽位分类存储，并有普通方块版（`NTW_EXPANSION_CARGO_STORAGE_UNIT_1..13`，别名 `NTW_EXPANSION_DRAWER_1..13`）与展示头颅模型版（`*_MODEL`）：

- **T1 (`UNIT_1`)**：256 / 槽 ｜ **T2**：1,024 ｜ **T3**：4,096 ｜ **T4**：32,768 ｜ **T5**：262,144
- **T6**：2,097,152 ｜ **T7**：4,194,304 ｜ **T8**：8,388,608 ｜ **T9**：16,777,216 ｜ **T10**：33,554,432
- **T11**：134,217,728 ｜ **T12**：1,073,741,824 ｜ **T13 (`UNIT_13`)**：2,147,483,647 / 槽
- 在抽屉 GUI 中支持翻页、**全局锁定（槽位 `49`）**与**溢出销毁（槽位 `50`）**；需要扩容时使用 `NTW_EXPANSION_STORAGE_UPGRADE_TABLE`（网络抽屉升级台）。

#### 3. 元件网络 CellNet（`CellNet` 分类，类 AE2 磁盘驱动体系）
- **存储元件**：`NTW_EXPANSION_CELL_1`（64）至 `NTW_EXPANSION_CELL_15`（140.7T）、**无限元件 ∞（`NTW_EXPANSION_CELL_INFINITY`）**，以及专门吸收废料的**虚空元件（`NTW_EXPANSION_VOID_CELL`）**。
- **元件驱动器（`NTW_EXPANSION_CELL_DRIVE`）**：插槽式磁盘架，右键放入多个存储元件即可并入网络；在驱动器界面内右键元件槽可打开**存储元件浏览器（`CellBrowser`）**直接浏览该元件内容。
- **末影驱动器（`NTW_EXPANSION_ENDER_DRIVE`）**：点击界面顶部 **槽位 `4`（频道设置）** 或使用 `NTW_EXPANSION_CHANNEL_CONFIGURATOR`（频道配置器）绑定同一频道名，实现跨区域、跨网络实时共享存储。
- **配套维护设备**：**驱动器监视器（`NTW_EXPANSION_DRIVE_MONITOR`）**、**元件清理台（`NTW_EXPANSION_CELL_CLEANER`）**、**元件转运机（`NTW_EXPANSION_CELL_CONVERTER`）**、**元件量子转换器（`NTW_EXPANSION_CELL_QUANTUM_CONVERTER`）**。

---

### 4.2 物品传输、链式传输与原版箱子对接

#### 1. 基础点对点传输（`Transport` 分类）
所有传输节点右键均可打开**网络货运配置（`CargoMachine`）**界面，配置**朝向（槽位 `10`）**、**白名单/黑名单（槽位 `12`）**、**NBT/材质匹配模式（槽位 `14`）**、**传输方向（槽位 `16`）**与**过滤模板槽**。

| 功能方向 | 关键组件 ID | 说明 |
| :--- | :--- | :--- |
| **入网（源 → 网络）** | `NTW_IMPORT` / `NTW_EXPANSION_ADVANCED_IMPORT`、`NTW_GRABBER`、`NTW_VANILLA_GRABBER`、`NTW_EXPANSION_SMART_GRABBER` | 从相邻容器抽取物品进入网络；对接原版箱子/木桶/熔炉时优先用 `NTW_VANILLA_GRABBER` 或 `NTW_IMPORT`。 |
| **出网（网络 → 目标）** | `NTW_EXPORT` / `NTW_EXPANSION_ADVANCED_EXPORT`、`NTW_PUSHER` / `NTW_MOREPUSHER` / `NTW_BESTPUSHER`、`NTW_VANILLA_PUSHER`、`NTW_EXPANSION_SMART_PUSHER` | 按模板或过滤条件将网络物品推送到相邻机器/箱子；V2/V3 推送器支持多模板高吞吐。 |
| **清除与收集** | `NTW_TRASH`、`NTW_EXPANSION_ADVANCED_PURGER`、`NTW_EXPANSION_SUPER_TRASH`、`NTW_VACUUM`（5 格）、`NTW_EXPANSION_ADVANCED_VACUUM`（16 格） | 清除器按模板持续销毁多余物品；吸尘器自动吸入周围掉落物进网。 |
| **特殊控制** | `NTW_GREEDY_BLOCK` / `NTW_EXPANSION_ADVANCED_GREEDY_BLOCK`、`NTW_CONTROL_X`（网络剪切器）、`NTW_CONTROL_V`（网络粘贴器） | 阻断器防止特定物品流过分支；剪切/粘贴器消耗 100 J/次实现方块级搬运。 |

#### 2. 直线批量传输（Line Transfer，同属 `Transport` 分类）
无需铺设长串管道，沿朝向直线扫描并操作一整排容器（普通版最大 **32 格**，Plus 版最大 **64 格**）：
- 通用直线传输：`NTW_EXPANSION_LINE_TRANSFER`（双向）、`*_PUSHER` / `*_MORE_PUSHER` / `*_BEST_PUSHER`、`*_GRABBER`，以及对应 `*_PLUS_*`（64 格）与 `*_ADVANCED_*` 高级版。
- 原版容器专用：`NTW_EXPANSION_LINE_TRANSFER_VANILLA_GRABBER` / `*_VANILLA_PUSHER`（及其 Advanced / Plus / Whitelisted 变体），专门高速扫描成排的原版箱子与熔炉阵列。
- 单格高速传输：`NTW_EXPANSION_TRANSFER*`（距离 1 格，适合高频率单机对接）。

#### 3. 自由绑定链式传输（`Chain` 分类，共 9 项）
不再受直线限制，可跨任意坐标点对点串联多台机器：
- **三类核心节点**：**链式抓取器（`NTW_EXPANSION_CHAIN_GRABBER`）**、**链式推送器（`NTW_EXPANSION_CHAIN_PUSHER`）**、**链式收发器（`NTW_EXPANSION_CHAIN_TRANSCEIVER`）**，基础距离 16 格，硬上限 64 格。
- **六种扩展模块**：距离模块（`NTW_EXPANSION_CHAIN_MODULE_RANGE`，每个 +16 格）、扩容模块（`*_CAPACITY`）、模式模块（`*_MODE`）、原版容器模块（`*_VANILLA`）、多方向模块（`*_MULTI_DIRECTION`）、绑定模块（`*_BINDING`）。
- **绑定流程**：用 **链式清单笔（`NTW_EXPANSION_CHAIN_BRUSH`）** 依次右键记录多个目标容器坐标 → 用 **链式配置器（`NTW_EXPANSION_CHAIN_CONFIGURATOR`）** 将列表一次性写入链式节点。

---

### 4.3 网络电力系统（电容、插口与电表）

高级传输（如 `NTW_EXPANSION_LINE_TRANSFER_PLUS`）、无线发射器、自动合成机、剪切/粘贴器均需要消耗网络能源（单位：`J`）：

| 组件类型 | 物品 ID | 容量 / 功率 |
| :--- | :--- | :--- |
| **网络电容 1–6** | `NTW_CAPACITOR_1` → `NTW_CAPACITOR_2` → `NTW_CAPACITOR_3` → `NTW_CAPACITOR_4` → `NTW_EXPANSION_CAPACITOR_5` → `NTW_EXPANSION_CAPACITOR_6` | `1,000` / `10,000` / `100,000` / `1,000,000` / `100,000,000` / `2,147,483,647 J` |
| **网络插口 1–2** | `NTW_POWER_OUTLET_1`、`NTW_POWER_OUTLET_2` | 向相邻耗电设备输出 `500 J/t` / `2,000 J/t` |
| **链式网络插口 1–11** | `NTW_EXPANSION_LINE_POWER_OUTLET_1` .. `NTW_EXPANSION_LINE_POWER_OUTLET_11` | 沿直线最多 32 格批量供电，速率从 `64 J/t` 逐级升至 `2,147,483,647 J/t` |
| **网络电表** | `NTW_POWER_DISPLAY` | 接入网络即可实时查看全网总电量、容量与负载状态 |

---

### 4.4 无线传输（发射器 + 接收器 + 无线配置器）

当两个基地相距较远或不便拉网桥时，使用无线传输跨空送货：
1. 在主网络接入 **网络无线发射器（`NTW_NETWORK_WIRELESS_TRANSMITTER`，耗电 500 J）** 或 **高级网络无线发射器（`NTW_EXPANSION_ADVANCED_WIRELESS_TRANSMITTER`，耗电 1,000 J）**。
2. 在远程子网放置 **网络无线接收器（`NTW_NETWORK_WIRELESS_RECEIVER`）** 并连接子网网桥与存储。
3. 手持 **网络无线配置器（`NTW_WIRELESS_CONFIGURATOR`）**：
   - 先右键发射器（提示已记录发射端）；
   - 再右键接收器完成点对点绑定（提示 `from -> to`）。
4. 在发射器界面设置要无线推送的物品模板，即可持续向远程接收器输血。

---

### 4.5 蓝图编码、自动合成与装配自动化

#### 1. 蓝图编码与自动合成（`Automation` 分类，共 73 项）
1. 准备一张空白 **合成蓝图（`NTW_CRAFTING_BLUEPRINT`）**（或对应机器的专属蓝图，如 `NTW_EXPANSION_EXPANSION_WORKBENCH_BLUEPRINT`、`NTW_EXPANSION_QUANTUM_WORKBENCH_BLUEPRINT`、`NTW_EXPANSION_SMELTERY_BLUEPRINT` 等共 12 大配方族）。
2. 右键打开 **网络配方编码器（`NTW_RECIPE_ENCODER`）**（或对应专属编码器）：在 3×3 槽位摆好配方，放入空白蓝图，点击 **槽位 `23`「写入合成蓝图」** 完成编码。
3. 将编好码的蓝图放入接入网络的 **网络自动合成机（`NTW_AUTO_CRAFTER`，64 J/次）**：
   - **预留版（`*_WITHHOLDING`，128 J/次）**：当网络中已有至少 1 个目标产物时停止继续消耗原料，避免无限生产爆仓。
   - **高级版（`NTW_EXPANSION_ADVANCED_AUTO_CRAFTING*`，640/1,280 J/次）**：支持更高并发吞吐。
   - 需要读取或还原蓝图内容时，使用 **网络蓝图解码器（`NTW_EXPANSION_BLUEPRINT_DECODER`）**。
4. 全部 12 种自动合成产线覆盖：工作台、魔法工作台、盔甲锻造台、冶炼炉、量子工作台、古代祭坛、网络拓展工作台、压缩机、磨石、榨汁机、矿石粉碎机、压力机。

#### 2. 装配自动化（`Assembly` 分类，共 6 项）
适合多步复杂产线的集中调度：
- **装配工坊（`NTW_EXPANSION_ASSEMBLY_WORKSHOP`）**：用于编辑与写入 **装配卡（`NTW_EXPANSION_ASSEMBLY_CARD`）**。
- **装配驱动器（`NTW_EXPANSION_ASSEMBLY_DRIVE`）**：集中挂载多张装配卡并执行并行装配，可插入 **超频核心（`NTW_EXPANSION_OVERCLOCK_CORE`）** 提速、**智能核心（`NTW_EXPANSION_SMART_CORE`）** 启用按需调度。
- **装配监控器（`NTW_EXPANSION_ASSEMBLY_MONITOR`）**：实时追踪装配队列进度与缺料告警。

---

### 4.6 网络管理与监控终端

- **核心监视器（`CoreNetwork`）**：**网络监视器（`NTW_MONITOR`）**、**仅输入监视器（`NTW_INPUT_ONLY_MONITOR`）**、**仅输出监视器（`NTW_OUTPUT_ONLY_MONITOR`）**、**交换监视器（`NTW_EXPANSION_SWITCHING_MONITOR`）**，用于将独立容器/子网按读写权限桥接入主网。
- **网络管理终端（`Management`）**：
  - **物品流量查看器（`NTW_EXPANSION_ITEM_FLOW_VIEWER`）**：实时统计每种物品的输入（`+`）、输出（`-`）与净变化速率。
  - **量子存储管理器（`NTW_EXPANSION_QUANTUM_MANAGER`）** / **抽屉管理器（`NTW_EXPANSION_DRAWER_MANAGER`）** / **合成机管理器（`NTW_EXPANSION_CRAFTER_MANAGER`）**：分别集中巡检全网同类节点。
  - **限流机（`NTW_EXPANSION_DUE_MACHINE`）**：按固定 tick 间隔节流触发下游机器。
  - **槽位对应机（`NTW_EXPANSION_OFFSETTER`）**：精细映射容器槽位偏移。

---

### 4.7 全部 24 种网络工具使用大全

| 分类 | 中文名称 | 英文名称 | 精确 ID | 核心操作方法 |
| :--- | :--- | :--- | :--- | :--- |
| **诊断检测** | 网络探测器 | Network Probe | `NTW_PROBE` | 右键控制器/节点：查看节点数、总电量、存储种类数 |
| **诊断检测** | 网络绘制器 | Network Crayon | `NTW_CRAYON` | 右键控制器：开启/关闭全网粒子高亮连线 |
| **诊断检测** | 网络信息工具 | Networks Info Tool | `NTW_EXPANSION_INFO_TOOL` | 右键机器：读取访问模式、过滤、匹配选项与传输距离 |
| **诊断检测** | 调试器 | Status Viewer | `NTW_EXPANSION_STATUS_VIEWER` | 右键机器：查看节点实时运行状态 |
| **诊断检测** | 网络调试棒 | Network Admin Debugger | `NTW_DEBUG_STICK` | 右键节点（管理员）：输出底层节点类型、朝向与能耗 |
| **远程访问** | 网络远程访问器 | Network Remote | `NTW_REMOTE` | 潜行右键网格绑定；右键远程开仓（同维度 **150 格**） |
| **远程访问** | 充能网络远程访问器 | Empowered Network Remote | `NTW_REMOTE_EMPOWERED` | 潜行右键网格绑定；右键远程开仓（同维度 **500 格**） |
| **远程访问** | 古代网络远程访问器 | Pristine Network Remote | `NTW_REMOTE_PRISTINE` | 潜行右键网格绑定；右键远程开仓（同维度**无限距离**） |
| **远程访问** | 终极网络远程访问器 | Ultimate Network Remote | `NTW_REMOTE_ULTIMATE`（别名 `NTW_REMOTE_4`） | 潜行右键网格绑定；右键远程开仓（**跨维度无限距离**） |
| **无损拆装** | 网络扳手 (1) / (2) / (3) | Network Rake (1)/(2)/(3) | `NTW_RAKE_1` / `NTW_RAKE_2` / `NTW_RAKE_3` | 右键网络方块：无损拆下并保留内部数据（耐久 250 / 1,000 / 9,999） |
| **批量配置** | 网络配置器 | Network Configurator | `NTW_CONFIGURATOR` | 潜行右键复制机器朝向/过滤/模板；直接右键粘贴到目标机器 |
| **批量配置** | 货运节点快配工具 | Cargo Node Quick Tool | `NTW_EXPANSION_CARGO_NODE_QUICK_TOOL` | 潜行右键复制货运方向与过滤；右键快速应用 |
| **批量配置** | 限流机配置器 | Due Machine Configurator | `NTW_EXPANSION_DUE_MACHINE_CONFIGURATOR` | 潜行右键复制限流机的 tick 间隔与模式；右键粘贴 |
| **批量配置** | 展示框贴物品棒 | Item Frame Paste Stick | `NTW_EXPANSION_ITEM_FRAME_PASTE_STICK` | 复制物品模板并快速粘贴到展示框/监控目标 |
| **无线与频道** | 网络无线配置器 | Network Wireless Configurator | `NTW_WIRELESS_CONFIGURATOR` | 先右键发射器，再右键接收器完成无线配对 |
| **无线与频道** | 频道配置器 | Channel Configurator | `NTW_EXPANSION_CHANNEL_CONFIGURATOR` | 复制并批量同步末影驱动器频道名称 |
| **无线与频道** | 末影频道控制器 | Ender Channel Controller | `NTW_EXPANSION_ENDER_CHANNEL_CONTROLLER` | 全局管理与切换末影驱动器频道 |
| **链式工具** | 链式清单笔 | Chain Brush | `NTW_EXPANSION_CHAIN_BRUSH` | 右键依次添加链式目标坐标；潜行右键清空列表 |
| **链式工具** | 链式配置器 | Chain Configurator | `NTW_EXPANSION_CHAIN_CONFIGURATOR` | 将清单笔记录的坐标列表绑定至链式抓取/推送/收发器 |
| **物流辅助** | 物品转移棒 | Item Mover | `NTW_EXPANSION_ITEM_MOVER` | 在两个存储之间大批量中转提取与存入物品 |
| **物流辅助** | 自动灌装机 | Container Filler | `NTW_EXPANSION_CONTAINER_FILLER` | 设定模板后从网络定量向目标容器自动补货 |
| **物流辅助** | 网络符文 | Network Collect Rune | `NTW_EXPANSION_RUNE_COLLECT`（别名 `NTW_EXPANSION_COLLECT_RUNE`） | 绑定控制器后自动将玩家周围掉落物吸入网络，可随时开关 |

---

## 附录：全部 16 大分类速查表

对应 `networks/items.rs` 中的 `ItemCategory::ALL`（共 **16 类、318 项内置物品** + 纯生存入口 `NTW_CRAFTING_TABLE`）：

| 编号 | 分类枚举 | 中文名称 | 英文名称 | 物品数 | 代表组件 ID |
| :---: | :--- | :--- | :--- | :---: | :--- |
| 1 | `Materials` | 基础材料 | Materials | 12 | `NTW_SYNTHETIC_EMERALD_SHARD` .. `NTW_INTERDIMENSIONAL_PRESENCE` |
| 2 | `CoreNetwork` | 核心网络 | Core Network | 5 | `NTW_CONTROLLER`, `NTW_MONITOR`, `NTW_INPUT_ONLY_MONITOR`, `NTW_OUTPUT_ONLY_MONITOR`, `NTW_EXPANSION_SWITCHING_MONITOR` |
| 3 | `Bridges` | 网桥 | Bridges | 18 | `NTW_BRIDGE`, `NTW_EXPANSION_BRIDGE_ORDINAL`, 16 色网桥 |
| 4 | `Grids` | 网格终端 | Grids | 8 | `NTW_GRID`, `NTW_CRAFTING_GRID`, `NTW_EXPANSION_GRID_NEW_STYLE`, `NTW_EXPANSION_SMART_NETWORK_CRAFTING_GRID_NEW_STYLE` |
| 5 | `Storage` | 量子与单元存储 | Quantum & Cell Storage | 18 | `NTW_QUANTUM_STORAGE_0..14`, `NTW_EXPANSION_ADVANCED_QUANTUM_STORAGE`, `NTW_CELL`, `NTW_EXPANSION_SIMPLE_STORAGE_CHEST` |
| 6 | `Drawers` | 网络抽屉 | Networks Drawers | 26 | `NTW_EXPANSION_CARGO_STORAGE_UNIT_1..13` 及 `*_MODEL` |
| 7 | `CellNet` | 元件网络 | CellNet | 23 | `NTW_EXPANSION_CELL_1..15`, `*_INFINITY`, `*_VOID_CELL`, `*_CELL_DRIVE`, `*_ENDER_DRIVE`, `*_DRIVE_MONITOR` |
| 8 | `Transport` | 物品传输 | Item Transport | 61 | `NTW_IMPORT`, `NTW_EXPORT`, `NTW_GRABBER`, `NTW_PUSHER`, `NTW_TRASH`, `NTW_VACUUM`, `NTW_EXPANSION_LINE_TRANSFER*` |
| 9 | `Chain` | 链式传输 | Chain Transport | 9 | `NTW_EXPANSION_CHAIN_GRABBER`, `*_PUSHER`, `*_TRANSCEIVER`, 6 种 `NTW_EXPANSION_CHAIN_MODULE_*` |
| 10 | `Power` | 网络电力 | Network Power | 20 | `NTW_CAPACITOR_1..4`, `NTW_EXPANSION_CAPACITOR_5..6`, `NTW_POWER_OUTLET_1..2`, `*_LINE_POWER_OUTLET_1..11`, `NTW_POWER_DISPLAY` |
| 11 | `Wireless` | 无线传输 | Wireless | 3 | `NTW_NETWORK_WIRELESS_TRANSMITTER`, `NTW_EXPANSION_ADVANCED_WIRELESS_TRANSMITTER`, `NTW_NETWORK_WIRELESS_RECEIVER` |
| 12 | `Automation` | 蓝图与自动合成 | Blueprints & Auto Crafting | 73 | `NTW_CRAFTING_BLUEPRINT`, `NTW_RECIPE_ENCODER`, `NTW_EXPANSION_BLUEPRINT_DECODER`, `NTW_AUTO_CRAFTER*` 及 11 族专属产线 |
| 13 | `Assembly` | 装配自动化 | Assembly Automation | 6 | `NTW_EXPANSION_ASSEMBLY_CARD`, `*_WORKSHOP`, `*_DRIVE`, `*_MONITOR`, `*_OVERCLOCK_CORE`, `*_SMART_CORE` |
| 14 | `Management` | 网络管理 | Network Management | 6 | `NTW_EXPANSION_ITEM_FLOW_VIEWER`, `*_QUANTUM_MANAGER`, `*_DRAWER_MANAGER`, `*_CRAFTER_MANAGER`, `*_DUE_MACHINE`, `*_OFFSETTER` |
| 15 | `Workbenches` | 工作台与辅助机器 | Workbenches & Utilities | 6 (+1) | `NTW_CRAFTING_TABLE`, `NTW_EXPANSION_WORKBENCH`, `NTW_QUANTUM_WORKBENCH`, `NTW_EXPANSION_STORAGE_UPGRADE_TABLE` 等 |
| 16 | `Tools` | 网络工具 | Tools | 24 | `NTW_PROBE`, `NTW_CRAYON`, `NTW_CONFIGURATOR`, `NTW_WIRELESS_CONFIGURATOR`, `NTW_REMOTE*`, `NTW_RAKE_1..3` 等 |
