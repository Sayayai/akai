#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUT_PATH="${1:-${ROOT_DIR}/dist/akai-0.1.0.hmod}"

mkdir -p "$(dirname "${OUT_PATH}")"

python3 - "${ROOT_DIR}" "${OUT_PATH}" <<'PY'
import os
import sys
import zipfile
from pathlib import Path

root = Path(sys.argv[1]).resolve()
out_path = Path(sys.argv[2]).resolve()

entries = []
for fixed in ("horizon-mod.toml", "Cargo.toml", "README.md"):
    p = root / fixed
    if not p.is_file():
        raise SystemExit(f"missing required manifest/doc file: {p}")
    entries.append((p, fixed))

src_dir = root / "src"
for path in sorted(src_dir.rglob("*")):
    if path.is_file() and path.suffix in {".rs", ".toml"}:
        rel = path.relative_to(root).as_posix()
        entries.append((path, rel))

with zipfile.ZipFile(out_path, "w", compression=zipfile.ZIP_DEFLATED) as zf:
    for abs_path, arcname in entries:
        zf.write(abs_path, arcname=arcname)

print(f"Packed {len(entries)} file(s) into {out_path}")
PY
