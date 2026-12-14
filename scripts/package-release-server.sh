#!/usr/bin/env bash
set -euo pipefail

# Package a self-contained, ready-to-run Horizon 26.3 + Akai native server tarball.
# Usage:
#   ./scripts/package-release-server.sh <version-tag> <arch: amd64|arm64> <horizon-server-dir> <server-sdk-dir> <out-tar-gz>
#
# The resulting archive contains NO Mojang/Minecraft jars or game assets.
# Server admins simply import their prepared 26.3 resources and run ./start.sh.

if [[ $# -lt 5 ]]; then
  echo "Usage: $0 <version-tag> <amd64|arm64> <horizon-server-dir> <server-sdk-dir> <out-tar-gz>" >&2
  exit 2
fi

TAG="$1"
ARCH="$2"
HORIZON_SRV_DIR="$3"
SERVER_SDK_DIR="$4"
OUT_TAR="$5"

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

# 4. Include concise quick-start guide
cat > "${BUNDLE_DIR}/README-SERVER.txt" << 'EOF'
Akai Native Server Bundle (__TAG__ / linux-__ARCH__)
==================================================

This bundle contains Horizon 26.3 dedicated server binaries with the Akai server-side
mod (QuickShulker, QuickVillager, Teleport Suite, Servux, Syncmatica) pre-compiled
and wired in. No Rust toolchain or client mods are required to run.

Included Tools
--------------
- ./horizon-server   Dedicated server supervisor & CLI (init / run / start / stop / cmd)
- ./horizon-engine   Native server engine with Akai pre-compiled (libakai.so)
- ./horizon-prepare  Data importer to prepare Minecraft 26.3 resources from your own copy
- ./start.sh         One-click server launcher

Quick Start (3 Steps)
---------------------
1. Prepare or import Minecraft 26.3 resources from your own copy of Minecraft Java Edition:

   Option A (already prepared on desktop / Horizon Launcher):
     ./horizon-server --dir . import-resources /path/to/26.3-resources

   Option B (prepare directly on this machine with Java 25 + your 26.3 jars):
     ./horizon-prepare --prepare --root . --output ./resources --server-jar /path/to/server.jar --minecraft-dir /path/to/.minecraft

   (Alternatively, copy or symlink your prepared 26.3 folder to ./resources.)

2. Initialize server settings (first time only):

     ./horizon-server --dir . init

   (Or run ./start.sh, which runs init automatically on first start.)

3. Start the server:

     ./start.sh

   Akai loads automatically on startup, creates config/akai.toml (default zh_cn)
   and world/data.db (SQLite WAL), and exposes /akai status & /akai reload.
EOF
sed -i "s/__TAG__/${TAG}/g; s/__ARCH__/${ARCH}/g" "${BUNDLE_DIR}/README-SERVER.txt"

mkdir -p "$(dirname "${OUT_TAR}")"
tar -czf "${OUT_TAR}" -C "${WORK_DIR}" "${BUNDLE_NAME}"
echo "[pkg] Created ${OUT_TAR} ($(du -h "${OUT_TAR}" | cut -f1))"
