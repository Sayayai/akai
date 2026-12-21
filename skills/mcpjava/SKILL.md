---
name: mcpjava
description: 启动 Minecraft Java Edition 26.3 + Fabric + Masa 模组客户端（minecraft-mod-mcp），通过 npx/mcpcli 或 HTTP API 连接 MCP 并执行实机端到端测试。
---

# mcpjava：Fabric 26.3 + `minecraft-mod-mcp` 启动、连接与测试

## 1. 环境准备

- JDK 25（例如 `/tmp/jdk25/bin/java`）
- Node.js / `npx`（推荐隔离 npm 前缀与缓存，避免容器 `/usr/local/lib` 权限或缺失错误）
- 无头显示与软渲染：`xvfb`、`mesa-vulkan-drivers`、`libgl1-mesa-dri`、`libglx-mesa0`、`libglfw3`、`xdotool`
- Fabric 26.3 模组（由 `scripts/e2e/akai_fabric_mcp_e2e.py` 自动下载缓存）：
  - `fabric-api`
  - `malilib`
  - `minihud`
  - `litematica`
  - `syncmatica`
  - `minecraft-mcp-26.3-fabric-*.jar`

```bash
mkdir -p /tmp/npm-prefix/lib /tmp/npm-cache
export NPM_CONFIG_PREFIX=/tmp/npm-prefix
export NPM_CONFIG_CACHE=/tmp/npm-cache
```

## 2. 启动无头显示与客户端

```bash
Xvfb :120 -screen 0 1280x720x24 -nolisten tcp &
export DISPLAY=:120
export LIBGL_ALWAYS_SOFTWARE=1
export GALLIUM_DRIVER=llvmpipe
export MESA_GL_VERSION_OVERRIDE=4.6
export SDL_VIDEO_X11_XINPUT2=0

export MC_MCP_PORT=9877
export MC_MCP_TOKEN="replace-with-random-token"
export MC_MCP_REMOTE_CONTROL=1
export MC_MCP_BACKGROUND_INPUT=0

npx -y minecraft-mod-mcp auth offline TestPlayer
npx -y minecraft-mod-mcp launch 26.3 \
  --loader fabric \
  --mc-dir /tmp/mc-dir \
  --java /tmp/jdk25/bin/java \
  --memory 2048 --min-memory 512 \
  --width 1280 --height 720 \
  --server 127.0.0.1 --server-port 25565 \
  --port "$MC_MCP_PORT" \
  --jvm-args "-Dmcp.port=$MC_MCP_PORT -Dmcp.remote_control=true"
```

## 3. 连接 MCP（HTTP API 与 `mcpcli`）

### 方式 A：直接调用模组 HTTP API

```bash
curl -fsS -H "Authorization: Bearer $MC_MCP_TOKEN" \
  "http://127.0.0.1:${MC_MCP_PORT}/api/status"

curl -fsS -X POST \
  -H "Authorization: Bearer $MC_MCP_TOKEN" \
  -H "Content-Type: application/json" \
  -d '{"cmd":"get_player_info"}' \
  "http://127.0.0.1:${MC_MCP_PORT}/api/cmd"

curl -fsS -X POST \
  -H "Authorization: Bearer $MC_MCP_TOKEN" \
  -H "Content-Type: application/json" \
  -d '{"cmd":"execute_command","command":"akai status"}' \
  "http://127.0.0.1:${MC_MCP_PORT}/api/cmd"

curl -fsS -H "Authorization: Bearer $MC_MCP_TOKEN" \
  "http://127.0.0.1:${MC_MCP_PORT}/api/screenshot"
```

### 方式 B：通过 `mcpcli` / MCP 客户端（stdio）连接

将 `minecraft-mod-mcp` 作为 stdio MCP Server 配置到 `mcpcli` 或任意支持 MCP 的客户端：

```json
{
  "mcpServers": {
    "mcpjava": {
      "command": "npx",
      "args": ["-y", "minecraft-mod-mcp"],
      "env": {
        "MC_MCP_PORT": "9877",
        "MC_MCP_TOKEN": "replace-with-random-token",
        "MC_MCP_REMOTE_CONTROL": "1",
        "NPM_CONFIG_PREFIX": "/tmp/npm-prefix",
        "NPM_CONFIG_CACHE": "/tmp/npm-cache"
      }
    }
  }
}
```

如果使用支持直连命令的 `mcpcli`：

```bash
mcpcli --config mcp.json list-tools mcpjava
mcpcli --config mcp.json call mcpjava get_player_info '{}'
mcpcli --config mcp.json call mcpjava execute_command '{"command":"akai status"}'
```

## 4. 一键实机 E2E 测试

仓库已内置完整的虚空测试岛与 Fabric+Masa+MCP 联调脚本：

```bash
python3 scripts/e2e/akai_fabric_mcp_e2e.py --self-test

./scripts/e2e/run_akai_e2e.sh \
  --bin-dir /tmp/horizon-bin/horizon-linux-x86_64 \
  --server-sdk /tmp/horizon-server-sdk \
  --resources-dir /tmp/horizon-src/.local/horizon-client/26.3 \
  --java /tmp/jdk25/bin/java \
  --headless-xvfb
```

## 5. 测试后检查与常见问题

- 必须同时检查客户端 `<mc-dir>/logs/latest.log` 的 `[CHAT]` 行与服务端 `server-stdout.log`，确认无 `Unknown or incomplete command`、无裸 i18n key、无 `open_menu` 异常或 panic。
- 打开箱子或虚拟菜单后必须先 `close_screen`，再发送下一条聊天指令，否则指令会被打开的界面吞掉。
- Minecraft 26.3 使用 SDL3，若模拟输入不稳定，可配合 `xdotool`（见 `scripts/e2e/akai_fabric_mcp_e2e.py` 中的 `X11InputDriver`）向 `$DISPLAY` 发送真实按键与点击。
- 容器内遇到 `npx` 报 `/usr/local/lib` `ENOENT`，确认已设置 `NPM_CONFIG_PREFIX` 与 `NPM_CONFIG_CACHE`。
