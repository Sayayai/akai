#!/usr/bin/env bash
set -euo pipefail

# One-click runner for Akai Live-Server E2E Test Suite
# Usage:
#   ./run_akai_e2e.sh /path/to/horizon-linux-x86_64 /path/to/akai-src [extra args...]
# Example (with offscreen UI test):
#   ./run_akai_e2e.sh ./horizon-linux-x86_64 ./akai --with-offscreen --keep-work

if [[ $# -lt 2 ]]; then
  echo "Usage: $0 <horizon-bin-dir> <akai-src-dir> [extra akai_live_e2e.py flags]" >&2
  exit 2
fi

BIN_DIR="$1"
AKAI_SRC="$2"
shift 2

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

python3 "${SCRIPT_DIR}/akai_live_e2e.py" \
  --bin-dir "${BIN_DIR}" \
  --akai-src "${AKAI_SRC}" \
  "$@"
