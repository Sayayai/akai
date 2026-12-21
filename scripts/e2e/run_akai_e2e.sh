#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/../.." && pwd)"

exec python3 "${SCRIPT_DIR}/akai_fabric_mcp_e2e.py" \
  --akai-src "${REPO_ROOT}" \
  "$@"
