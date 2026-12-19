#!/usr/bin/env bash
set -euo pipefail

# One-click runner for Akai NetworksExpansion Local Live E2E Test Suite
# Drives real Horizon 26.3 + Akai native server on the NetworksExpansion Lab
# Void Test Island against Fabric 26.3 + `minecraft-mod-mcp`
# (`minecraft-mcp-26.3-fabric-v0.4.40.jar`).
#
# Usage:
#   ./scripts/e2e/run_networks_e2e.sh [extra networks_mcp_e2e.py flags]
#
# Common examples:
#   # Run offline self-test (no Mojang files required, verifies all 7 zones & /networks craft):
#   ./scripts/e2e/run_networks_e2e.sh --self-test
#
#   # Run only Zone 7 survival crafting & workbench arena checks in live mode:
#   ./scripts/e2e/run_networks_e2e.sh --zones survival_crafting_arena --only survival_craft --headless-xvfb
#
#   # Run full live Fabric 26.3 + minecraft-mod-mcp test under Xvfb:
#   ./scripts/e2e/run_networks_e2e.sh \
#     --bin-dir /path/to/horizon-linux-x86_64 \
#     --server-sdk /path/to/horizon-server-sdk \
#     --resources-dir /path/to/26.3-resources \
#     --java /path/to/jdk25/bin/java \
#     --headless-xvfb

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/../.." && pwd)"

exec python3 "${SCRIPT_DIR}/networks_mcp_e2e.py" \
  --akai-src "${REPO_ROOT}" \
  "$@"
