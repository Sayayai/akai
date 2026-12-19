#!/usr/bin/env bash
set -euo pipefail

# Package a self-contained, ready-to-run Horizon 26.3 + Akai native server tarball.
# Usage:
#   ./scripts/package-release-server.sh <version-tag> <arch: amd64|arm64> <horizon-server-dir> <server-sdk-dir> <out-tar-gz> [out-so-xz]
#
# The resulting archive contains NO Mojang/Minecraft jars or game assets.
# Server admins simply import their prepared 26.3 resources and run ./start.sh.

if [[ $# -lt 5 ]]; then
  echo "Usage: $0 <version-tag> <amd64|arm64> <horizon-server-dir> <server-sdk-dir> <out-tar-gz> [out-so-xz]" >&2
  exit 2
fi

TAG="$1"
ARCH="$2"
HORIZON_SRV_DIR="$3"
SERVER_SDK_DIR="$4"
OUT_TAR="$5"
OUT_SO_XZ="${6:-}"

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BUNDLE_NAME="akai-server-${TAG}-linux-${ARCH}"
WORK_DIR="$(mktemp -d /tmp/akai-pkg-XXXXXX)"
trap 'rm -rf "${WORK_DIR}"' EXIT

BUNDLE_DIR="${WORK_DIR}/${BUNDLE_NAME}"
STAGE_DIR="${STAGE_DIR:-${WORK_DIR}/stage}"
mkdir -p "${BUNDLE_DIR}" "${STAGE_DIR}"

# 1. Build Akai native server engine (horizon-engine + libakai.so + native-mods.json + runtime *.so + horizon-native-mods/akai)
python3 - "${REPO_ROOT}" "${SERVER_SDK_DIR}" "${BUNDLE_DIR}" "${STAGE_DIR}" << 'PY'
import sys
from pathlib import Path
sys.path.insert(0, str(Path(sys.argv[1]) / "scripts" / "e2e"))
import akai_live_e2e

engine = akai_live_e2e.build_native_server_engine(
    Path(sys.argv[1]).resolve(),
    Path(sys.argv[2]).resolve(),
    Path(sys.argv[3]).resolve(),
    stage_root=Path(sys.argv[4]).resolve(),
)
print(f"[pkg] Built native server engine: {engine}")
PY

# 2. Add horizon-server supervisor, horizon-prepare, exporter data, and licenses beside horizon-engine.
# Because horizon-engine sits right beside horizon-server, server.toml works with default `engine.path = ""`
# (no hardcoded absolute paths; the folder is completely relocatable).
for f in horizon-server horizon-prepare research-lock.json LICENSE THIRD_PARTY_NOTICES.md BUILD_INFO.txt; do
  if [[ -f "${HORIZON_SRV_DIR}/${f}" ]]; then
    cp -a "${HORIZON_SRV_DIR}/${f}" "${BUNDLE_DIR}/${f}"
  fi
done
for d in mods exporters LICENSES; do
  if [[ -d "${HORIZON_SRV_DIR}/${d}" ]]; then
    cp -a "${HORIZON_SRV_DIR}/${d}" "${BUNDLE_DIR}/${d}"
  fi
done
chmod +x "${BUNDLE_DIR}/horizon-server" "${BUNDLE_DIR}/horizon-engine"
[[ -f "${BUNDLE_DIR}/horizon-prepare" ]] && chmod +x "${BUNDLE_DIR}/horizon-prepare"

# 3. Include a one-click start.sh helper
cat > "${BUNDLE_DIR}/start.sh" << 'EOF'
#!/usr/bin/env bash
set -euo pipefail

DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ulimit -s unlimited 2>/dev/null || true

if [[ ! -d "${DIR}/resources" ]]; then
  cat >&2 << 'MSG'
[Akai Server] 未找到游戏资源目录: ./resources
请先导入你已准备好的 Minecraft 26.3 资源目录（由 Horizon 启动器或 horizon-prepare 导出）：
  ./horizon-server --dir . import-resources /path/to/26.3-resources
或直接将准备好的 26.3 资源目录复制/软链为当前目录下的 resources/，然后再运行 ./start.sh。
MSG
  exit 1
fi

if [[ ! -f "${DIR}/server.toml" ]]; then
  echo "[Akai Server] 首次启动，正在初始化 server.toml（请按提示确认 EULA 与端口配置）..."
  "${DIR}/horizon-server" --dir "${DIR}" init
fi

exec "${DIR}/horizon-server" --dir "${DIR}" run "$@"
EOF
chmod +x "${BUNDLE_DIR}/start.sh"

# 4. 生成中文开服说明
cat > "${BUNDLE_DIR}/README-SERVER.txt" << 'EOF'
Akai 原生定制服务端整合包（__TAG__ / linux-__ARCH__）
==================================================

本整合包包含 Horizon 26.3 专用服务端与预编译好的 Akai 纯服务端模组
（快捷盒子、快捷村民含内置头颅纹理、传送套件、Tab 信息栏、Servux 协议、Syncmatica 共享投影），
开箱即用，目标服务器无需安装 Rust，玩家客户端无需安装任何模组。

内置工具说明
------------
- ./horizon-server   服务端管理与启动器（init / run / start / stop / cmd / import-resources）
- ./horizon-engine   已内置 Akai 模组（libakai.so）的定制服务端引擎
- ./horizon-prepare  游戏数据导入工具（配合 research-lock.json 与 mods/ 导出 26.3 资源）
- ./start.sh         一键开服脚本

3 步快速开服
------------
1. 导入你自己的 Minecraft 26.3 游戏资源：

   方式 A（已有 Horizon 启动器或桌面端准备好的 26.3 资源目录）：
     ./horizon-server --dir . import-resources /path/to/26.3-resources

   方式 B（在本机使用 Java 25 与你自己的正版 26.3 文件直接导出）：
     ./horizon-prepare --prepare --root . --output ./resources --server-jar /path/to/server.jar --minecraft-dir /path/to/.minecraft

   （也可以直接将准备好的 26.3 资源目录复制或软链为当前目录下的 ./resources。）

2. 初始化服务器配置（仅首次需要）：

     ./horizon-server --dir . init

   （直接运行 ./start.sh 也会在首次启动时自动引导初始化。）

3. 启动服务器：

     ./start.sh

   启动后 Akai 会自动加载，并生成全中文注释配置文件 config/akai.toml（各模块支持独立开关，
   玩家提示与村民交易描述自动跟随玩家客户端语言）与 SQLite WAL 数据库 world/data.db。
   可在后台使用 /akai status 查看状态、/akai reload 热重载。

许可证与声明
------------
- Akai 模组源码采用 MIT License 开源（https://github.com/Sayayai/akai）。
- 本整合包包含 Horizon 服务端组件（LGPL-3.0，源码仓库：https://github.com/horizon-rust/horizon），
  完整许可文本与第三方声明见同目录下的 LICENSE 与 THIRD_PARTY_NOTICES.md。
- 本整合包不包含任何 Mojang / Minecraft 游戏资产。
- NOT AN OFFICIAL MINECRAFT PRODUCT. NOT APPROVED BY OR ASSOCIATED WITH MOJANG OR MICROSOFT.
EOF
sed -i "s/__TAG__/${TAG}/g; s/__ARCH__/${ARCH}/g" "${BUNDLE_DIR}/README-SERVER.txt"

mkdir -p "$(dirname "${OUT_TAR}")"
tar -czf "${OUT_TAR}" -C "${WORK_DIR}" "${BUNDLE_NAME}"
echo "[pkg] Created ${OUT_TAR} ($(du -h "${OUT_TAR}" | cut -f1))"

if [[ -n "${OUT_SO_XZ}" ]]; then
  if [[ ! -f "${BUNDLE_DIR}/libakai.so" ]]; then
    echo "[pkg] ERROR: expected ${BUNDLE_DIR}/libakai.so not found" >&2
    exit 1
  fi
  RAW_SO="${WORK_DIR}/libakai.so"
  cp -a "${BUNDLE_DIR}/libakai.so" "${RAW_SO}"
  RAW_SIZE="$(du -h "${RAW_SO}" | cut -f1)"

  if command -v strip >/dev/null 2>&1; then
    strip --strip-unneeded "${RAW_SO}"
  fi
  STRIPPED_SIZE="$(du -h "${RAW_SO}" | cut -f1)"

  mkdir -p "$(dirname "${OUT_SO_XZ}")"
  xz -9e -T0 -c "${RAW_SO}" > "${OUT_SO_XZ}"
  XZ_SIZE="$(du -h "${OUT_SO_XZ}" | cut -f1)"

  SO_BASENAME="$(basename "${OUT_SO_XZ}")"
  (cd "$(dirname "${OUT_SO_XZ}")" && sha256sum "${SO_BASENAME}" > "${SO_BASENAME}.sha256")
  echo "[pkg] Created ${OUT_SO_XZ} (raw=${RAW_SIZE}, stripped=${STRIPPED_SIZE}, xz-9e=${XZ_SIZE})"
  echo "[pkg] Created ${OUT_SO_XZ}.sha256: $(cat "${OUT_SO_XZ}.sha256")"
fi
