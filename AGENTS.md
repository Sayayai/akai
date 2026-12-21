# AGENTS.md

本文件定义 `Sayayai/akai` 仓库的目录格式、语言规范、零注释铁律以及编译测试流程。所有 Agent 与贡献者在修改代码前必须遵守。

## 1. 仓库结构与格式

```text
akai/
├── Cargo.toml
├── horizon-mod.toml
├── README.md
├── AGENTS.md
├── src/
│   ├── lib.rs
│   ├── commands.rs
│   ├── config.rs
│   ├── db.rs
│   ├── permissions.rs
│   ├── modules/mod.rs
│   └── util/
├── info/
├── quick_shulker/
├── quick_villager/
├── servux/
├── syncmatica/
├── teleport/
├── lang/
│   ├── zh_cn.toml
│   └── en_us.toml
├── scripts/
│   ├── e2e/
│   ├── tests/
│   ├── strip_comments.py
│   ├── setup-devbox-env.sh
│   ├── pack-hmod.sh
│   └── package-release-server.sh
├── skills/
│   ├── README.md
│   ├── mcpjava/SKILL.md
│   └── horizon/SKILL.md
├── archive/
├── .github/workflows/
└── .horizon/sdk/
```

约束：
- 新增功能模块需在 `src/modules/mod.rs` 注册，确保打包与原生 `libakai.so` 编译阶段能完整暂存目录。
- 禁止向仓库提交二进制构建产物、临时存档（`.mca`、`level.dat`）、`__pycache__/` 或 `.rej` 文件。
- 禁止手动修改 `.horizon/sdk/` 下的 SDK 文件。
- `archive/` 为历史归档目录，默认不参与编译。

## 2. 语言格式规范

- 文档（`README.md`、`AGENTS.md`、`skills/`）、PR 描述、GitHub Actions 工作流名称与步骤名统一使用**简体中文**；命令、路径、专有名词与代码符号保留英文。
- 代码标识符（模块名、类型名、函数名、变量名、常量名、测试名）统一使用**英文**，遵循各语言标准命名风格（Rust `snake_case` / `UpperCamelCase` / `SCREAMING_SNAKE_CASE`，Python `snake_case` / `PascalCase`）。
- 玩家可见文本（聊天提示、状态输出、物品 Lore）必须定义在 `lang/zh_cn.toml` 与 `lang/en_us.toml`，按客户端语言自适应输出，不得在业务逻辑中硬编码单语言提示。
- 发布版本号格式统一为纯 `x.x`（例如 `1.9`），不带 `v` 前缀。

## 3. 零注释规则（强制）

本仓库**禁止在任何代码与脚本文件中编写注释**：
- Rust（`.rs`）：禁止 `//`、`///`、`//!`、`/* ... */`、`/** ... */`。
- Python（`.py`）：禁止 `#` 注释以及独立模块/类/函数 docstring。
- Shell（`.sh`）：禁止 `#` 注释。

仅以下语法/运行时必需项允许保留：
- 文件首行 shebang（`#!/usr/bin/env bash`、`#!/usr/bin/env python3`）。
- Rust 属性语法（`#[...]`、`#![...]`）。
- 运行时字符串字面量内容（例如 `src/config.rs` 中生成默认 `akai.toml` 的模板字符串、测试断言字符串、TOML 资源文件）。

自检与清理命令：

```bash
python3 scripts/strip_comments.py --check
python3 scripts/strip_comments.py
```

提交任何代码变更前，必须保证 `python3 scripts/strip_comments.py --check` 返回 0。

## 4. 编译与测试

使用与 Horizon SDK ABI 锁定的 Rust 工具链（当前为 `1.99.1`）：

```bash
cargo +1.99.1 check --all-targets
cargo +1.99.1 test --lib
cargo +1.99.1 test --tests
```

Python 与测试地图自检：

```bash
python3 -m py_compile scripts/e2e/*.py
python3 scripts/e2e/build_test_map.py --self-test
python3 scripts/e2e/akai_fabric_mcp_e2e.py --self-test
```

涉及实机客户端启动、MCP 连接与端到端联调时，请查阅：
- `skills/mcpjava/SKILL.md`（Fabric 26.3 + `minecraft-mod-mcp` 客户端）
- `skills/horizon/SKILL.md`（Horizon 26.3 服务端与客户端 + `horizon-ctl mcp` / `horizon-server mcp`）
