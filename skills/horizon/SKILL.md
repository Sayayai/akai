---
name: horizon
description: 启动 Horizon 26.3 服务端与客户端，通过 horizon-server mcp、horizon-ctl mcp 或 mcpcli 连接 MCP 并执行实机端到端测试。
---

# horizon：Horizon 26.3 服务端与客户端启动、连接与测试

## 1. 环境准备

- 先执行仓库幂等安装脚本（自动配置 Rust `1.99.1`、`.horizon/sdk/api`、`/tmp/horizon-bin/horizon-linux-x86_64`、`/tmp/horizon-server-sdk`、Lavapipe 与 Xvfb）：

```bash
bash scripts/setup-devbox-env.sh
```

- 常用路径变量：

```bash
export HORIZON_BIN_DIR="/tmp/horizon-bin/horizon-linux-x86_64"
export HORIZON_SERVER_SDK="/tmp/horizon-server-sdk"
export HORIZON_RESOURCES_DIR="/tmp/horizon-src/.local/horizon-client/26.3"
export VK_ICD_FILENAMES="/usr/share/vulkan/icd.d/lvp_icd.json"
export HORIZON_NO_AUDIO=1
export HORIZON_LAUNCHER_NO_SELF_UPDATE=1
export HORIZON_TELEMETRY_URL=off
```

## 2. 启动 Horizon 服务端并暴露 MCP

初始化并启动离线测试服：

```bash
"${HORIZON_BIN_DIR}/horizon-server" --dir /tmp/horizon-srv init \
  --eula --world world --port 25565 --no-whitelist --offline --yes

"${HORIZON_BIN_DIR}/horizon-server" --dir /tmp/horizon-srv start
"${HORIZON_BIN_DIR}/horizon-server" --dir /tmp/horizon-srv status --json
"${HORIZON_BIN_DIR}/horizon-server" --dir /tmp/horizon-srv cmd "akai status"
```

启动服务端 stdio MCP（供管理、日志、玩家、白名单、备份、设置与重启）：

```bash
"${HORIZON_BIN_DIR}/horizon-server" --dir /tmp/horizon-srv mcp
```

## 3. 启动 Horizon 客户端并开启控制 Socket / MCP

无头环境先起 Xvfb，再带 `--control` 启动客户端：

```bash
Xvfb :121 -screen 0 1280x720x24 -nolisten tcp &
export DISPLAY=:121
export HORIZON_CONTROL=/tmp/horizon-control.sock

"${HORIZON_BIN_DIR}/horizon-client" \
  --resources "${HORIZON_RESOURCES_DIR}" \
  --game-dir /tmp/horizon-client-dir \
  --server 127.0.0.1:25565 \
  --name HorizonTester \
  --width 1280 --height 720 \
  --control \
  --control-socket "${HORIZON_CONTROL}"
```

也可以直接用 `horizon-ctl` 托管启动或操控已运行客户端：

```bash
"${HORIZON_BIN_DIR}/horizon-ctl" --socket "${HORIZON_CONTROL}" wait-ready
"${HORIZON_BIN_DIR}/horizon-ctl" --socket "${HORIZON_CONTROL}" state
"${HORIZON_BIN_DIR}/horizon-ctl" --socket "${HORIZON_CONTROL}" inventory
"${HORIZON_BIN_DIR}/horizon-ctl" --socket "${HORIZON_CONTROL}" command "akai status"
"${HORIZON_BIN_DIR}/horizon-ctl" --socket "${HORIZON_CONTROL}" menu
"${HORIZON_BIN_DIR}/horizon-ctl" --socket "${HORIZON_CONTROL}" screenshot /tmp/horizon.png
```

启动客户端 stdio MCP（每个 `horizon-ctl` 命令映射为一个 MCP 工具）：

```bash
"${HORIZON_BIN_DIR}/horizon-ctl" --socket "${HORIZON_CONTROL}" mcp
```

## 4. 通过 `mcpcli` / MCP 客户端连接

在 `mcp.json` 中同时注册 Horizon 服务端 MCP 与客户端 MCP：

```json
{
  "mcpServers": {
    "horizon-server": {
      "command": "/tmp/horizon-bin/horizon-linux-x86_64/horizon-server",
      "args": ["--dir", "/tmp/horizon-srv", "mcp"]
    },
    "horizon-client": {
      "command": "/tmp/horizon-bin/horizon-linux-x86_64/horizon-ctl",
      "args": ["--socket", "/tmp/horizon-control.sock", "mcp"]
    }
  }
}
```

使用 `mcpcli` 验证连接与调用：

```bash
mcpcli --config mcp.json list-tools horizon-server
mcpcli --config mcp.json list-tools horizon-client
mcpcli --config mcp.json call horizon-client state '{}'
mcpcli --config mcp.json call horizon-client command '{"command":"akai status"}'
mcpcli --config mcp.json call horizon-client inventory '{}'
```

## 5. 运行 Akai 实机 E2E 测试

```bash
ulimit -s unlimited
xvfb-run -a python3 scripts/e2e/akai_live_e2e.py \
  --bin-dir "${HORIZON_BIN_DIR}" \
  --akai-src . \
  --server-sdk "${HORIZON_SERVER_SDK}" \
  --resources "${HORIZON_RESOURCES_DIR}" \
  --with-offscreen \
  --report e2e-report.json \
  --log-out e2e-server.log
```

若已编译好原生 `horizon-engine` 与 `libakai.so`，可将 `--server-sdk` 替换为 `--native-engine /path/to/horizon-engine` 复用缓存。

## 6. 测试后检查与常见问题

- 检查服务端日志中是否出现 `a native mod's command was left out`（Horizon Brigadier 贪婪参数必须使用 `[args:text]`，而非 `[args:greedy_string]`）。
- `horizon-ctl` 退出码说明：`0` 成功、`1` 游戏返回错误、`2` 用法错误、`3` 无法连接或启动游戏、`4` 开启了 No AI、`5` `--api` 协议版本不匹配。
- 测试完成后务必清理无头进程与临时文件，避免残留锁或 socket 文件影响下次测试。
