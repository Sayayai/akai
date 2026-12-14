# Akai (`akai`)

面向 Horizon（Minecraft 26.3）的纯服务端一站式 Rust `[native]` 综合模组。基于 `horizon-mod-api`（`api = "0.2"`）构建，内置本地 SQLite（`rusqlite` WAL 模式）、支持热重载的中文注释 TOML 配置文件，以及默认简体中文（`zh_cn` / `en_us`）多语言提示。

## 功能模块

1. **快捷盒子（QuickShulker / `modules::quick_shulker`）**：支持手持右键与背包内点击直接打开 17 种潜影盒、末影箱以及 7 种原版工作站（工作台、切石机、织布机、铁砧含 12% 损耗、砂轮、制图台、锻造台）；内置虚拟箱子状态机、源槽位锁定防刷、嵌套防护与生存模式打包收纳。
2. **快捷村民（QuickVillager / `modules::quick_villager`）**：支持潜行空手右键将村民、僵尸村民（保留治愈记录）与流浪商人收入背包并再次放置；内置 Mojang 官方皮肤头颅（村民 / 僵尸村民 / 流浪商人），支持图书管理员交易 Lore 展示、船/矿车直接放置与原子化回滚保护。
3. **传送套件（Teleport Suite / `modules::teleport`）**：完整支持 `/tpa`、`/tpahere`、`/tpaccept`（`/tpyes`）、`/tpdeny`（`/tpno`）、`/tpacancel`、`/tptoggle`、`/home`（`/sethome`、`/delhome`、`/homes`）、`/warp`（`/setwarp`、`/delwarp`、`/warps`）、`/rtp` 与 `/back`（`/deathback`）；支持移动/受击取消预热、传送后无敌保护（攻击取消）、SQLite WAL 持久化存储与 `PositionCache` Tab 自动补全。
4. **Servux 协议（`modules::servux`）**：服务端原生兼容 `servux:structures`、`servux:entity_data`（含玩家背包/末影箱隐私权限门控）、`servux:hud_metadata`（出生点、权限控制的种子、天气、TPS 与 8 类生物上限监控）、`servux:litematics`（区块实体批量同步与创造/权限粘贴）及 `servux:tweaks`，支持 `PacketSplitter` 分片传输。
5. **Syncmatica 协议（`modules::syncmatica`）**：完整兼容 `syncmatica:main` 18 个子通道（`VersionHandshakeServer`、`FeatureSet` 协商、16 KiB 停等式 `.litematic` 传输、双 MD5 UUIDv3 校验、单人配额、修改锁、原子化 `placements.json` + `.bak` 持久化）。

## 快速开服（推荐：直接下载预编译发布包）

前往本仓库的 **GitHub Releases** 页面，按服务器 CPU 架构下载对应的发布包：

- `akai-server-<版本>-linux-amd64.tar.gz`（x86_64 服务器）
- `akai-server-<版本>-linux-arm64.tar.gz`（ARM64 服务器，如树莓派 / 鲲鹏 / AWS Graviton）

压缩包内已内置：

- `horizon-server`：Horizon 服务端主程序
- `horizon-engine`、`libakai.so`、`native-mods.json`、`horizon-native-mods/akai/` 与运行时库：预装并自动加载的 Akai 原生服务端引擎（零硬编码路径）
- `horizon-prepare`：官方游戏资源导出工具（发布包不含 Mojang 游戏文件，请使用此工具从正版资源导出）

### 开服步骤

1. 解压发布包并进入目录：
   ```bash
   tar -xzf akai-server-<版本>-linux-amd64.tar.gz
   cd akai-server-<版本>-linux-amd64
   ```
2. 导入 Minecraft 26.3 游戏资源（若已有导出好的 26.3 资源目录，也可直接通过 `--resources <路径>` 指定）：
   ```bash
   ./horizon-prepare --root .
   ```
3. 初始化服务器配置并同意 EULA：
   ```bash
   ./horizon-server init --eula --port 25565 --yes
   ```
4. 启动服务器（会自动加载 Akai 并生成中文注释配置文件 `config/akai.toml`）：
   ```bash
   ./horizon-server run
   ```

> **云编译发布**：推送 `v*` 标签（例如 `git tag v0.1 && git push origin v0.1`）或在 GitHub Actions 手动触发「编译并发布 Akai 原生服务端」，将自动编译 `linux-amd64` 与 `linux-arm64` 双架构开服包并上传到 GitHub Releases。

## 配置文件与数据存储

- **主配置文件**：`<服务端目录>/config/akai.toml` —— 首次启动自动生成带中文注释的默认配置，支持 `/akai reload` 或原版 `/reload` 热重载；若配置文件语法错误，会自动保留当前内存中的有效配置不中断服务。
- **数据库文件**：`<世界目录>/data.db`（可在 `[general].database_path` 自定义）—— SQLite WAL 模式，包含 `players`、`homes`、`warps`、`cooldowns` 表（`PRAGMA user_version = 1`）。
- **Syncmatica 投影存储**：`<服务端目录>/syncmatics/<hash>.litematic` 与 `<世界目录>/syncmatica/placements.json`。

## 指令与权限

- **管理指令**：`/akai status`（`akai.admin`）、`/akai reload`（`akai.reload`）、`/akai syncmatica list`（`akai.admin`）、`/akai syncmatica delete <id>`（`akai.syncmatica.delete.any`）
- **玩家互传**：`/tpa`、`/tpahere`、`/tpaccept`（`/tpyes`）、`/tpdeny`（`/tpno`）、`/tpacancel`、`/tptoggle`（`akai.tpa.*`）
- **家系统**：`/home [名称|tp|set|delete|list]`、`/sethome`、`/delhome`、`/homes`（`akai.home.*`）
- **地标系统**：`/warp [名称|tp|set|delete|edit|list]`、`/setwarp`、`/delwarp`、`/warps`（`akai.warp.*`）
- **随机传送与返回**：`/rtp [世界] [玩家]`（`akai.rtp.*`）、`/back`（`akai.back.*`）、`/deathback`（`akai.back.death`）

## 源码打包 `.hmod`

仅打包纯源码 `.hmod` 归档（仅包含 `horizon-mod.toml`、`Cargo.toml`、`README.md` 与 `src/**/*.{rs,toml}`）：

```bash
./scripts/pack-hmod.sh dist/akai-0.1.0.hmod
```

## 本地实机 E2E 测试（全部 5 个模块）

1. **准备开发环境**（幂等脚本；云端环境亦通过 `.agents/environment.json` 自动配置）：
   ```bash
   bash scripts/setup-devbox-env.sh
   ```
2. **运行 Rust 单元与集成测试**：
   ```bash
   cargo +1.99.1 test
   ```
3. **运行全量 5 模块实机 `horizon-server` E2E 测试**（涵盖服务端冒烟/SQLite WAL/热重载、Servux 5 通道 + Syncmatica 实机 TCP 协议 777、双客户端传送 + 快捷村民/僵尸村民拾取、以及 `--offscreen` 快捷盒子防刷/防嵌套/工作站测试）：
   ```bash
   ulimit -s unlimited
   xvfb-run -a python3 scripts/e2e/akai_live_e2e.py \
     --bin-dir /tmp/horizon-bin/horizon-linux-x86_64 \
     --akai-src . \
     --server-sdk /tmp/horizon-server-sdk \
     --resources /tmp/horizon-src/.local/horizon-client/26.3 \
     --with-offscreen \
     --report e2e-report.json \
     --log-out e2e-server.log
   ```
   （若已编译好原生引擎，可用 `--native-engine /path/to/horizon-engine` 替代 `--server-sdk` 以复用缓存。）

## 开源许可证与声明

- **Akai 源码许可证**：本项目源码采用 [MIT License](LICENSE) 开源。
- **预编译服务端发布包说明**：GitHub Releases 提供的预编译开服整合包二次分发了 [Horizon](https://github.com/horizon-rust/horizon) 服务端运行时组件（以 **LGPL-3.0** 协议授权），整合包内均完整附带对应的 `LICENSE` 与 `THIRD_PARTY_NOTICES.md` 文件，不包含任何 Mojang / Minecraft 游戏资产。
- **非官方免责声明**：本软件为社区开源项目，并非 Minecraft 官方产品，未获得 Mojang 或 Microsoft 的批准，亦与 Mojang 或 Microsoft 无任何关联。

> NOT AN OFFICIAL MINECRAFT PRODUCT. NOT APPROVED BY OR ASSOCIATED WITH MOJANG OR MICROSOFT.

