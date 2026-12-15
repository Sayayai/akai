#!/usr/bin/env bash
set -euo pipefail

# One-click runner for Akai Local Live E2E Test Suite
# Drives real Horizon 26.3 + Akai native server on the Void Test Island
# against real Fabric 26.3 + MaLiLib + MiniHUD + Litematica + Syncmatica
# via `minecraft-mod-mcp` (replaces legacy Rust headless client).
#
# Usage:
#   ./scripts/e2e/run_akai_e2e.sh [extra akai_fabric_mcp_e2e.py flags]
#
# Common examples:
#   # Run offline self-test (no Mojang files required):
#   ./scripts/e2e/run_akai_e2e.sh --self-test
#
#   # Run full live Fabric 26.3 + Masa + MCP test under Xvfb:
#   ./scripts/e2e/run_akai_e2e.sh \
#     --bin-dir /path/to/horizon-linux-x86_64 \
#     --server-sdk /path/to/horizon-server-sdk \
#     --resources-dir /path/to/26.3-resources \
#     --java /path/to/jdk25/bin/java \
#     --headless-xvfb

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/../.." && pwd)"

exec python3 "${SCRIPT_DIR}/akai_fabric_mcp_e2e.py" \
  --akai-src "${REPO_ROOT}" \
  "$@"
