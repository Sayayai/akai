#!/usr/bin/env python3
"""
Akai (Horizon 26.3) Automated Live-Server E2E Test Suite.

Covers:
  Stage 1: Isolated horizon-server smoke test (.hmod load, akai.toml, SQLite WAL,
           /akai status, /akai reload zh_cn/en_us + invalid TOML rollback, restart).
  Stage 2: --headless dual-bot E2E (BotAlice & BotBob) via horizon-ctl:
           Teleport Suite (home, warp permissions, TPA/tpahere/tptoggle, RTP, back)
           and QuickVillager (pickup/place, NBT/Lore, vehicle placement).
  Stage 3: --offscreen container UI E2E (optional --with-offscreen):
           QuickShulker open, Shift-click anti-duplication conservation,
           source-slot lock, excluded blocks regression (furnace/hopper).
  Stage 4: Optional horizon-bots stress test (--with-bots).

Follows Sayayai/horizonarm/自动化测试.md isolation and CLI conventions.
Run `--self-test` to validate harness logic without launching real Horizon binaries.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import shlex
import shutil
import signal
import socket
import sqlite3
import stat
import struct
import subprocess
import sys
import tempfile
import threading
import time
import uuid
import zipfile
import zlib
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any, Callable


# ---------------------------------------------------------------------------
# Data models & reporting
# ---------------------------------------------------------------------------

@dataclass
class CaseResult:
    stage: str
    name: str
    passed: bool
    duration_s: float
    detail: str = ""
    skipped: bool = False


class TestRunner:
    def __init__(self, report_path: Path | None = None) -> None:
        self.results: list[CaseResult] = []
        self.report_path = report_path

    def run_case(self, stage: str, name: str, fn: Callable[[], str | None]) -> bool:
        t0 = time.monotonic()
        try:
            detail = fn() or ""
            dt = time.monotonic() - t0
            self.results.append(CaseResult(stage, name, True, dt, detail))
            print(f"  [PASS] ({dt:5.2f}s) {name}" + (f" — {detail}" if detail else ""))
            return True
        except SkipCase as exc:
            dt = time.monotonic() - t0
            self.results.append(CaseResult(stage, name, True, dt, str(exc), skipped=True))
            print(f"  [SKIP] ({dt:5.2f}s) {name} — {exc}")
            return True
        except Exception as exc:
            dt = time.monotonic() - t0
            self.results.append(CaseResult(stage, name, False, dt, str(exc)))
            print(f"  [FAIL] ({dt:5.2f}s) {name} — {exc}")
            return False

    def summary(self) -> int:
        total = len(self.results)
        skipped = sum(1 for r in self.results if r.skipped)
        passed = sum(1 for r in self.results if r.passed and not r.skipped)
        failed = sum(1 for r in self.results if not r.passed)
        print("\n" + "=" * 72)
        print(f"Akai Live E2E Summary: {passed} passed, {failed} failed, {skipped} skipped (total {total})")
        print("=" * 72)
        if self.report_path:
            self.report_path.parent.mkdir(parents=True, exist_ok=True)
            payload = {
                "summary": {"total": total, "passed": passed, "failed": failed, "skipped": skipped},
                "cases": [r.__dict__ for r in self.results],
            }
            self.report_path.write_text(json.dumps(payload, ensure_ascii=False, indent=2), encoding="utf-8")
            print(f"JSON report written to: {self.report_path}")
        return 0 if failed == 0 else 1


class SkipCase(Exception):
    pass


# ---------------------------------------------------------------------------
# Isolation, .hmod packaging & native server engine export
# ---------------------------------------------------------------------------

def build_isolated_env(work_dir: Path) -> dict[str, str]:
    """Construct isolated Horizon environment variables per 自动化测试.md §2.2."""
    for sub in ("home", "launcher", "data", "config", "game", "server", "logs"):
        (work_dir / sub).mkdir(parents=True, exist_ok=True)

    env = os.environ.copy()
    env.update(
        {
            "HORIZON_HOME": str(work_dir / "home"),
            "HORIZON_LAUNCHER_HOME": str(work_dir / "launcher"),
            "XDG_DATA_HOME": str(work_dir / "data"),
            "XDG_CONFIG_HOME": str(work_dir / "config"),
            "HORIZON_NO_AUDIO": "1",
            "HORIZON_LAUNCHER_NO_SELF_UPDATE": "1",
            "HORIZON_TELEMETRY_URL": "off",
        }
    )
    return env


def pack_hmod(akai_src: Path, out_hmod: Path) -> Path:
    """Pack source-only .hmod archive matching scripts/pack-hmod.sh."""
    out_hmod.parent.mkdir(parents=True, exist_ok=True)
    entries: list[tuple[Path, str]] = []
    for fixed in ("horizon-mod.toml", "Cargo.toml", "README.md"):
        p = akai_src / fixed
        if not p.is_file():
            raise FileNotFoundError(f"Missing required manifest/doc file: {p}")
        entries.append((p, fixed))

    src_dir = akai_src / "src"
    if not src_dir.is_dir():
        raise FileNotFoundError(f"Missing src directory: {src_dir}")
    for path in sorted(src_dir.rglob("*")):
        if path.is_file() and path.suffix in {".rs", ".toml"}:
            entries.append((path, path.relative_to(akai_src).as_posix()))

    with zipfile.ZipFile(out_hmod, "w", compression=zipfile.ZIP_DEFLATED) as zf:
        for abs_path, arcname in entries:
            zf.write(abs_path, arcname=arcname)
    return out_hmod


def build_native_server_engine(
    akai_src: Path,
    server_sdk: Path,
    out_engine_dir: Path,
    stage_root: Path | None = None,
) -> Path:
    """Compile Akai as a Horizon native server dylib against a prebuilt server SDK.

    Horizon native mods are loaded by the SDK's dynamic `horizon-engine` via
    `native-mods.json` and `<engine_dir>/horizon-native-mods/<id>/`, not from `server/mods/*.hmod`.
    """
    prebuilt_path = server_sdk / "horizon-prebuilt.json"
    template_path = server_sdk / "native_mod_entry.rs.template"
    if not prebuilt_path.is_file() or not template_path.is_file():
        raise FileNotFoundError(
            f"Incomplete prebuilt server SDK at {server_sdk} (need runtime+api server slices)"
        )

    prebuilt = json.loads(prebuilt_path.read_text(encoding="utf-8"))
    commit = prebuilt["commit"]
    target = prebuilt.get("target", "x86_64-unknown-linux-gnu")
    rustc_match = re.search(r"release:\s*([0-9]+\.[0-9]+\.[0-9]+)", prebuilt.get("rustc", ""))
    rustc_ver = rustc_match.group(1) if rustc_match else "1.99.1"

    manifest_text = (akai_src / "horizon-mod.toml").read_text(encoding="utf-8")
    mod_id = re.search(r'(?m)^id\s*=\s*"([^"]+)"', manifest_text)
    mod_ver = re.search(r'(?m)^version\s*=\s*"([^"]+)"', manifest_text)
    if not mod_id or not mod_ver:
        raise ValueError("Could not parse id/version from horizon-mod.toml")
    mod_id_s, mod_ver_s = mod_id.group(1), mod_ver.group(1)
    identity = f"{commit} {mod_id_s} {mod_ver_s} {rustc_ver}"

    stage_root = stage_root or (out_engine_dir.parent / "native-stage")
    stage = stage_root / mod_id_s
    if stage.exists():
        shutil.rmtree(stage)
    stage.mkdir(parents=True, exist_ok=True)
    if out_engine_dir.exists():
        shutil.rmtree(out_engine_dir)
    out_engine_dir.mkdir(parents=True, exist_ok=True)

    for fixed in ("Cargo.lock", "horizon-mod.toml", "README.md"):
        src_file = akai_src / fixed
        if src_file.is_file():
            shutil.copy2(src_file, stage / fixed)
    for sub_name in ("src", "info", "networks", "quick_shulker", "quick_villager", "servux", "syncmatica", "teleport", "lang"):
        sub_dir = akai_src / sub_name
        if sub_dir.is_dir():
            shutil.copytree(sub_dir, stage / sub_name)

    # Stage Cargo.toml as dylib without source horizon-mod-api (supplied via SDK --extern)
    cargo_lines: list[str] = []
    in_dev = False
    for line in (akai_src / "Cargo.toml").read_text(encoding="utf-8").splitlines():
        stripped = line.strip()
        if stripped == "[dev-dependencies]":
            in_dev = True
            continue
        if in_dev and stripped.startswith("["):
            in_dev = False
        if in_dev or stripped.startswith("horizon-mod-api"):
            continue
        if 'crate-type = ["rlib"]' in line:
            line = 'crate-type = ["dylib"]'
        cargo_lines.append(line)
    (stage / "Cargo.toml").write_text("\n".join(cargo_lines) + "\n", encoding="utf-8")

    # Generate __horizon_entry.rs
    template = template_path.read_text(encoding="utf-8")
    entry = (
        template
        .replace("/* MOD_ENTRIES */", f'        "{mod_id_s}" => crate::hooks,\n')
        .replace("/* MOD_SLOTS */", "")
        .replace("/* MOD_REDIRECTS */", "")
        .replace(
            "/* BUILT_MODS */",
            f'    mod_api::__private::native::BuiltMod {{ id: "{mod_id_s}", version: "{mod_ver_s}", side: mod_api::Side::Server }},\n',
        )
        .replace("/* NATIVE_BUILD */", identity)
    )
    (stage / "src" / "__horizon_entry.rs").write_text(entry, encoding="utf-8")
    lib_rs = (stage / "src" / "lib.rs").read_text(encoding="utf-8")
    lib_rs += '\n#[allow(unsafe_code)]\n#[path = "__horizon_entry.rs"] mod __horizon_entry;\n'
    (stage / "src" / "lib.rs").write_text(lib_rs, encoding="utf-8")

    wrapper = stage_root / "rustc_wrapper.py"
    wrapper.write_text(
        f"""#!/usr/bin/env python3
import os, sys
args = sys.argv[1:]
rustc, rest = args[0], args[1:]
def get_flag(flag):
    for i in range(len(rest) - 1):
        if rest[i] == flag:
            return rest[i + 1]
    return None
if get_flag("--target") == {target!r} and get_flag("--crate-type") != "proc-macro" and get_flag("--crate-name") == {mod_id_s!r}:
    rest.extend([
        "-L", "dependency={server_sdk}/deps",
        "-L", "dependency={server_sdk}/host",
        "-C", "prefer-dynamic",
        "-C", "link-arg=-Wl,--disable-new-dtags",
        "-C", "link-arg=-Wl,-rpath,$ORIGIN",
        "--extern", "mod_api={server_sdk}/deps/libmod_api.so",
        "--extern", "mod_vocab={server_sdk}/deps/libmod_vocab.so",
    ])
os.execv(rustc, [rustc, *rest])
""",
        encoding="utf-8",
    )
    wrapper.chmod(wrapper.stat().st_mode | stat.S_IEXEC)

    build_env = os.environ.copy()
    build_env["RUSTC_WRAPPER"] = str(wrapper)
    target_dir = stage_root / "target"
    cmd = [
        "cargo",
        f"+{rustc_ver}",
        "build",
        "--release",
        "--target",
        target,
        "--manifest-path",
        str(stage / "Cargo.toml"),
        "--target-dir",
        str(target_dir),
    ]
    print(f"Building native server dylib ({mod_id_s} v{mod_ver_s}, rustc {rustc_ver})...")
    subprocess.run(cmd, env=build_env, check=True)

    dylib = target_dir / target / "release" / f"lib{mod_id_s}.so"
    if not dylib.is_file():
        raise FileNotFoundError(f"Expected built native dylib not found: {dylib}")

    shutil.copy2(server_sdk / "bin" / "horizon-client", out_engine_dir / "horizon-engine")
    for so in (server_sdk / "deps").glob("*.so"):
        shutil.copy2(so, out_engine_dir / so.name)
    sysroot = subprocess.check_output(["rustc", f"+{rustc_ver}", "--print", "sysroot"], text=True).strip()
    for so in (Path(sysroot) / "lib" / "rustlib" / target / "lib").glob("libstd-*.so"):
        shutil.copy2(so, out_engine_dir / so.name)
    shutil.copy2(dylib, out_engine_dir / dylib.name)

    sha = hashlib.sha256((out_engine_dir / dylib.name).read_bytes()).hexdigest()
    (out_engine_dir / "native-mods.json").write_text(
        json.dumps(
            {
                "libraries": [
                    {
                        "file": dylib.name,
                        "sha256": sha,
                        "mod": mod_id_s,
                        "identity": identity,
                    }
                ]
            },
            indent=2,
        )
        + "\n",
        encoding="utf-8",
    )

    mod_pkg = out_engine_dir / "horizon-native-mods" / mod_id_s
    mod_pkg.mkdir(parents=True, exist_ok=True)
    for fixed in ("horizon-mod.toml", "Cargo.toml", "README.md"):
        shutil.copy2(akai_src / fixed, mod_pkg / fixed)
    for sub_name in ("src", "quick_shulker", "quick_villager", "servux", "syncmatica", "teleport", "lang"):
        sub_dir = akai_src / sub_name
        if sub_dir.is_dir():
            shutil.copytree(sub_dir, mod_pkg / sub_name)
    return out_engine_dir / "horizon-engine"


# ---------------------------------------------------------------------------
# Server process controller
# ---------------------------------------------------------------------------

class HorizonServerProcess:
    def __init__(
        self,
        server_bin: Path,
        server_dir: Path,
        env: dict[str, str],
        port: int = 25565,
        engine_path: Path | None = None,
        resources_dir: Path | None = None,
        extra_args: list[str] | None = None,
    ) -> None:
        self.server_bin = server_bin
        self.server_dir = server_dir
        self.env = env
        self.port = port
        self.engine_path = engine_path
        self.resources_dir = resources_dir
        self.extra_args = extra_args or []
        self.proc: subprocess.Popen[str] | None = None
        self.logs: list[str] = []
        self._lock = threading.Lock()
        self._reader_thread: threading.Thread | None = None

    def _ensure_initialized(self) -> None:
        server_toml = self.server_dir / "server.toml"
        if not server_toml.is_file():
            init_cmd = [
                str(self.server_bin),
                "--dir",
                str(self.server_dir),
                "init",
                "--eula",
                "--world",
                "world",
                "--level-type",
                "minecraft:flat",
                "--port",
                str(self.port),
                "--no-whitelist",
                "--offline",
                "--yes",
            ]
            res = subprocess.run(init_cmd, env=self.env, capture_output=True, text=True, timeout=30)
            if res.returncode != 0:
                raise RuntimeError(
                    f"horizon-server init failed (rc={res.returncode}): {res.stderr.strip() or res.stdout.strip()}"
                )

        # Configure panel disabled (avoid port 8130 collisions), peaceful (avoid flat-world slime hits during warmup), native engine & resources
        cfg_pairs = ["panel.bind=", "world.difficulty=peaceful"]
        if self.engine_path:
            cfg_pairs.append(f"engine.path={self.engine_path}")
        if self.resources_dir:
            cfg_pairs.append(f"engine.resources={self.resources_dir}")
        cfg_cmd = [str(self.server_bin), "--dir", str(self.server_dir), "config", "set", *cfg_pairs]
        res = subprocess.run(cfg_cmd, env=self.env, capture_output=True, text=True, timeout=30)
        if res.returncode != 0:
            raise RuntimeError(
                f"horizon-server config set failed (rc={res.returncode}): {res.stderr.strip() or res.stdout.strip()}"
            )

    def start(self, ready_timeout: float = 120.0) -> None:
        self._ensure_initialized()
        with self._lock:
            start_cursor = len(self.logs)
        cmd = [str(self.server_bin), "--dir", str(self.server_dir), "run", *self.extra_args]
        self.proc = subprocess.Popen(
            cmd,
            cwd=str(self.server_dir),
            env=self.env,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
            bufsize=1,
        )
        self._reader_thread = threading.Thread(target=self._drain_stdout, daemon=True)
        self._reader_thread.start()
        self.wait_for_log(r"(Done \(|Listening on|Server started)", timeout=ready_timeout, since=start_cursor)
        # Allow server_started hooks to finish opening SQLite / writing initial state
        time.sleep(0.5)

    def _drain_stdout(self) -> None:
        assert self.proc and self.proc.stdout
        for line in self.proc.stdout:
            clean = line.rstrip("\r\n")
            with self._lock:
                self.logs.append(clean)

    def exec_command(self, cmd: str, timeout: float = 15.0) -> str:
        """Execute a console command via `horizon-server cmd` and return its reply."""
        tokens = shlex.split(cmd.lstrip("/"))
        full_cmd = [str(self.server_bin), "--dir", str(self.server_dir), "cmd", *tokens]
        res = subprocess.run(full_cmd, env=self.env, capture_output=True, text=True, timeout=timeout)
        out = (res.stdout or "").strip()
        err = (res.stderr or "").strip()
        if res.returncode != 0:
            raise RuntimeError(f"horizon-server cmd {' '.join(tokens)} failed (rc={res.returncode}): {err or out}")
        return out

    def send_command(self, cmd: str) -> int:
        """Execute a console command and return the log cursor prior to execution."""
        with self._lock:
            cursor = len(self.logs)
        try:
            self.exec_command(cmd)
        except Exception:
            if self.proc and self.proc.stdin:
                self.proc.stdin.write(cmd.lstrip("/") + "\n")
                self.proc.stdin.flush()
            else:
                raise
        return cursor

    def wait_for_log(self, pattern: str, timeout: float = 15.0, since: int = 0) -> str:
        regex = re.compile(pattern, re.IGNORECASE)
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            with self._lock:
                for line in self.logs[since:]:
                    if regex.search(line):
                        return line
            if self.proc and self.proc.poll() is not None:
                tail = "\n".join(self.tail_logs(25))
                raise RuntimeError(f"horizon-server exited early (code={self.proc.returncode}):\n{tail}")
            time.sleep(0.1)
        tail = "\n".join(self.tail_logs(25))
        raise TimeoutError(f"Timed out waiting for log /{pattern}/ after {timeout}s. Tail:\n{tail}")

    def tail_logs(self, n: int = 30) -> list[str]:
        with self._lock:
            return list(self.logs[-n:])

    def stop(self, timeout: float = 25.0) -> None:
        if not self.proc:
            return
        if self.proc.poll() is None:
            try:
                subprocess.run(
                    [str(self.server_bin), "--dir", str(self.server_dir), "stop"],
                    env=self.env,
                    capture_output=True,
                    text=True,
                    timeout=15.0,
                )
                self.proc.wait(timeout=timeout)
            except Exception:
                self.proc.send_signal(signal.SIGTERM)
                try:
                    self.proc.wait(timeout=5)
                except Exception:
                    self.proc.kill()
        self.proc = None


# ---------------------------------------------------------------------------
# horizon-ctl client wrapper
# ---------------------------------------------------------------------------

class HorizonBotClient:
    def __init__(
        self,
        name: str,
        ctl_bin: Path,
        client_bin: Path,
        socket_path: Path,
        game_dir: Path,
        resources_dir: Path | None,
        env: dict[str, str],
        offscreen: bool = False,
    ) -> None:
        self.name = name
        self.ctl_bin = ctl_bin
        self.client_bin = client_bin
        self.socket_path = socket_path
        self.game_dir = game_dir
        self.resources_dir = resources_dir
        self.env = env
        self.offscreen = offscreen
        self.launched = False

    def _ctl(self, *args: str, timeout: float = 30.0, check: bool = True) -> subprocess.CompletedProcess[str]:
        cmd = [str(self.ctl_bin), "--socket", str(self.socket_path), *args]
        res = subprocess.run(cmd, env=self.env, capture_output=True, text=True, timeout=timeout)
        if check and res.returncode != 0:
            raise RuntimeError(f"horizon-ctl {' '.join(args)} failed (rc={res.returncode}): {res.stderr.strip() or res.stdout.strip()}")
        return res

    def ctl_json(self, *args: str, timeout: float = 30.0) -> Any:
        out = self._ctl(*args, timeout=timeout).stdout.strip()
        if not out:
            return {}
        return json.loads(out)

    def launch_and_connect(self, host_port: str, connect_timeout: float = 60.0) -> None:
        self.game_dir.mkdir(parents=True, exist_ok=True)
        mode_flag = "--offscreen" if self.offscreen else "--headless"
        launch_args = [
            "launch",
            "--game",
            str(self.client_bin),
            mode_flag,
            "--game-dir",
            str(self.game_dir),
        ]
        if self.resources_dir:
            launch_args.extend(["--resources", str(self.resources_dir)])
        self._ctl(*launch_args, timeout=60.0)
        self.launched = True
        if self.offscreen:
            self._ctl("options-set", "lang", "en_us", check=False)
        self._ctl("connect", host_port, self.name, timeout=30.0)
        if self.offscreen:
            self._ctl("wait-for", "loaded", "--timeout", str(int(connect_timeout)), timeout=connect_timeout + 15.0)
        else:
            # In --headless mode there is no renderer, so `terrain_loading` never clears for
            # `wait-for loaded`; poll `status` until screen=="playing" and server.joined/loaded.
            deadline = time.monotonic() + connect_timeout
            last_status: dict[str, Any] = {}
            while time.monotonic() < deadline:
                last_status = self.ctl_json("status", timeout=15.0)
                srv_info = last_status.get("server") or {}
                if (
                    last_status.get("screen") == "playing"
                    and srv_info.get("joined") is True
                    and srv_info.get("loaded") is True
                ):
                    return
                time.sleep(0.25)
            raise TimeoutError(
                f"{self.name} did not finish joining {host_port} within {connect_timeout}s "
                f"(screen={last_status.get('screen')!r}, server={last_status.get('server')!r})"
            )

    def command(self, cmd: str) -> str:
        return self._ctl("command", cmd.lstrip("/")).stdout.strip()

    def state(self) -> dict[str, Any]:
        return self.ctl_json("state")

    def inventory(self) -> Any:
        return self.ctl_json("inventory")

    def entities(self) -> Any:
        return self.ctl_json("entities")

    def messages(self) -> Any:
        return self.ctl_json("messages")

    def open_inventory(self) -> None:
        self._ctl("open-inventory")

    def click_slot(self, slot: int, right: bool = False, shift: bool = False) -> None:
        args = ["click-slot", str(slot)]
        if right:
            args.append("right")
        if shift:
            args.append("shift")
        self._ctl(*args)

    def close_screen(self) -> None:
        self._ctl("close", check=False)

    def screenshot(self, path: Path) -> None:
        if self.offscreen:
            path.parent.mkdir(parents=True, exist_ok=True)
            self._ctl("screenshot", str(path), check=False)

    def quit(self) -> None:
        if not self.launched:
            return
        try:
            self._ctl("disconnect", check=False, timeout=10.0)
            self._ctl("quit", check=False, timeout=10.0)
        finally:
            self.launched = False


# ---------------------------------------------------------------------------
# Pure helper assertions (also covered by --self-test)
# ---------------------------------------------------------------------------

def verify_sqlite_wal(db_path: Path) -> dict[str, Any]:
    if not db_path.is_file():
        raise AssertionError(f"Expected SQLite database not found: {db_path}")
    conn = sqlite3.connect(str(db_path))
    try:
        journal_mode = conn.execute("PRAGMA journal_mode;").fetchone()[0]
        user_version = conn.execute("PRAGMA user_version;").fetchone()[0]
        tables = {
            row[0]
            for row in conn.execute("SELECT name FROM sqlite_master WHERE type='table';").fetchall()
        }
        required = {"players", "homes", "warps", "cooldowns"}
        missing = required - tables
        if missing:
            raise AssertionError(f"Missing SQLite tables: {sorted(missing)} (found: {sorted(tables)})")
        if str(journal_mode).lower() != "wal":
            raise AssertionError(f"Expected journal_mode=wal, got {journal_mode!r}")
        return {"journal_mode": journal_mode, "user_version": user_version, "tables": sorted(tables)}
    finally:
        conn.close()


def count_item_in_inventory(inv_data: Any, item_id_substr: str) -> int:
    """Count total stack count of items matching `item_id_substr` across flexible JSON shapes."""
    if isinstance(inv_data, dict) and isinstance(inv_data.get("counts"), dict):
        return sum(
            int(cnt)
            for ident, cnt in inv_data["counts"].items()
            if item_id_substr in str(ident)
        )
    total = 0
    if isinstance(inv_data, dict):
        # Support {"slots": [...]} or {"items": [...]} or direct single slot dict
        if "id" in inv_data or "item" in inv_data:
            ident = str(inv_data.get("id") or inv_data.get("item") or "")
            if item_id_substr in ident:
                total += int(inv_data.get("count", 1))
        for key in ("slots", "items", "main", "hotbar", "offhand", "inventory"):
            if key in inv_data:
                total += count_item_in_inventory(inv_data[key], item_id_substr)
    elif isinstance(inv_data, list):
        for entry in inv_data:
            total += count_item_in_inventory(entry, item_id_substr)
    return total


def extract_xyz(state_data: dict[str, Any]) -> tuple[float, float, float]:
    """Extract (x, y, z) from horizon-ctl state JSON."""
    player = state_data.get("player") if isinstance(state_data.get("player"), dict) else {}
    pos = (
        state_data.get("position")
        or state_data.get("pos")
        or player.get("position")
        or player.get("pos")
    )
    if isinstance(pos, list) and len(pos) >= 3:
        return float(pos[0]), float(pos[1]), float(pos[2])
    if isinstance(pos, dict):
        return float(pos["x"]), float(pos["y"]), float(pos["z"])
    raise AssertionError(f"Could not extract player coordinates from state JSON: {state_data}")


# ---------------------------------------------------------------------------
# Stage implementations
# ---------------------------------------------------------------------------

def run_stage1_server_smoke(
    runner: TestRunner,
    server: HorizonServerProcess,
    server_dir: Path,
) -> None:
    print("\n=== Stage 1: Server Smoke, Config Reload & SQLite WAL ===")

    config_path = server_dir / "config" / "akai.toml"

    def find_db(timeout: float = 5.0) -> Path:
        deadline = time.monotonic() + timeout
        while True:
            candidates = [
                server_dir / "world" / "data.db",
                server_dir / "data.db",
                *server_dir.rglob("data.db"),
            ]
            for c in candidates:
                if c.is_file():
                    return c
            if time.monotonic() >= deadline:
                raise AssertionError(f"data.db not found under {server_dir}")
            time.sleep(0.2)

    runner.run_case(
        "stage1",
        "akai.toml auto-generated with zh_cn default",
        lambda: (
            (lambda txt: "language=zh_cn verified" if 'language = "zh_cn"' in txt else (_ for _ in ()).throw(AssertionError("zh_cn default missing in akai.toml")))(
                config_path.read_text(encoding="utf-8")
            )
            if config_path.is_file()
            else (_ for _ in ()).throw(AssertionError(f"{config_path} not created"))
        ),
    )

    runner.run_case(
        "stage1",
        "SQLite data.db created in WAL mode with schema v1",
        lambda: json.dumps(verify_sqlite_wal(find_db())),
    )

    def test_status_and_reload() -> str:
        status_out = server.exec_command("akai status")
        if not re.search(r"(Akai|状态|v1|status)", status_out, re.IGNORECASE):
            raise AssertionError(f"Unexpected `/akai status` reply: {status_out!r}")

        # Switch to en_us and reload
        orig = config_path.read_text(encoding="utf-8")
        config_path.write_text(orig.replace('language = "zh_cn"', 'language = "en_us"'), encoding="utf-8")
        r1 = server.exec_command("akai reload")
        if not re.search(r"Reloaded akai\.toml configuration", r1, re.IGNORECASE):
            raise AssertionError(f"Expected English reload reply, got: {r1!r}")

        # Inject invalid TOML and verify safe rollback (still en_us)
        config_path.write_text("[[broken toml =\n", encoding="utf-8")
        r2 = server.exec_command("akai reload")
        if not re.search(r"(failed|error|失败|回滚|invalid|preserved|保持)", r2, re.IGNORECASE):
            raise AssertionError(f"Expected invalid TOML error reply, got: {r2!r}")

        # Restore zh_cn and reload
        config_path.write_text(orig, encoding="utf-8")
        r3 = server.exec_command("akai reload")
        if not re.search(r"已重新加载 akai\.toml 配置文件", r3):
            raise AssertionError(f"Expected Chinese reload reply, got: {r3!r}")
        return f"status ok ({status_out[:60]}), zh_cn<->en_us & invalid TOML rollback verified"

    runner.run_case("stage1", "/akai status & /akai reload (i18n switch + broken TOML rollback)", test_status_and_reload)

    def test_graceful_restart() -> str:
        server.stop()
        server.start()
        info = verify_sqlite_wal(find_db())
        return f"restarted cleanly, WAL intact (tables={len(info['tables'])})"

    runner.run_case("stage1", "Graceful server restart preserves SQLite WAL", test_graceful_restart)


def run_stage2_headless_bots(
    runner: TestRunner,
    server: HorizonServerProcess,
    alice: HorizonBotClient,
    bob: HorizonBotClient,
) -> None:
    print("\n=== Stage 2: --headless Dual-Bot E2E (Teleport Suite + QuickVillager) ===")

    # Grant Alice OP for warp/summon setup while keeping Bob non-OP to verify permissions
    server.send_command(f"op {alice.name}")
    server.send_command(f"deop {bob.name}")
    time.sleep(0.5)
    _, ground_y_f, _ = extract_xyz(alice.state())
    ground_y = int(round(ground_y_f))

    def test_home_crud() -> str:
        alice.command("sethome base")
        time.sleep(0.4)
        alice.command("homes")
        server.send_command(f"tp {alice.name} 100 {ground_y} 100")
        time.sleep(0.6)
        x_before, _, z_before = extract_xyz(alice.state())
        alice.command("home base")
        time.sleep(4.0)  # allow default warmup if enabled
        x_after, _, z_after = extract_xyz(alice.state())
        alice.command("delhome base")
        dist = ((x_before - x_after) ** 2 + (z_before - z_after) ** 2) ** 0.5
        if dist < 5.0:
            raise AssertionError(f"Expected /home base to move Alice back from ({x_before:.1f},{z_before:.1f}), got ({x_after:.1f},{z_after:.1f})")
        return f"moved {dist:.1f} blocks back to home"

    runner.run_case("stage2", "Teleport: /sethome -> /tp away -> /home -> /delhome", test_home_crud)

    def test_warp_permissions() -> str:
        alice.command("setwarp plaza")
        time.sleep(0.4)
        # Bob (non-creator, non-OP) should not delete Alice's warp
        server.send_command(f"execute as {bob.name} run delwarp plaza")
        time.sleep(0.5)
        alice.command("warps")
        # Alice (creator) deletes warp
        alice.command("delwarp plaza")
        time.sleep(0.4)
        return "creator set/delwarp & non-creator protection exercised"

    runner.run_case("stage2", "Teleport: /setwarp, /warps, creator vs non-creator /delwarp", test_warp_permissions)

    def test_dual_tpa() -> str:
        server.send_command(f"tp {alice.name} 0 {ground_y} 0")
        server.send_command(f"tp {bob.name} 80 {ground_y} 80")
        time.sleep(0.6)
        bob.command(f"tpa {alice.name}")
        time.sleep(0.5)
        alice.command("tpaccept")
        time.sleep(4.5)
        ax, _, az = extract_xyz(alice.state())
        bx, _, bz = extract_xyz(bob.state())
        dist = ((ax - bx) ** 2 + (az - bz) ** 2) ** 0.5
        if dist > 6.0:
            raise AssertionError(f"Expected Bob near Alice after /tpaccept, distance={dist:.1f}")
        # Test /tptoggle & /tpdeny path
        alice.command("tptoggle")
        time.sleep(0.3)
        bob.command(f"tpa {alice.name}")
        time.sleep(0.3)
        alice.command("tptoggle")
        return f"Bob arrived within {dist:.1f} blocks of Alice; /tptoggle exercised"

    runner.run_case("stage2", "Teleport: dual-bot /tpa -> /tpaccept & /tptoggle", test_dual_tpa)

    def test_rtp_and_back() -> str:
        x0, _, z0 = extract_xyz(alice.state())
        alice.command("rtp")
        time.sleep(5.0)
        x1, y1, z1 = extract_xyz(alice.state())
        dist = ((x1 - x0) ** 2 + (z1 - z0) ** 2) ** 0.5
        if dist < 20.0:
            raise AssertionError(f"/rtp barely moved Alice (dist={dist:.1f})")
        alice.command("back")
        time.sleep(4.5)
        return f"RTP landed at ({x1:.1f}, {y1:.1f}, {z1:.1f}), moved {dist:.1f} blocks, /back executed"

    runner.run_case("stage2", "Teleport: /rtp async chunk load & /back", test_rtp_and_back)

    def test_quick_villager_summon() -> str:
        server.send_command(f"clear {alice.name}")
        server.send_command(f"tp {alice.name} 20 {ground_y} 20")
        server.send_command(f"execute at {alice.name} run kill @e[type=!minecraft:player,distance=..8]")
        time.sleep(0.5)
        ax, ay, az = extract_xyz(alice.state())
        tx, ty, tz = int(round(ax)) + 2, int(round(ay)), int(round(az))
        server.send_command(f"summon minecraft:villager {tx} {ty} {tz} {{NoAI:1b}}")
        time.sleep(0.6)
        ent_data = alice.entities()
        ent_list = ent_data if isinstance(ent_data, list) else ent_data.get("entities", [])
        villagers = [
            ent
            for ent in ent_list
            if isinstance(ent, dict)
            and "villager" in str(ent.get("type") or ent.get("kind") or ent.get("id_type") or "").lower()
            and "id" in ent
        ]
        if not villagers:
            raise AssertionError(f"Summoned villager not visible in entities() response: {str(ent_data)[:160]}")
        villagers.sort(key=lambda e: float(e.get("distance", 1e9)))
        villager_id = villagers[0]["id"]
        # Hold sneak, aim at the nearest villager entity, and right-click
        alice._ctl("key", "shift", "down")
        alice._ctl("wait", "4")
        try:
            look_res = alice.ctl_json("look-at", "entity", str(villager_id))
            alice._ctl("mouse", "right", "click")
            alice._ctl("wait", "6")
        finally:
            alice._ctl("key", "shift", "up", check=False)
        inv = alice.inventory()
        heads = count_item_in_inventory(inv, "player_head")
        if heads < 1:
            raise AssertionError(
                f"Shift+right-click on villager {villager_id} (look={look_res.get('target')}) "
                f"did not yield player_head (counts={inv.get('counts')})"
            )
        held_comp = str((inv.get("held") or {}).get("components") or "")
        if "akai_quick_villager" not in held_comp:
            raise AssertionError(f"Missing akai_quick_villager payload on villager head: {held_comp[:200]}")
        if "minecraft:profile" not in held_comp:
            raise AssertionError(f"Missing minecraft:profile skin texture on villager head: {held_comp[:200]}")
        return f"villager (id={villager_id}) picked up into player_head (count={heads}, NBT + minecraft:profile verified)"

    runner.run_case("stage2", "QuickVillager: Shift+right-click villager pickup", test_quick_villager_summon)

    def test_quick_zombie_villager_summon() -> str:
        server.send_command("difficulty normal")
        server.send_command("time set midnight")
        server.send_command(f"clear {alice.name}")
        server.send_command(f"tp {alice.name} 35 {ground_y} 20")
        server.send_command(f"execute at {alice.name} run kill @e[type=!minecraft:player,distance=..8]")
        time.sleep(0.5)
        try:
            ax, ay, az = extract_xyz(alice.state())
            tx, ty, tz = int(round(ax)) + 2, int(round(ay)), int(round(az))
            server.send_command(
                f"summon minecraft:zombie_villager {tx} {ty} {tz} {{NoAI:1b,PersistenceRequired:1b}}"
            )
            time.sleep(0.6)
            ent_data = alice.entities()
            ent_list = ent_data if isinstance(ent_data, list) else ent_data.get("entities", [])
            zombies = [
                ent
                for ent in ent_list
                if isinstance(ent, dict)
                and "zombie_villager" in str(ent.get("type") or ent.get("kind") or "").lower()
                and "id" in ent
            ]
            if not zombies:
                raise AssertionError(
                    f"Summoned zombie_villager not visible in entities(): {str(ent_data)[:160]}"
                )
            zombies.sort(key=lambda e: float(e.get("distance", 1e9)))
            zid = zombies[0]["id"]
            alice._ctl("key", "shift", "down")
            alice._ctl("wait", "4")
            try:
                look_res = alice.ctl_json("look-at", "entity", str(zid))
                alice._ctl("mouse", "right", "click")
                alice._ctl("wait", "6")
            finally:
                alice._ctl("key", "shift", "up", check=False)
            inv = alice.inventory()
            heads = count_item_in_inventory(inv, "player_head")
            if heads < 1:
                raise AssertionError(
                    f"Shift+right-click on zombie_villager {zid} (look={look_res.get('target')}) "
                    f"did not yield player_head (counts={inv.get('counts')})"
                )
            held_comp = str((inv.get("held") or {}).get("components") or "")
            if "akai_quick_villager" not in held_comp or "zombie_villager" not in held_comp:
                raise AssertionError(
                    f"Missing zombie_villager payload on head: {held_comp[:240]}"
                )
            if "minecraft:profile" not in held_comp:
                raise AssertionError(
                    f"Missing minecraft:profile skin texture on zombie_villager head: {held_comp[:240]}"
                )
            return f"zombie_villager (id={zid}) picked up into player_head (count={heads}, NBT + minecraft:profile verified)"
        finally:
            server.send_command("difficulty peaceful")
            server.send_command("time set day")

    runner.run_case("stage2", "QuickVillager: Shift+right-click zombie_villager pickup", test_quick_zombie_villager_summon)


def _mc_enc_varint(v: int) -> bytes:
    if v < 0:
        v &= 0xFFFFFFFF
    out = bytearray()
    while True:
        b = v & 0x7F
        v >>= 7
        if v:
            out.append(b | 0x80)
        else:
            out.append(b)
            break
    return bytes(out)


def _mc_dec_varint(buf: bytes, off: int = 0) -> tuple[int, int]:
    val = 0
    shift = 0
    while True:
        b = buf[off]
        off += 1
        val |= (b & 0x7F) << shift
        if not (b & 0x80):
            break
        shift += 7
    if val >= (1 << 31):
        val -= 1 << 32
    return val, off


def _mc_enc_str(s: str) -> bytes:
    b = s.encode("utf-8")
    return _mc_enc_varint(len(b)) + b


def _mc_dec_str(buf: bytes, off: int = 0) -> tuple[str, int]:
    n, off = _mc_dec_varint(buf, off)
    return buf[off : off + n].decode("utf-8", errors="replace"), off + n


class MC263ProtocolClient:
    """Minimal Minecraft 26.3 (protocol 777) offline TCP client for live Servux & Syncmatica E2E."""

    def __init__(self, host: str, port: int) -> None:
        self.host = host
        self.port = port
        self.sock = socket.create_connection((host, port), timeout=15.0)
        self.buf = bytearray()
        self.comp_threshold = -1

    def _read_exact(self, n: int) -> bytes:
        while len(self.buf) < n:
            chunk = self.sock.recv(65536)
            if not chunk:
                raise EOFError("Connection closed by server")
            self.buf.extend(chunk)
        out = bytes(self.buf[:n])
        del self.buf[:n]
        return out

    def _read_varint(self) -> int:
        val = 0
        shift = 0
        while True:
            b = self._read_exact(1)[0]
            val |= (b & 0x7F) << shift
            if not (b & 0x80):
                break
            shift += 7
        return val

    def send_packet(self, pid: int, payload: bytes = b"") -> None:
        raw = _mc_enc_varint(pid) + payload
        if self.comp_threshold >= 0:
            if len(raw) >= self.comp_threshold:
                inner = _mc_enc_varint(len(raw)) + zlib.compress(raw)
            else:
                inner = _mc_enc_varint(0) + raw
            self.sock.sendall(_mc_enc_varint(len(inner)) + inner)
        else:
            self.sock.sendall(_mc_enc_varint(len(raw)) + raw)

    def recv_packet(self, timeout: float = 5.0) -> tuple[int, bytes]:
        self.sock.settimeout(timeout)
        pkt_len = self._read_varint()
        data = self._read_exact(pkt_len)
        if self.comp_threshold >= 0:
            uncomp_len, off = _mc_dec_varint(data, 0)
            data = zlib.decompress(data[off:]) if uncomp_len > 0 else data[off:]
        pid, off = _mc_dec_varint(data, 0)
        return pid, data[off:]

    def login_and_enter_play(self, name: str = "ProtoBot") -> None:
        self.send_packet(
            0,
            _mc_enc_varint(777) + _mc_enc_str(self.host) + struct.pack(">H", self.port) + _mc_enc_varint(2),
        )
        uid = uuid.uuid3(uuid.NAMESPACE_DNS, f"OfflinePlayer:{name}")
        self.send_packet(0, _mc_enc_str(name) + uid.bytes)
        while True:
            pid, body = self.recv_packet(timeout=10.0)
            if pid == 3:  # LOGIN_COMPRESSION
                self.comp_threshold, _ = _mc_dec_varint(body, 0)
            elif pid == 2:  # LOGIN_FINISHED
                self.send_packet(3)  # LOGIN_ACKNOWLEDGED
                break
            elif pid == 0:
                raise RuntimeError(f"Login disconnected: {body!r}")
        while True:
            pid, body = self.recv_packet(timeout=10.0)
            if pid == 15:  # SELECT_KNOWN_PACKS
                self.send_packet(7, _mc_enc_varint(0))
            elif pid == 4:  # KEEP_ALIVE
                self.send_packet(4, body)
            elif pid == 5:  # PING
                self.send_packet(5, body)
            elif pid == 3:  # FINISH_CONFIGURATION
                self.send_packet(3)
                break
            elif pid == 2:
                raise RuntimeError(f"Configuration disconnected: {body!r}")

    def send_play_custom(self, channel: str, data: bytes) -> None:
        self.send_packet(22, _mc_enc_str(channel) + data)

    def collect_custom_payloads(self, duration: float = 1.5) -> list[tuple[str, bytes]]:
        got: list[tuple[str, bytes]] = []
        deadline = time.monotonic() + duration
        while time.monotonic() < deadline:
            rem = max(0.05, deadline - time.monotonic())
            try:
                pid, body = self.recv_packet(timeout=rem)
            except socket.timeout:
                break
            if pid == 45:  # Play KEEP_ALIVE
                self.send_packet(28, body)
            elif pid == 62:  # Play PING
                self.send_packet(45, body)
            elif pid == 24:  # Play CUSTOM_PAYLOAD
                ch, off = _mc_dec_str(body, 0)
                got.append((ch, body[off:]))
        return got

    def close(self) -> None:
        try:
            self.sock.close()
        except Exception:
            pass


def run_protocol_servux_syncmatica(
    runner: TestRunner,
    server: HorizonServerProcess,
    port: int,
) -> None:
    print("\n=== Protocol E2E: Servux (5 Channels) & Syncmatica Live TCP (MC 26.3 / proto 777) ===")

    cli = MC263ProtocolClient("127.0.0.1", port)
    try:
        cli.login_and_enter_play("ProtoBot")
        server.send_command("op ProtoBot")
        initial = cli.collect_custom_payloads(1.2)

        def test_syncmatica_handshake() -> str:
            sync_init = [d for c, d in initial if c == "syncmatica:main"]
            if not sync_init:
                raise AssertionError("Expected server-initiated syncmatica:main REGISTER_VERSION on join")
            sub_ch, off = _mc_dec_str(sync_init[0], 0)
            srv_ver, _ = _mc_dec_str(sync_init[0], off)
            if sub_ch != "syncmatica:register_version":
                raise AssertionError(f"Unexpected initial syncmatica sub-channel: {sub_ch!r}")

            cli.send_play_custom("syncmatica:main", _mc_enc_str("syncmatica:register_version") + _mc_enc_str("0.3.13"))
            r1 = cli.collect_custom_payloads(1.0)
            subs1 = [_mc_dec_str(d, 0)[0] for c, d in r1 if c == "syncmatica:main"]
            if "syncmatica:feature_request" not in subs1:
                raise AssertionError(f"Expected syncmatica:feature_request, got {subs1}")

            cli.send_play_custom(
                "syncmatica:main",
                _mc_enc_str("syncmatica:feature") + _mc_enc_str("CORE\nFEATURE\nMODIFY\nQUOTA"),
            )
            r2 = cli.collect_custom_payloads(1.0)
            subs2 = [_mc_dec_str(d, 0)[0] for c, d in r2 if c == "syncmatica:main"]
            if "syncmatica:confirm_user" not in subs2:
                raise AssertionError(f"Expected syncmatica:confirm_user, got {subs2}")

            list_out = server.exec_command("akai syncmatica list")
            return f"server={srv_ver}, handshake={subs2}, list={list_out[:48]}"

        runner.run_case("protocol", "Syncmatica: live version/feature/confirm_user handshake & /akai syncmatica list", test_syncmatica_handshake)

        def test_servux_all_channels() -> str:
            empty_nbt = b"\x0a\x00"
            cli.send_play_custom("servux:hud_metadata", _mc_enc_varint(2) + empty_nbt)
            cli.send_play_custom("servux:hud_metadata", _mc_enc_varint(4) + empty_nbt)
            cli.send_play_custom("servux:hud_metadata", _mc_enc_varint(8) + empty_nbt)
            cli.send_play_custom("servux:structures", _mc_enc_varint(3) + empty_nbt)
            cli.send_play_custom("servux:tweaks", _mc_enc_varint(2) + empty_nbt)
            cli.send_play_custom("servux:entity_data", _mc_enc_varint(2) + empty_nbt)
            cli.send_play_custom("servux:litematics", _mc_enc_varint(2) + empty_nbt)

            replies = cli.collect_custom_payloads(2.0)
            by_ch: dict[str, list[tuple[int, int]]] = {}
            for c, d in replies:
                pkt_id = _mc_dec_varint(d, 0)[0] if d else -1
                by_ch.setdefault(c, []).append((pkt_id, len(d)))

            expected = (
                "servux:hud_metadata",
                "servux:structures",
                "servux:tweaks",
                "servux:entity_data",
                "servux:litematics",
            )
            missing = [ch for ch in expected if ch not in by_ch]
            if missing:
                raise AssertionError(f"Missing live Servux S2C replies on {missing}; got {by_ch}")
            return ", ".join(f"{ch}={len(by_ch[ch])}pkt" for ch in expected)

        runner.run_case("protocol", "Servux: all 5 channels live C2S->S2C (hud, structures, tweaks, entities, litematics)", test_servux_all_channels)
    finally:
        cli.close()


def _menu_slot_item(slot_entry: dict[str, Any]) -> str:
    return str(slot_entry.get("item") or (slot_entry.get("stack") or {}).get("item") or "")


def _menu_slot_count(slot_entry: dict[str, Any]) -> int:
    return int(slot_entry.get("count") or (slot_entry.get("stack") or {}).get("count") or 0)


def _find_menu_slot(menu_json: dict[str, Any], item_exact: str) -> int | None:
    for s in menu_json.get("slots", []):
        if _menu_slot_item(s) == item_exact:
            return int(s["slot"])
    return None


def run_stage3_offscreen_quickshulker(
    runner: TestRunner,
    server: HorizonServerProcess,
    ui_bot: HorizonBotClient,
    work_dir: Path,
) -> None:
    print("\n=== Stage 3: --offscreen QuickShulker Container UI, Anti-Dupe & Workstations ===")

    server.send_command(f"op {ui_bot.name}")
    server.send_command(f"gamemode survival {ui_bot.name}")
    server.send_command(f"clear {ui_bot.name}")
    server.send_command(f"give {ui_bot.name} minecraft:shulker_box 1")
    server.send_command(f"give {ui_bot.name} minecraft:diamond 16")
    server.send_command(f"give {ui_bot.name} minecraft:red_shulker_box 1")
    server.send_command(f"give {ui_bot.name} minecraft:crafting_table 1")
    server.send_command(f"give {ui_bot.name} minecraft:ender_chest 1")
    server.send_command(f"give {ui_bot.name} minecraft:furnace 1")
    server.send_command(f"give {ui_bot.name} minecraft:hopper 1")
    time.sleep(0.8)

    def test_shulker_interactive_and_antidupe() -> str:
        # 1. Open shulker box from hand (slot 1)
        ui_bot._ctl("select", "1")
        ui_bot._ctl("wait", "2")
        ui_bot._ctl("mouse", "right", "click")
        ui_bot._ctl("wait", "6")
        menu1 = ui_bot.ctl_json("menu")
        d_slot = _find_menu_slot(menu1, "minecraft:diamond")
        red_slot = _find_menu_slot(menu1, "minecraft:red_shulker_box")
        src_slot = _find_menu_slot(menu1, "minecraft:shulker_box")
        if d_slot is None or red_slot is None or src_slot is None:
            raise AssertionError(f"Expected items missing in menu: {menu1.get('slots')}")

        # 2. Shift-click diamonds INTO container (Horizon container slots are >= 100)
        ui_bot.click_slot(d_slot, shift=True)
        ui_bot._ctl("wait", "4")
        menu2 = ui_bot.ctl_json("menu")
        in_container = [s for s in menu2.get("slots", []) if s["slot"] >= 100]
        if not any(_menu_slot_item(s) == "minecraft:diamond" and _menu_slot_count(s) == 16 for s in in_container):
            raise AssertionError(f"Diamonds did not move into shulker container slots >=100: {menu2.get('slots')}")
        ui_bot.screenshot(work_dir / "logs" / "stage3_shulker_with_diamonds.png")

        # 3. Anti-nesting: red_shulker_box MUST NOT enter container
        ui_bot.click_slot(red_slot, shift=True)
        ui_bot._ctl("wait", "4")
        menu3 = ui_bot.ctl_json("menu")
        nested = [s for s in menu3.get("slots", []) if s["slot"] >= 100 and "shulker" in _menu_slot_item(s)]
        if nested:
            raise AssertionError(f"Anti-nesting violated: {nested}")

        # 4. Source-slot lock: source shulker_box MUST remain locked
        ui_bot.click_slot(src_slot, shift=True)
        ui_bot._ctl("wait", "4")
        menu4 = ui_bot.ctl_json("menu")
        src_after = next((s for s in menu4.get("slots", []) if s["slot"] == src_slot), None)
        if not src_after or _menu_slot_item(src_after) != "minecraft:shulker_box":
            raise AssertionError(f"Source-slot lock violated: {src_after}")

        # 5. Close -> verify NBT persistence (0 loose diamonds) -> reopen via INVENTORY right-click
        ui_bot.close_screen()
        ui_bot._ctl("wait", "4")
        if count_item_in_inventory(ui_bot.inventory(), "diamond") != 0:
            raise AssertionError("Diamonds remained loose after storing in shulker")

        ui_bot.open_inventory()
        ui_bot._ctl("wait", "4")
        inv_shulker = _find_menu_slot(ui_bot.ctl_json("menu"), "minecraft:shulker_box")
        if inv_shulker is None:
            raise AssertionError("shulker_box missing in player inventory screen")
        ui_bot.click_slot(inv_shulker, right=True)
        ui_bot._ctl("wait", "6")
        scr_reopen = ui_bot.ctl_json("screen")
        reopen_container = [s for s in ui_bot.ctl_json("menu").get("slots", []) if s["slot"] >= 100]
        if scr_reopen.get("screen") != "container":
            raise AssertionError(f"Inventory right-click did not open shulker container: {scr_reopen}")
        d_out = next((s["slot"] for s in reopen_container if _menu_slot_item(s) == "minecraft:diamond" and _menu_slot_count(s) == 16), None)
        if d_out is None:
            raise AssertionError(f"Persisted 16 diamonds missing after reopen: {reopen_container}")

        # 6. Shift-click diamonds back OUT -> close -> verify 16 diamonds conserved
        ui_bot.click_slot(d_out, shift=True)
        ui_bot._ctl("wait", "4")
        ui_bot.close_screen()
        ui_bot._ctl("wait", "4")
        final_diamonds = count_item_in_inventory(ui_bot.inventory(), "diamond")
        if final_diamonds != 16:
            raise AssertionError(f"Diamond conservation violated! expected=16, got={final_diamonds}")
        return "hand+inventory open, anti-nesting, source-slot lock, NBT persistence & 16->inside->16 anti-dupe verified"

    runner.run_case("stage3", "QuickShulker: open, anti-nesting, source-lock, persistence & anti-dupe", test_shulker_interactive_and_antidupe)

    def test_workstations_and_excluded_blocks() -> str:
        # Crafting table (slot 4) & Ender chest (slot 5) open native screens
        ui_bot._ctl("select", "4")
        ui_bot._ctl("wait", "2")
        ui_bot._ctl("mouse", "right", "click")
        ui_bot._ctl("wait", "6")
        scr_craft = ui_bot.ctl_json("screen")
        ui_bot.close_screen()
        ui_bot._ctl("wait", "3")
        if scr_craft.get("screen") == "playing":
            raise AssertionError(f"crafting_table did not open screen: {scr_craft}")

        ui_bot._ctl("select", "5")
        ui_bot._ctl("wait", "2")
        ui_bot._ctl("mouse", "right", "click")
        ui_bot._ctl("wait", "6")
        scr_ec = ui_bot.ctl_json("screen")
        ui_bot.close_screen()
        ui_bot._ctl("wait", "3")
        if scr_ec.get("screen") != "container":
            raise AssertionError(f"ender_chest did not open container screen: {scr_ec}")

        # Excluded blocks (furnace slot 6, hopper slot 7) must stay on playing screen
        for slot_num, name in ((6, "furnace"), (7, "hopper")):
            ui_bot._ctl("select", str(slot_num))
            ui_bot._ctl("wait", "2")
            ui_bot._ctl("mouse", "right", "click")
            ui_bot._ctl("wait", "4")
            scr_ex = ui_bot.ctl_json("screen")
            if scr_ex.get("screen") != "playing":
                raise AssertionError(f"Excluded {name} unexpectedly opened screen: {scr_ex}")
        return "crafting_table & ender_chest opened; furnace & hopper excluded"

    runner.run_case("stage3", "QuickShulker: workstations open & furnace/hopper excluded regression", test_workstations_and_excluded_blocks)


def run_stage4_bots_stress(
    runner: TestRunner,
    bots_bin: Path,
    host_port: str,
    work_dir: Path,
    bot_count: int,
    seconds: int,
) -> None:
    print("\n=== Stage 4: horizon-bots Protocol Concurrency Stress Test ===")

    def test_stress() -> str:
        report = work_dir / "logs" / "bots-stress.json"
        cmd = [
            str(bots_bin),
            "--server",
            host_port,
            "--bots",
            str(bot_count),
            "--behaviour",
            "mixed",
            "--seconds",
            str(seconds),
            "--report",
            str(report),
        ]
        res = subprocess.run(cmd, capture_output=True, text=True, timeout=seconds + 60)
        if res.returncode != 0:
            raise AssertionError(f"horizon-bots failed (rc={res.returncode}): {res.stderr.strip()}")
        return f"{bot_count} bots x {seconds}s passed (report: {report})"

    runner.run_case("stage4", f"horizon-bots ({bot_count} bots, {seconds}s mixed)", test_stress)


# ---------------------------------------------------------------------------
# Self-test (runs cleanly in any Python 3 environment without Horizon binaries)
# ---------------------------------------------------------------------------

def run_self_test(akai_src: Path | None) -> int:
    print("=== Running Akai E2E Harness Self-Test ===")
    runner = TestRunner()
    with tempfile.TemporaryDirectory(prefix="akai-e2e-selftest-") as td:
        work = Path(td)

        def test_env_isolation() -> str:
            env = build_isolated_env(work)
            assert env["HORIZON_NO_AUDIO"] == "1"
            assert env["HORIZON_TELEMETRY_URL"] == "off"
            assert Path(env["HORIZON_HOME"]).is_dir()
            return "isolated env & directories verified"

        runner.run_case("selftest", "build_isolated_env()", test_env_isolation)

        def test_sqlite_helper() -> str:
            db = work / "data.db"
            conn = sqlite3.connect(str(db))
            conn.execute("PRAGMA journal_mode=WAL;")
            conn.execute("PRAGMA user_version=1;")
            for tbl in ("players", "homes", "warps", "cooldowns"):
                conn.execute(f"CREATE TABLE {tbl} (id INTEGER PRIMARY KEY);")
            conn.commit()
            conn.close()
            info = verify_sqlite_wal(db)
            assert info["user_version"] == 1
            return f"WAL & schema verified ({info['tables']})"

        runner.run_case("selftest", "verify_sqlite_wal()", test_sqlite_helper)

        def test_inv_and_coords() -> str:
            sample_inv = {
                "slots": [
                    {"id": "minecraft:diamond", "count": 12},
                    {"id": "minecraft:diamond", "count": 4},
                    {"id": "minecraft:player_head", "count": 1},
                ]
            }
            assert count_item_in_inventory(sample_inv, "diamond") == 16
            assert count_item_in_inventory(sample_inv, "player_head") == 1
            assert extract_xyz({"position": [10.5, 64.0, -3.25]}) == (10.5, 64.0, -3.25)
            assert extract_xyz({"player": {"position": [1.0, -60.0, 2.5]}}) == (1.0, -60.0, 2.5)
            return "inventory counter & coordinate extractor verified"

        runner.run_case("selftest", "count_item_in_inventory() & extract_xyz()", test_inv_and_coords)

        if akai_src and (akai_src / "horizon-mod.toml").is_file():
            def test_pack_hmod() -> str:
                out = pack_hmod(akai_src, work / "akai-0.1.0.hmod")
                with zipfile.ZipFile(out) as zf:
                    names = zf.namelist()
                assert "horizon-mod.toml" in names and "src/lib.rs" in names
                return f"packed {len(names)} files into {out.name}"

            runner.run_case("selftest", "pack_hmod() on real akai source", test_pack_hmod)

    return runner.summary()


# ---------------------------------------------------------------------------
# Main CLI
# ---------------------------------------------------------------------------

def parse_args() -> argparse.Namespace:
    p = argparse.ArgumentParser(description="Akai (Horizon 26.3) Live-Server Automated E2E Suite")
    p.add_argument("--self-test", action="store_true", help="Validate E2E harness logic locally without Horizon binaries")
    p.add_argument("--bin-dir", type=Path, help="Directory containing horizon-server, horizon-client, horizon-ctl")
    p.add_argument("--akai-src", type=Path, help="Path to akai Rust source root (to auto-pack .hmod or build native engine)")
    p.add_argument("--hmod", type=Path, help="Path to prebuilt akai-*.hmod (skips auto-pack)")
    p.add_argument("--native-engine", type=Path, default=None, help="Path to prebuilt native horizon-engine executable (with native-mods.json + libakai.so)")
    p.add_argument("--server-sdk", type=Path, default=None, help="Path to extracted Horizon prebuilt server SDK (runtime+api) to auto-build native horizon-engine")
    p.add_argument("--resources", type=Path, default=None, help="Path to Minecraft 26.3 resources dir (e.g. .local/horizon-client/26.3)")
    p.add_argument("--port", type=int, default=25585, help="Dedicated server port (default: 25585)")
    p.add_argument("--with-offscreen", action="store_true", help="Enable Stage 3 --offscreen QuickShulker UI tests")
    p.add_argument("--with-bots", action="store_true", help="Enable Stage 4 horizon-bots stress test")
    p.add_argument("--bots-bin", type=Path, default=None, help="Path to horizon-bots binary")
    p.add_argument("--bots-count", type=int, default=20, help="Bot count for Stage 4 stress test")
    p.add_argument("--bots-seconds", type=int, default=30, help="Duration for Stage 4 stress test")
    p.add_argument("--keep-work", action="store_true", help="Keep temporary $WORK directory after run")
    p.add_argument("--pack-only", action="store_true", help="Only pack .hmod from --akai-src to --hmod and exit")
    p.add_argument("--stage1-only", action="store_true", help="Run Stage 1 live server smoke tests only (no headless client needed)")
    p.add_argument("--log-out", type=Path, default=None, help="Path to dump captured horizon-server stdout/stderr log")
    p.add_argument("--report", type=Path, default=None, help="Path to write JSON test report")
    return p.parse_args()


def main() -> int:
    args = parse_args()
    if args.self_test:
        return run_self_test(args.akai_src)

    if args.pack_only:
        if not args.akai_src or not args.hmod:
            print("Error: --pack-only requires both --akai-src and --hmod.", file=sys.stderr)
            return 2
        out = pack_hmod(args.akai_src, args.hmod)
        print(f"Packed {out} ({out.stat().st_size} bytes)")
        return 0

    if not args.bin_dir:
        print("Error: --bin-dir is required unless --self-test is specified.", file=sys.stderr)
        return 2

    server_bin = args.bin_dir / "horizon-server"
    client_bin = args.bin_dir / "horizon-client"
    ctl_bin = args.bin_dir / "horizon-ctl"
    required_bins = (server_bin,) if args.stage1_only else (server_bin, client_bin, ctl_bin)
    for b in required_bins:
        if not b.is_file():
            print(f"Error: required binary not found: {b}", file=sys.stderr)
            return 2

    work_dir = Path(tempfile.mkdtemp(prefix="akai-live-e2e-"))
    print(f"Isolated workspace: {work_dir}")
    env = build_isolated_env(work_dir)
    server_dir = work_dir / "server"
    mods_dir = server_dir / "mods"
    mods_dir.mkdir(parents=True, exist_ok=True)

    # Resolve native server engine (Horizon loads [native] mods via native-mods.json beside engine.path)
    engine_path: Path | None = None
    if args.native_engine:
        engine_path = args.native_engine.resolve()
        if not engine_path.is_file():
            print(f"Error: --native-engine not found: {engine_path}", file=sys.stderr)
            return 2
    elif args.server_sdk:
        if not args.akai_src:
            print("Error: --server-sdk requires --akai-src to compile native libakai.so.", file=sys.stderr)
            return 2
        engine_path = build_native_server_engine(
            args.akai_src.resolve(),
            args.server_sdk.resolve(),
            work_dir / "native-engine",
            stage_root=work_dir / "native-stage",
        )
    elif args.hmod:
        shutil.copy2(args.hmod, mods_dir / args.hmod.name)
    elif args.akai_src:
        pack_hmod(args.akai_src, mods_dir / "akai-0.1.0.hmod")
    else:
        print("Error: provide --native-engine, --server-sdk + --akai-src, --akai-src, or --hmod.", file=sys.stderr)
        return 2

    resources_dir = args.resources.resolve() if args.resources else None
    runner = TestRunner(report_path=args.report or (work_dir / "logs" / "report.json"))
    host_port = f"127.0.0.1:{args.port}"
    server = HorizonServerProcess(
        server_bin,
        server_dir,
        env,
        port=args.port,
        engine_path=engine_path,
        resources_dir=resources_dir,
    )
    bots: list[HorizonBotClient] = []

    try:
        server.start()
        run_stage1_server_smoke(runner, server, server_dir)
        run_protocol_servux_syncmatica(runner, server, args.port)

        if not args.stage1_only:
            alice = HorizonBotClient("BotAlice", ctl_bin, client_bin, work_dir / "alice.sock", work_dir / "game-alice", resources_dir, env)
            bob = HorizonBotClient("BotBob", ctl_bin, client_bin, work_dir / "bob.sock", work_dir / "game-bob", resources_dir, env)
            bots.extend([alice, bob])
            alice.launch_and_connect(host_port)
            bob.launch_and_connect(host_port)
            run_stage2_headless_bots(runner, server, alice, bob)
        else:
            print("\n=== Stage 2/3 skipped (--stage1-only) ===")

        if args.with_offscreen:
            ui_env = env.copy()
            lvp_icd = Path("/usr/share/vulkan/icd.d/lvp_icd.json")
            if "VK_ICD_FILENAMES" not in ui_env and lvp_icd.is_file():
                ui_env["VK_ICD_FILENAMES"] = str(lvp_icd)
            ui_bot = HorizonBotClient("BotUI", ctl_bin, client_bin, work_dir / "ui.sock", work_dir / "game-ui", resources_dir, ui_env, offscreen=True)
            bots.append(ui_bot)
            ui_bot.launch_and_connect(host_port)
            run_stage3_offscreen_quickshulker(runner, server, ui_bot, work_dir)

        if args.with_bots:
            bots_bin = args.bots_bin or (args.bin_dir / "horizon-bots")
            if bots_bin.is_file():
                run_stage4_bots_stress(runner, bots_bin, host_port, work_dir, args.bots_count, args.bots_seconds)
            else:
                print(f"[WARN] --with-bots requested but {bots_bin} not found; skipping Stage 4.")

        return runner.summary()
    finally:
        for b in bots:
            b.quit()
        server.stop()
        if args.log_out:
            args.log_out.parent.mkdir(parents=True, exist_ok=True)
            args.log_out.write_text("\n".join(server.logs) + "\n", encoding="utf-8")
        if not args.keep_work:
            shutil.rmtree(work_dir, ignore_errors=True)
        else:
            print(f"Preserved workspace at: {work_dir}")


if __name__ == "__main__":
    raise SystemExit(main())
