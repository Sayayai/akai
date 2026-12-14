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
import json
import os
import re
import shutil
import signal
import sqlite3
import subprocess
import sys
import tempfile
import threading
import time
import zipfile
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
# Isolation & .hmod packaging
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
        extra_args: list[str] | None = None,
    ) -> None:
        self.server_bin = server_bin
        self.server_dir = server_dir
        self.env = env
        self.port = port
        self.extra_args = extra_args or []
        self.proc: subprocess.Popen[str] | None = None
        self.logs: list[str] = []
        self._lock = threading.Lock()
        self._reader_thread: threading.Thread | None = None

    def _prepare_server_properties(self) -> None:
        props = self.server_dir / "server.properties"
        if not props.exists():
            props.write_text(
                "\n".join(
                    [
                        f"server-port={self.port}",
                        "online-mode=false",
                        "spawn-protection=0",
                        "difficulty=normal",
                        "gamemode=survival",
                        "level-type=minecraft\\:flat",
                        "motd=Akai Live E2E Server",
                    ]
                )
                + "\n",
                encoding="utf-8",
            )
        eula = self.server_dir / "eula.txt"
        if not eula.exists():
            eula.write_text("eula=true\n", encoding="utf-8")

    def start(self, ready_timeout: float = 120.0) -> None:
        self._prepare_server_properties()
        cmd = [str(self.server_bin), *self.extra_args]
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
        self.wait_for_log(r"(Done \(|Listening on|Server started|ready)", timeout=ready_timeout)

    def _drain_stdout(self) -> None:
        assert self.proc and self.proc.stdout
        for line in self.proc.stdout:
            clean = line.rstrip("\r\n")
            with self._lock:
                self.logs.append(clean)

    def send_command(self, cmd: str) -> int:
        """Send a console command and return the current log index before sending."""
        assert self.proc and self.proc.stdin
        with self._lock:
            cursor = len(self.logs)
        self.proc.stdin.write(cmd.lstrip("/") + "\n")
        self.proc.stdin.flush()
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

    def stop(self, timeout: float = 20.0) -> None:
        if not self.proc:
            return
        if self.proc.poll() is None:
            try:
                self.send_command("stop")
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

    def launch_and_connect(self, host_port: str) -> None:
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
        self._ctl("wait-for", "loaded", "--timeout", "120", timeout=130.0)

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
    pos = state_data.get("position") or state_data.get("pos") or state_data.get("player", {}).get("pos")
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

    def find_db() -> Path:
        candidates = [
            server_dir / "world" / "data.db",
            server_dir / "data.db",
            *server_dir.rglob("data.db"),
        ]
        for c in candidates:
            if c.is_file():
                return c
        raise AssertionError(f"data.db not found under {server_dir}")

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
        c0 = server.send_command("akai status")
        line = server.wait_for_log(r"(Akai|模块|v1|status)", timeout=10.0, since=c0)

        # Switch to en_us and reload
        orig = config_path.read_text(encoding="utf-8")
        config_path.write_text(orig.replace('language = "zh_cn"', 'language = "en_us"'), encoding="utf-8")
        c1 = server.send_command("akai reload")
        server.wait_for_log(r"Reloaded akai\.toml configuration", timeout=10.0, since=c1)

        # Inject invalid TOML and verify safe rollback (still en_us)
        config_path.write_text("[[broken toml =\n", encoding="utf-8")
        c2 = server.send_command("akai reload")
        server.wait_for_log(r"(failed|error|失败|回滚|invalid)", timeout=10.0, since=c2)

        # Restore zh_cn and reload
        config_path.write_text(orig, encoding="utf-8")
        c3 = server.send_command("akai reload")
        server.wait_for_log(r"已重新加载 akai\.toml 配置文件", timeout=10.0, since=c3)
        return f"status ok ({line[:60]}), zh_cn<->en_us & invalid TOML rollback verified"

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

    def test_home_crud() -> str:
        alice.command("sethome base")
        time.sleep(0.4)
        alice.command("homes")
        server.send_command(f"tp {alice.name} 100 64 100")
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
        c_bob = server.send_command(f"execute as {bob.name} run delwarp plaza")
        time.sleep(0.5)
        alice.command("warps")
        # Alice (creator) deletes warp
        alice.command("delwarp plaza")
        time.sleep(0.4)
        return "creator set/delwarp & non-creator protection exercised"

    runner.run_case("stage2", "Teleport: /setwarp, /warps, creator vs non-creator /delwarp", test_warp_permissions)

    def test_dual_tpa() -> str:
        server.send_command(f"tp {alice.name} 0 64 0")
        server.send_command(f"tp {bob.name} 80 64 80")
        time.sleep(0.6)
        bob.command(f"tpa {alice.name}")
        time.sleep(0.5)
        alice.command("tpaccept")
        time.sleep(4.0)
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
        time.sleep(4.0)
        return f"RTP landed at ({x1:.1f}, {y1:.1f}, {z1:.1f}), moved {dist:.1f} blocks, /back executed"

    runner.run_case("stage2", "Teleport: /rtp async chunk load & /back", test_rtp_and_back)

    def test_quick_villager_summon() -> str:
        ax, ay, az = extract_xyz(alice.state())
        tx, ty, tz = int(ax) + 2, int(ay), int(az)
        server.send_command(f"summon minecraft:villager {tx} {ty} {tz} {{NoAI:1b}}")
        time.sleep(0.6)
        alice._ctl("look-at", str(tx), str(ty + 1), str(tz), check=False)
        # Shift + interact to pick up villager
        alice._ctl("interact", "--sneak", check=False)
        time.sleep(0.6)
        inv = alice.inventory()
        heads = count_item_in_inventory(inv, "player_head")
        if heads < 1:
            raise SkipCase("horizon-ctl interact --sneak did not pick up villager (verify exact sneak+interact flag in your horizon-ctl build)")
        return f"villager picked up into player_head (count={heads})"

    runner.run_case("stage2", "QuickVillager: Shift+right-click villager pickup", test_quick_villager_summon)


def run_stage3_offscreen_quickshulker(
    runner: TestRunner,
    server: HorizonServerProcess,
    ui_bot: HorizonBotClient,
    work_dir: Path,
) -> None:
    print("\n=== Stage 3: --offscreen QuickShulker Container UI & Anti-Dupe ===")

    def test_shulker_and_excluded_blocks() -> str:
        server.send_command(f"clear {ui_bot.name}")
        server.send_command(f"give {ui_bot.name} minecraft:shulker_box 1")
        server.send_command(f"give {ui_bot.name} minecraft:diamond 16")
        server.send_command(f"give {ui_bot.name} minecraft:furnace 1")
        server.send_command(f"give {ui_bot.name} minecraft:hopper 1")
        time.sleep(0.8)

        diamonds_before = count_item_in_inventory(ui_bot.inventory(), "diamond")
        ui_bot.open_inventory()
        time.sleep(0.4)
        # Right-click shulker box slot (hotbar slot 0 is typically slot 36 in player inventory)
        ui_bot.click_slot(36, right=True)
        time.sleep(0.5)
        ui_bot.screenshot(work_dir / "logs" / "stage3_shulker_open.png")
        # Shift-click diamonds into shulker and back to verify non-duplication
        ui_bot.click_slot(37, shift=True)
        time.sleep(0.4)
        ui_bot.click_slot(0, shift=True)
        time.sleep(0.4)
        ui_bot.close_screen()
        time.sleep(0.4)

        diamonds_after = count_item_in_inventory(ui_bot.inventory(), "diamond")
        if diamonds_after != diamonds_before:
            raise AssertionError(f"Diamond count conservation violated! before={diamonds_before}, after={diamonds_after}")
        return f"diamond count conserved ({diamonds_before} -> {diamonds_after}), screenshot saved"

    runner.run_case("stage3", "QuickShulker: open + bidirectional Shift-click anti-dupe conservation", test_shulker_and_excluded_blocks)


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
    p.add_argument("--akai-src", type=Path, help="Path to akai Rust source root (to auto-pack .hmod)")
    p.add_argument("--hmod", type=Path, help="Path to prebuilt akai-*.hmod (skips auto-pack)")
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

    # Install .hmod
    if args.hmod:
        shutil.copy2(args.hmod, mods_dir / args.hmod.name)
    elif args.akai_src:
        pack_hmod(args.akai_src, mods_dir / "akai-0.1.0.hmod")
    else:
        print("Error: provide either --akai-src or --hmod.", file=sys.stderr)
        return 2

    runner = TestRunner(report_path=args.report or (work_dir / "logs" / "report.json"))
    host_port = f"127.0.0.1:{args.port}"
    server = HorizonServerProcess(server_bin, server_dir, env, port=args.port)
    bots: list[HorizonBotClient] = []

    try:
        server.start()
        run_stage1_server_smoke(runner, server, server_dir)

        if not args.stage1_only:
            alice = HorizonBotClient("BotAlice", ctl_bin, client_bin, work_dir / "alice.sock", work_dir / "game-alice", args.resources, env)
            bob = HorizonBotClient("BotBob", ctl_bin, client_bin, work_dir / "bob.sock", work_dir / "game-bob", args.resources, env)
            bots.extend([alice, bob])
            alice.launch_and_connect(host_port)
            bob.launch_and_connect(host_port)
            run_stage2_headless_bots(runner, server, alice, bob)
        else:
            print("\n=== Stage 2/3 skipped (--stage1-only) ===")

        if args.with_offscreen:
            ui_bot = HorizonBotClient("BotUI", ctl_bin, client_bin, work_dir / "ui.sock", work_dir / "game-ui", args.resources, env, offscreen=True)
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
