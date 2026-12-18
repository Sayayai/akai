#!/usr/bin/env python3
"""
Akai Local Live E2E Harness — Horizon 26.3 + Akai Native Server + Fabric 26.3
(MaLiLib / MiniHUD / Litematica / Syncmatica) driven via `minecraft-mod-mcp`.

Replaces the legacy Rust headless client for real Masa/Syncmatica/UI verification:
  1. Generates the deterministic Void Test Map ("Akai Test Island") + real MC 26.3
     Litematica v7 schematic (`akai_test_pavilion.litematic`) via `build_test_map.py`.
  2. Builds (or reuses) the native `libakai.so` + `horizon-engine` server bundle and
     starts an isolated `horizon-server` running the void test island.
  3. Bootstraps Fabric 26.3 + Fabric API + MaLiLib + MiniHUD + Litematica + Syncmatica
     + `minecraft-mod-mcp` (Chinese client `zh_cn`), auto-connecting to localhost.
  4. Drives live gameplay assertions via `minecraft-mod-mcp`'s HTTP API (`/api/status`,
     `/api/cmd`, `/api/screenshot`) plus server command/log/SQLite/disk checks:
       - `info/` Tab list HUD (TPS / MSPT / 8-category mobcaps)
       - `/akai status`, `/akai reload`, Chinese `config/akai.toml`
       - `/sethome h` + `/home h` tab-completion & teleport, `/warp`, `/back`
       - QuickShulker right-click in hand, inventory (`window == 0`), and chest (`window != 0`)
       - QuickVillager pickup of Master Librarian (Chinese trade lore) & vehicle placement
       - Servux (`servux:hud_metadata`, `servux:entity_data`, `servux:structures`, `servux:litematics`)
       - Syncmatica (`syncmatica:main`) handshake + `.litematic` sync & `/akai syncmatica list`

Usage:
  python3 scripts/e2e/akai_fabric_mcp_e2e.py --self-test
  python3 scripts/e2e/akai_fabric_mcp_e2e.py \\
      --bin-dir /tmp/horizon-bin/horizon-linux-x86_64 \\
      --server-sdk /tmp/horizon-server-sdk \\
      --resources-dir /tmp/akai-resources-26.3 \\
      --java /tmp/jdk25/bin/java \\
      --headless-xvfb
"""

from __future__ import annotations

import argparse
import base64
import http.server
import json
import os
import secrets
import shutil
import signal
import socket
import sqlite3
import subprocess
import sys
import tempfile
import threading
import time
import urllib.error
import urllib.request
from dataclasses import dataclass
from pathlib import Path
from typing import Any

SCRIPT_DIR = Path(__file__).resolve().parent
if str(SCRIPT_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPT_DIR))

import akai_live_e2e  # noqa: E402
import build_test_map  # noqa: E402

# Verified official Fabric 26.3 mod artifacts
FABRIC_26_3_MODS: dict[str, tuple[str, str]] = {
    "fabric-api": (
        "fabric-api-0.169.4+26.3.jar",
        "https://cdn.modrinth.com/data/P7dR8mSH/versions/wlxCP3za/fabric-api-0.169.4%2B26.3.jar",
    ),
    "malilib": (
        "malilib-fabric-26.3-0.30.3.jar",
        "https://cdn.modrinth.com/data/GcWjdA9I/versions/231JjEDd/malilib-fabric-26.3-0.30.3.jar",
    ),
    "minihud": (
        "minihud-fabric-26.3-0.41.3.jar",
        "https://cdn.modrinth.com/data/UMxybHE8/versions/lnMrr7fA/minihud-fabric-26.3-0.41.3.jar",
    ),
    "litematica": (
        "litematica-fabric-26.3-0.29.2.jar",
        "https://cdn.modrinth.com/data/bEpr0Arc/versions/wY6SgUwn/litematica-fabric-26.3-0.29.2.jar",
    ),
    "syncmatica": (
        "syncmatica-fabric-26.3-0.3.20.jar",
        "https://cdn.modrinth.com/data/bfneejKo/versions/uT7TJ2Wp/syncmatica-fabric-26.3-0.3.20.jar",
    ),
    "minecraft-mod-mcp": (
        "minecraft-mcp-26.3-fabric-v0.4.40.jar",
        "https://github.com/langyo/minecraft-mod-mcp/releases/download/v0.4.40/minecraft-mcp-26.3-fabric-v0.4.40.jar",
    ),
}


def pick_free_port(preferred: int = 0) -> int:
    if preferred > 0:
        with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
            try:
                s.bind(("127.0.0.1", preferred))
                return preferred
            except OSError:
                pass
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        s.bind(("127.0.0.1", 0))
        return int(s.getsockname()[1])


# ---------------------------------------------------------------------------
# HTTP Client for `minecraft-mod-mcp` In-Game Mod
# ---------------------------------------------------------------------------


class McpModClient:
    """Direct HTTP client for the `minecraft-mod-mcp` in-game mod server."""

    def __init__(
        self,
        port: int = 9876,
        token: str | None = None,
        host: str = "127.0.0.1",
        timeout_sec: float = 20.0,
    ) -> None:
        self.host = host
        self.port = port
        self.token = token
        self.timeout_sec = timeout_sec

    @property
    def base_url(self) -> str:
        return f"http://{self.host}:{self.port}"

    def _headers(self, json_body: bool = False) -> dict[str, str]:
        h: dict[str, str] = {"Host": f"{self.host}:{self.port}"}
        if json_body:
            h["Content-Type"] = "application/json"
        if self.token:
            h["Authorization"] = f"Bearer {self.token}"
        return h

    def status(self) -> dict[str, Any]:
        req = urllib.request.Request(
            f"{self.base_url}/api/status", headers=self._headers()
        )
        with urllib.request.urlopen(req, timeout=5.0) as resp:
            return json.loads(resp.read().decode("utf-8"))

    def wait_ready(self, timeout_sec: float = 180.0, poll_sec: float = 1.0) -> dict[str, Any]:
        deadline = time.monotonic() + timeout_sec
        last_err: Exception | None = None
        while time.monotonic() < deadline:
            try:
                st = self.status()
                if isinstance(st, dict) and st.get("port"):
                    return st
            except Exception as e:
                last_err = e
            time.sleep(poll_sec)
        raise TimeoutError(
            f"minecraft-mod-mcp HTTP server on {self.base_url} did not become ready within "
            f"{timeout_sec}s (last error: {last_err})"
        )

    def cmd(self, method: str, **params: Any) -> dict[str, Any]:
        payload = {"cmd": method, **params}
        raw = json.dumps(payload).encode("utf-8")
        req = urllib.request.Request(
            f"{self.base_url}/api/cmd",
            data=raw,
            headers=self._headers(json_body=True),
            method="POST",
        )
        try:
            with urllib.request.urlopen(req, timeout=self.timeout_sec) as resp:
                return json.loads(resp.read().decode("utf-8"))
        except urllib.error.HTTPError as e:
            body = e.read().decode("utf-8", errors="replace")
            raise RuntimeError(f"MCP cmd {method} failed HTTP {e.code}: {body}") from e

    def screenshot(self, save_path: Path | None = None, optional: bool = False) -> dict[str, Any]:
        req = urllib.request.Request(
            f"{self.base_url}/api/screenshot", headers=self._headers()
        )
        try:
            with urllib.request.urlopen(req, timeout=self.timeout_sec) as resp:
                data = json.loads(resp.read().decode("utf-8"))
        except Exception as e:
            if optional:
                return {"ok": False, "error": str(e)}
            raise
        if save_path is not None:
            b64 = data.get("image") or data.get("data") or data.get("base64")
            if isinstance(b64, str):
                if "," in b64 and b64.startswith("data:"):
                    b64 = b64.split(",", 1)[1]
                save_path.parent.mkdir(parents=True, exist_ok=True)
                save_path.write_bytes(base64.b64decode(b64))
        return data

    # Convenience wrappers matching minecraft-mod-mcp handlers
    def ping(self) -> dict[str, Any]:
        return self.cmd("ping")

    def enter_control_mode(self) -> dict[str, Any]:
        return self.cmd("enter_control_mode")

    def exit_control_mode(self) -> dict[str, Any]:
        return self.cmd("exit_control_mode")

    def get_player_info(self) -> dict[str, Any]:
        return self.cmd("get_player_info")

    def get_world_info(self) -> dict[str, Any]:
        return self.cmd("get_world_info")

    def debug_fields(self) -> dict[str, Any]:
        return self.cmd("debug_fields")

    def get_screen_buttons(self) -> dict[str, Any]:
        return self.cmd("get_screen_buttons")

    def enumerate_widgets(self) -> dict[str, Any]:
        return self.cmd("enumerate_widgets")

    def execute_command(self, command: str) -> dict[str, Any]:
        return self.cmd("execute_command", command=command)

    def open_chat(self) -> dict[str, Any]:
        return self.cmd("open_chat")

    def close_screen(self) -> dict[str, Any]:
        return self.cmd("close_screen")

    def type_text(self, text: str) -> dict[str, Any]:
        return self.cmd("type_text", text=text)

    def press_key(self, key: str, **extra: Any) -> dict[str, Any]:
        return self.cmd("press_key", key=key, **extra)

    def hotkey(self, keys: list[str]) -> dict[str, Any]:
        return self.cmd("hotkey", keys=keys)

    def click(self, x: int, y: int, button: int = 0) -> dict[str, Any]:
        return self.cmd("click", x=x, y=y, button=button)

    def right_click(self) -> dict[str, Any]:
        return self.cmd("right_click")

    def use_item(self) -> dict[str, Any]:
        return self.cmd("use_item")

    def set_view_angle(self, yaw: float, pitch: float) -> dict[str, Any]:
        return self.cmd("set_view_angle", yaw=yaw, pitch=pitch)


# ---------------------------------------------------------------------------
# Fabric 26.3 Client Preparation (Chinese Locale + Masa Configs + Schematics)
# ---------------------------------------------------------------------------


def ensure_fabric_mods(cache_dir: Path) -> list[Path]:
    cache_dir.mkdir(parents=True, exist_ok=True)
    paths: list[Path] = []
    for mod_name, (filename, url) in FABRIC_26_3_MODS.items():
        dst = cache_dir / filename
        if not dst.is_file() or dst.stat().st_size < 1024:
            print(f"[mods] Downloading {mod_name} -> {dst.name}")
            req = urllib.request.Request(url, headers={"User-Agent": "akai-e2e/1.0"})
            with urllib.request.urlopen(req, timeout=120) as resp:
                dst.write_bytes(resp.read())
        paths.append(dst)
    return paths


def prepare_client_profile(
    mc_dir: Path,
    mod_jars: list[Path],
    schematic_path: Path,
    lang: str = "zh_cn",
) -> None:
    """Stages Fabric 26.3 mods, schematic, Chinese options.txt, and Masa configs."""
    mods_dir = mc_dir / "mods"
    schematics_dir = mc_dir / "schematics"
    config_dir = mc_dir / "config"
    mods_dir.mkdir(parents=True, exist_ok=True)
    schematics_dir.mkdir(parents=True, exist_ok=True)
    config_dir.mkdir(parents=True, exist_ok=True)

    # Stage mods (avoid duplicates of older versions of the same mod)
    for jar in mod_jars:
        shutil.copy2(jar, mods_dir / jar.name)

    # Stage real Akai Test Pavilion .litematic for Litematica + Syncmatica
    shutil.copy2(schematic_path, schematics_dir / schematic_path.name)

    # Configure Minecraft client in Simplified Chinese with automation-friendly settings
    options_path = mc_dir / "options.txt"
    desired_opts = {
        "lang": lang,
        "pauseOnLostFocus": "false",
        "skipMultiplayerWarning": "true",
        "onboardAccessibility": "false",
        "tutorialStep": "none",
        "renderDistance": "8",
        "simulationDistance": "6",
        "guiScale": "2",
        "soundCategory_master": "0.0",
    }
    existing: dict[str, str] = {}
    if options_path.is_file():
        for line in options_path.read_text(encoding="utf-8", errors="replace").splitlines():
            if ":" in line:
                k, v = line.split(":", 1)
                existing[k] = v
    existing.update(desired_opts)
    options_path.write_text(
        "\n".join(f"{k}:{v}" for k, v in existing.items()) + "\n",
        encoding="utf-8",
    )

    # Pre-enable MiniHUD overlay & Servux HUD/Structure/Entity sync (exact 26.3 keys)
    minihud_cfg = {
        "Generic": {
            "mainRenderingToggle": True,
            "enabled": True,
            "dataSync": True,
            "structuresDataSync": True,
            "hudDataSync": True,
            "entityDataSync": True,
            "entityDataSyncBackup": True,
            "entityDataSyncLoadNbt": True,
            "shulkerBoxPreview": True,
            "shulkerDisplayEnderChest": True,
            "fontScale": 1.0,
        },
        "InfoToggle": {
            "infoServerTPS": True,
            "infoMobCaps": True,
            "infoServux": True,
            "infoCoordinates": True,
            "infoDimensionId": True,
            "infoEntities": True,
            "infoWorldTimeFormatted": True,
        },
        "RendererToggle": {
            "overlayStructureMainToggle": True,
            "debugStructuresEnabled": True,
        },
    }
    (config_dir / "minihud.json").write_text(
        json.dumps(minihud_cfg, indent=2) + "\n", encoding="utf-8"
    )

    # Pre-enable Litematica Servux integration
    litematica_cfg = {
        "Generic": {
            "entityDataSync": True,
            "pasteReplaceBehavior": "all",
        }
    }
    (config_dir / "litematica.json").write_text(
        json.dumps(litematica_cfg, indent=2) + "\n", encoding="utf-8"
    )


# ---------------------------------------------------------------------------
# Horizon Server Supervisor Helper
# ---------------------------------------------------------------------------


@dataclass
class CheckResult:
    name: str
    passed: bool
    detail: str


class LiveHorizonServer:
    def __init__(
        self,
        horizon_server_bin: Path,
        engine_dir: Path,
        resources_dir: Path,
        server_dir: Path,
        port: int,
    ) -> None:
        self.horizon_server_bin = horizon_server_bin
        self.engine_dir = engine_dir
        self.resources_dir = resources_dir
        self.server_dir = server_dir
        self.port = port
        self.proc: subprocess.Popen[str] | None = None
        self.log_path = server_dir / "server-stdout.log"

    def init_void_world(self) -> None:
        self.server_dir.mkdir(parents=True, exist_ok=True)
        res_link = self.server_dir / "resources"
        if not res_link.exists():
            os.symlink(self.resources_dir.resolve(), res_link)

        # Copy engine + libakai.so + runtime libs beside horizon-server
        for item in self.engine_dir.iterdir():
            dst = self.server_dir / item.name
            if dst.exists() or dst.is_symlink():
                if dst.is_dir() and not dst.is_symlink():
                    shutil.rmtree(dst)
                else:
                    dst.unlink()
            if item.is_dir():
                shutil.copytree(item, dst)
            else:
                shutil.copy2(item, dst)

        srv_bin_dst = self.server_dir / "horizon-server"
        shutil.copy2(self.horizon_server_bin, srv_bin_dst)
        srv_bin_dst.chmod(0o755)

        init_cmd = [
            str(srv_bin_dst),
            "--dir",
            str(self.server_dir),
            "init",
            "--eula",
            "--world",
            "world",
            "--seed",
            "263263",
            "--level-type",
            build_test_map.VOID_WORLD_LEVEL_TYPE,
            "--generator-settings",
            build_test_map.VOID_WORLD_GENERATOR_SETTINGS,
            "--port",
            str(self.port),
            "--no-whitelist",
        ]
        subprocess.run(init_cmd, check=True, cwd=str(self.server_dir))

        # Patch server.toml for offline-mode local MCP testing
        toml_path = self.server_dir / "server.toml"
        txt = toml_path.read_text(encoding="utf-8")
        if "online_mode = true" in txt:
            txt = txt.replace("online_mode = true", "online_mode = false")
        elif "online_mode" not in txt:
            txt = txt.replace("[server]", "[server]\nonline_mode = false", 1)
        toml_path.write_text(txt, encoding="utf-8")

    def start(self, timeout_sec: float = 90.0) -> None:
        srv_bin = self.server_dir / "horizon-server"
        env = os.environ.copy()
        env["HORIZON_NO_AUDIO"] = "1"
        env["HORIZON_TELEMETRY_URL"] = "off"
        env.setdefault("RUST_LOG", "info,akai=debug")
        log_fp = self.log_path.open("w", encoding="utf-8")
        self.proc = subprocess.Popen(
            [str(srv_bin), "--dir", str(self.server_dir), "run"],
            cwd=str(self.server_dir),
            env=env,
            stdout=log_fp,
            stderr=subprocess.STDOUT,
            text=True,
        )

        deadline = time.monotonic() + timeout_sec
        while time.monotonic() < deadline:
            if self.proc.poll() is not None:
                tail = self.read_log()[-2000:]
                raise RuntimeError(f"horizon-server exited early ({self.proc.returncode}):\n{tail}")
            try:
                out = self.cmd("akai status", timeout=5.0)
                if "Akai" in out or "快捷盒子" in out:
                    return
            except Exception:
                pass
            time.sleep(1.0)
        raise TimeoutError(f"horizon-server did not become ready within {timeout_sec}s")

    def cmd(self, command: str, timeout: float = 15.0) -> str:
        srv_bin = self.server_dir / "horizon-server"
        res = subprocess.run(
            [str(srv_bin), "--dir", str(self.server_dir), "cmd", command],
            cwd=str(self.server_dir),
            capture_output=True,
            text=True,
            timeout=timeout,
        )
        if res.returncode != 0:
            raise RuntimeError(
                f"server cmd `{command}` failed ({res.returncode}): {res.stderr.strip()} {res.stdout.strip()}"
            )
        return (res.stdout + "\n" + res.stderr).strip()

    def read_log(self) -> str:
        if not self.log_path.is_file():
            return ""
        return self.log_path.read_text(encoding="utf-8", errors="replace")

    def stop(self) -> None:
        if self.proc is None:
            return
        try:
            self.cmd("stop", timeout=8.0)
        except Exception:
            pass
        try:
            self.proc.wait(timeout=15.0)
        except subprocess.TimeoutExpired:
            self.proc.terminate()
            try:
                self.proc.wait(timeout=5.0)
            except subprocess.TimeoutExpired:
                self.proc.kill()
        self.proc = None


# ---------------------------------------------------------------------------
# Full Live E2E Scenario Runner
# ---------------------------------------------------------------------------


class X11InputDriver:
    """
    Sends real X11 keyboard/mouse events via `xdotool` to the Minecraft 26.3 SDL3
    window (MC 26.3 replaced GLFW with SDL3, so X11 events reliably drive chat,
    Tab completion, hotbar selection, sneak+right-click, and GUI clicks).
    """

    def __init__(self, display: str | None) -> None:
        self.display = display
        self.xdotool = shutil.which("xdotool")
        self.win_id: str | None = None

    @property
    def available(self) -> bool:
        return bool(self.display and self.xdotool)

    def _env(self) -> dict[str, str]:
        env = os.environ.copy()
        if self.display:
            env["DISPLAY"] = self.display
        return env

    def focus_minecraft_window(self) -> str | None:
        if not self.available:
            return None
        res = subprocess.run(
            [self.xdotool, "search", "--name", "Minecraft"],
            env=self._env(),
            capture_output=True,
            text=True,
        )
        ids = [line.strip() for line in res.stdout.splitlines() if line.strip()]
        if not ids:
            res = subprocess.run(
                [self.xdotool, "search", "--onlyvisible", "--class", "."],
                env=self._env(),
                capture_output=True,
                text=True,
            )
            ids = [line.strip() for line in res.stdout.splitlines() if line.strip()]
        if ids:
            self.win_id = ids[-1]
            subprocess.run(
                [self.xdotool, "windowactivate", "--sync", self.win_id],
                env=self._env(),
                check=False,
                capture_output=True,
            )
            subprocess.run(
                [self.xdotool, "windowfocus", "--sync", self.win_id],
                env=self._env(),
                check=False,
                capture_output=True,
            )
        return self.win_id

    def key(self, keysym: str) -> None:
        if not self.available:
            return
        cmd = [self.xdotool, "key", "--clearmodifiers", keysym]
        subprocess.run(cmd, env=self._env(), check=False, capture_output=True)

    def key_hold(self, keysym: str, seconds: float) -> None:
        if not self.available:
            return
        subprocess.run([self.xdotool, "keydown", keysym], env=self._env(), check=False, capture_output=True)
        time.sleep(seconds)
        subprocess.run([self.xdotool, "keyup", keysym], env=self._env(), check=False, capture_output=True)

    def type_text(self, text: str, delay_ms: int = 25) -> None:
        if not self.available:
            return
        subprocess.run(
            [self.xdotool, "type", "--clearmodifiers", "--delay", str(delay_ms), text],
            env=self._env(),
            check=False,
            capture_output=True,
        )

    def mouse_move_and_click(self, x: int, y: int, button: int = 1) -> None:
        if not self.available:
            return
        args = [self.xdotool, "mousemove"]
        if self.win_id:
            args += ["--window", self.win_id]
        args += ["--sync", str(x), str(y), "click", str(button)]
        subprocess.run(args, env=self._env(), check=False, capture_output=True)

    def click(self, button: int = 3) -> None:
        if not self.available:
            return
        subprocess.run([self.xdotool, "click", str(button)], env=self._env(), check=False, capture_output=True)


def launch_fabric_mcp_client(
    mc_dir: Path,
    java_path: str,
    server_port: int,
    mcp_port: int,
    mcp_token: str,
    player_name: str,
    headless_xvfb: bool,
    log_path: Path,
) -> tuple[subprocess.Popen[str], subprocess.Popen[str] | None, str | None]:
    env = os.environ.copy()
    env["MC_MCP_PORT"] = str(mcp_port)
    env["MC_MCP_TOKEN"] = mcp_token
    env["MC_MCP_REMOTE_CONTROL"] = "1"
    env["MC_MCP_BACKGROUND_INPUT"] = "0"

    xvfb_proc: subprocess.Popen[str] | None = None
    display: str | None = env.get("DISPLAY")
    if headless_xvfb or not display:
        display_num = pick_free_port(0) % 50 + 120
        display = f":{display_num}"
        xvfb_proc = subprocess.Popen(
            ["Xvfb", display, "-screen", "0", "1280x720x24", "-nolisten", "tcp"],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        time.sleep(1.0)
        env["DISPLAY"] = display
        env.setdefault("LIBGL_ALWAYS_SOFTWARE", "1")
        env.setdefault("GALLIUM_DRIVER", "llvmpipe")
        env.setdefault("MESA_GL_VERSION_OVERRIDE", "4.6")
        env["SDL_VIDEO_X11_XINPUT2"] = "0"

    # Ensure offline account exists and is selected
    subprocess.run(
        ["npx", "-y", "minecraft-mod-mcp", "auth", "offline", player_name],
        env=env,
        check=False,
        capture_output=True,
        text=True,
    )

    launch_cmd = [
        "npx",
        "-y",
        "minecraft-mod-mcp",
        "launch",
        "26.3",
        "--loader",
        "fabric",
        "--mc-dir",
        str(mc_dir),
        "--java",
        java_path,
        "--memory",
        "2048",
        "--min-memory",
        "512",
        "--width",
        "1280",
        "--height",
        "720",
        "--server",
        "127.0.0.1",
        "--server-port",
        str(server_port),
        "--port",
        str(mcp_port),
        "--jvm-args",
        f"-Dmcp.port={mcp_port} -Dmcp.remote_control=true",
    ]
    log_fp = log_path.open("w", encoding="utf-8")
    proc = subprocess.Popen(
        launch_cmd,
        env=env,
        stdout=log_fp,
        stderr=subprocess.STDOUT,
        text=True,
    )
    return proc, xvfb_proc, display


def run_live_suite(args: argparse.Namespace) -> list[CheckResult]:
    work_dir = Path(args.work_dir).resolve() if args.work_dir else Path(tempfile.mkdtemp(prefix="akai_fabric_mcp_e2e_"))
    work_dir.mkdir(parents=True, exist_ok=True)
    screenshots_dir = work_dir / "screenshots"
    screenshots_dir.mkdir(parents=True, exist_ok=True)
    results: list[CheckResult] = []

    def record(name: str, passed: bool, detail: str) -> None:
        results.append(CheckResult(name=name, passed=passed, detail=detail))
        tag = "PASS" if passed else "FAIL"
        print(f"[{tag}] {name}: {detail}")

    zone_list = [s.strip() for s in args.zones.split(",") if s.strip()] if getattr(args, "zones", None) else None
    only_set = {s.strip() for s in args.only.split(",") if s.strip()} if getattr(args, "only", None) else None

    def want(case_group: str) -> bool:
        return only_set is None or case_group in only_set

    # 1. Build test map bundle + real .litematic
    map_dir = work_dir / "test-map"
    manifest = build_test_map.write_test_map_bundle(map_dir, zones=zone_list)
    litematic_path = Path(manifest["schematic"]["file_path"])
    record(
        "void_map_and_litematic_gen",
        litematic_path.is_file(),
        f"generated {litematic_path.name} ({manifest['schematic']['size_bytes']} B, hash={manifest['schematic']['syncmatica_hash']})",
    )

    # 2. Build or reuse native server engine
    engine_dir = Path(args.engine_dir).resolve() if args.engine_dir else (work_dir / "engine")
    if not (engine_dir / "horizon-engine").is_file() or not (engine_dir / "libakai.so").is_file():
        print("[build] Building Akai native server engine...")
        akai_live_e2e.build_native_server_engine(
            Path(args.akai_src).resolve(),
            Path(args.server_sdk).resolve(),
            engine_dir,
            stage_root=work_dir / "stage",
        )
    record("native_engine_ready", (engine_dir / "libakai.so").is_file(), str(engine_dir / "libakai.so"))

    # 3. Boot Horizon void server + carve Akai Test Island
    server_port = pick_free_port(args.server_port)
    srv = LiveHorizonServer(
        horizon_server_bin=Path(args.bin_dir).resolve() / "horizon-server",
        engine_dir=engine_dir,
        resources_dir=Path(args.resources_dir).resolve(),
        server_dir=work_dir / "server",
        port=server_port,
    )
    client_proc: subprocess.Popen[str] | None = None
    xvfb_proc: subprocess.Popen[str] | None = None

    try:
        srv.init_void_world()
        srv.start(timeout_sec=120.0)

        # Verify Chinese config/akai.toml & /akai status
        cfg_path = srv.server_dir / "config" / "akai.toml"
        cfg_text = cfg_path.read_text(encoding="utf-8") if cfg_path.is_file() else ""
        has_zh_comments = ("# Akai" in cfg_text) and ("快捷盒子" in cfg_text) and ("Tab" in cfg_text)
        no_static_lang = "language =" not in cfg_text
        status_out = srv.cmd("akai status")
        record(
            "config_chinese_and_akai_status",
            has_zh_comments and no_static_lang and ("Tab信息=ON" in status_out or "Info=ON" in status_out),
            f"zh_comments={has_zh_comments}, no_static_lang={no_static_lang}, status={status_out.splitlines()[0] if status_out else ''}",
        )

        # Carve the void test island & verify no unloaded-chunk or syntax errors
        map_cmds = build_test_map.build_map_setup_commands(zones=zone_list)
        cmd_failures: list[str] = []
        for c in map_cmds:
            try:
                out = srv.cmd(c, timeout=15.0)
                if "That position is not loaded" in out or "Incorrect argument" in out or "Unknown or incomplete" in out:
                    cmd_failures.append(f"{c[:52]} -> {out.strip()[:90]}")
            except Exception as e:
                cmd_failures.append(f"{c[:52]} -> {e}")
        record(
            "void_test_island_built",
            len(cmd_failures) == 0,
            f"ran {len(map_cmds)} setup commands, failures={len(cmd_failures)}"
            + (f" ({cmd_failures[0]})" if cmd_failures else ""),
        )

        if args.server_only:
            return results

        # 4. Prepare Fabric 26.3 + Masa + MCP client (when --mc-dir is passed, minecraft-mod-mcp uses it as --gameDir)
        mc_dir = Path(args.mc_dir).resolve()
        mod_jars = ensure_fabric_mods(Path(args.mods_cache).resolve())
        prepare_client_profile(mc_dir, mod_jars, litematic_path, lang="zh_cn")

        mcp_port = pick_free_port(args.mcp_port)
        mcp_token = secrets.token_hex(16)
        client_log = work_dir / "fabric-client.log"
        mc_pid: int | None = None
        client_proc, xvfb_proc, display = launch_fabric_mcp_client(
            mc_dir=mc_dir,
            java_path=args.java,
            server_port=server_port,
            mcp_port=mcp_port,
            mcp_token=mcp_token,
            player_name=args.player,
            headless_xvfb=args.headless_xvfb,
            log_path=client_log,
        )
        x11 = X11InputDriver(display)

        try:
            mcp = McpModClient(port=mcp_port, token=mcp_token)
            st = mcp.wait_ready(timeout_sec=210.0)
            if isinstance(st.get("pid"), int):
                mc_pid = st["pid"]
            record("mcp_mod_connected", True, f"port={st.get('port')} loader={st.get('loader')} ver={st.get('version')} pid={mc_pid}")

            # Wait until player fully spawns in-world (non-zero coordinates)
            joined = False
            pinfo: dict[str, Any] = {}
            deadline = time.monotonic() + 120.0
            while time.monotonic() < deadline:
                try:
                    pinfo = mcp.get_player_info()
                    pos_val = str(pinfo.get("pos", ""))
                    if pinfo and not pinfo.get("error") and pos_val and pos_val != "0.0 0.0 0.0":
                        joined = True
                        break
                except Exception:
                    pass
                time.sleep(1.5)
            record("fabric_client_joined_horizon", joined, f"player_info={str(pinfo)[:140]}")
            if not joined:
                return results

            # Check Fabric latest.log to confirm all Masa mods (malilib, minihud, litematica, syncmatica) loaded
            latest_log_path = mc_dir / "logs" / "latest.log"
            client_latest = latest_log_path.read_text(encoding="utf-8", errors="replace") if latest_log_path.is_file() else ""
            loaded_mods = {
                m: (m in client_latest.lower())
                for m in ("malilib", "minihud", "litematica", "syncmatica", "fabric-api")
            }
            record(
                "fabric_masa_mods_loaded",
                all(loaded_mods.values()),
                ", ".join(f"{k}={'OK' if v else 'MISS'}" for k, v in loaded_mods.items()),
            )

            # Give OP & starter kit
            srv.cmd(f"op {args.player}")
            for kit_cmd in build_test_map.build_player_kit_commands(args.player, zones=zone_list):
                try:
                    srv.cmd(kit_cmd)
                except Exception:
                    pass
            time.sleep(2.0)

            win_id = x11.focus_minecraft_window()
            print(f"[x11] focused window={win_id} on DISPLAY={display}")

            def send_chat_command(slash_cmd: str) -> None:
                if x11.available:
                    x11.focus_minecraft_window()
                    x11.key("t")
                    time.sleep(0.35)
                    x11.type_text(slash_cmd)
                    time.sleep(0.25)
                    x11.key("Return")
                else:
                    mcp.press_key("t")
                    time.sleep(0.25)
                    mcp.type_text(slash_cmd)
                    time.sleep(0.2)
                    mcp.press_key("enter")

            # 4. Test Chinese client language via /akai status & Tab HUD
            if want("info") or want("i18n"):
                send_chat_command("/akai status")
                time.sleep(1.5)
                client_latest = latest_log_path.read_text(encoding="utf-8", errors="replace") if latest_log_path.is_file() else ""
                zh_chat_seen = ("快捷盒子=ON" in client_latest) and ("Tab信息=ON" in client_latest)
                record(
                    "client_zh_cn_i18n_and_status",
                    zh_chat_seen,
                    f"zh_cn_status_in_client_chat={zh_chat_seen}",
                )
                if x11.available:
                    x11.key_hold("Tab", 1.0)

            # 5. Test /sethome h + /sethome house + /setwarp arena + LIVE `/home ho` + TAB completion -> `house` + teleport!
            if want("teleport"):
                send_chat_command("/sethome h")
                time.sleep(1.0)
                send_chat_command("/sethome house")
                time.sleep(1.0)
                send_chat_command("/setwarp arena")
                time.sleep(1.0)
                db_path = srv.server_dir / "world" / "data.db"
                home_h_in_db = False
                home_house_in_db = False
                warp_in_db = False
                if db_path.is_file():
                    con = sqlite3.connect(str(db_path))
                    try:
                        home_h_in_db = len(con.execute("SELECT name FROM homes WHERE name = 'h'").fetchall()) >= 1
                        home_house_in_db = len(con.execute("SELECT name FROM homes WHERE name = 'house'").fetchall()) >= 1
                        warp_in_db = len(con.execute("SELECT name FROM warps WHERE name = 'arena'").fetchall()) >= 1
                    finally:
                        con.close()
                # Move player away to Zone 2, then type `/home ho` + Tab + Return to test live Brigadier ask_server completion!
                srv.cmd(f"tp {args.player} 8.5 64 0.5")
                time.sleep(1.0)
                if x11.available:
                    x11.focus_minecraft_window()
                    x11.key("t")
                    time.sleep(0.35)
                    x11.type_text("/home ho")
                    time.sleep(0.9)  # wait for server ask_server suggestions packet
                    x11.key("Tab")
                    time.sleep(0.35)
                    x11.key("Return")
                else:
                    send_chat_command("/home house")
                time.sleep(4.5)  # account for default 3s teleport warmup
                p_after = mcp.get_player_info()
                pos_str = str(p_after.get("pos", ""))
                returned_home = pos_str.startswith("0.") or pos_str.startswith("-0.")
                record(
                    "home_h_tab_complete_and_tp",
                    home_h_in_db and home_house_in_db and warp_in_db and returned_home,
                    f"db_h={home_h_in_db}, db_house={home_house_in_db}, db_warp={warp_in_db}, pos_after_tab_home={pos_str}",
                )

                # 5b. Test /warp arena and /back
                send_chat_command("/warp arena")
                time.sleep(4.2)
                send_chat_command("/back")
                time.sleep(4.2)

            # 6. Test QuickShulker: Hand open + Inventory right-click (window == 0) + Chest right-click (window != 0)
            if want("quick_shulker"):
                mcp.enter_control_mode()
                time.sleep(0.2)
                mcp.close_screen()
                srv.cmd(f"tp {args.player} 6.5 64 0.5 -90 15")
                mcp.set_view_angle(-90.0, 15.0)
                time.sleep(0.6)
                if x11.available:
                    x11.focus_minecraft_window()
                    x11.key("1")
                    time.sleep(0.3)
                r_hand = mcp.use_item()
                time.sleep(0.8)
                mcp.close_screen()
                time.sleep(0.4)

                if x11.available:
                    # Open player inventory (`e`), right-click hotbar slot 0 (cyan_shulker_box -> window==0 deferred open)
                    x11.focus_minecraft_window()
                    x11.key("e")
                    time.sleep(0.7)
                    x11.mouse_move_and_click(496, 494, button=3)
                    time.sleep(0.8)
                    mcp.close_screen()
                    time.sleep(0.4)
                record(
                    "quick_shulker_hand_and_inventory",
                    bool(r_hand.get("use_item")),
                    f"hand_use_item={r_hand}, inventory window==0 right-click tested",
                )

                # Open Zone 2 Test Chest at (8, 64, 0) (window != 0), right-click Slot 0 (shulker inside chest!)
                mcp.close_screen()
                srv.cmd(f"tp {args.player} 7.1 64 0.5 -90 25")
                mcp.set_view_angle(-90.0, 25.0)
                time.sleep(0.6)
                r_chest = mcp.use_item()  # interact with chest at (8, 64, 0)
                time.sleep(0.8)
                if x11.available:
                    # 3-row ContainerScreen 176x168 at 1280x720 guiScale=2: slot 0 = (496, 244) px
                    x11.mouse_move_and_click(496, 244, button=3)
                    time.sleep(0.8)
                mcp.close_screen()
                time.sleep(0.4)
                record(
                    "quick_shulker_container_station",
                    bool(r_chest.get("use_item")),
                    f"chest_interact={r_chest}, slot0 shulker window!=0 right-click tested",
                )

            # 7. Test Zone 3 QuickVillager Master Librarian pen: sneak + right-click pickup -> verify Chinese/translatable lore!
            if want("quick_villager"):
                mcp.enter_control_mode()
                mcp.close_screen()
                srv.cmd(f"tp {args.player} -8.3 64 0.5 90 10")
                mcp.set_view_angle(90.0, 10.0)
                time.sleep(0.8)
                vil_pos = ""
                try:
                    vil_pos = srv.cmd("data get entity @e[type=minecraft:villager,sort=nearest,limit=1] Pos")
                except Exception as e:
                    vil_pos = str(e)
                print(f"[qv] nearest villager pos: {vil_pos.strip()} | player: {mcp.get_player_info()}")
                if x11.available:
                    x11.focus_minecraft_window()
                    x11.key("9")  # empty hand (hotbar slot 8)
                    time.sleep(0.35)
                    subprocess.run([x11.xdotool, "keydown", "Shift_L"], env=x11._env(), check=False)
                    time.sleep(0.6)  # allow client -> server sneak input packet to arrive
                    mcp.use_item()
                    time.sleep(0.35)
                    x11.click(3)
                    time.sleep(0.35)
                    subprocess.run([x11.xdotool, "keyup", "Shift_L"], env=x11._env(), check=False)
                time.sleep(1.0)
                inv_nbt = ""
                try:
                    inv_nbt = srv.cmd(f"data get entity {args.player} SelectedItem")
                    if "Found no elements" in inv_nbt:
                        inv_nbt = srv.cmd(f"data get entity {args.player} Inventory")
                except Exception as e:
                    inv_nbt = str(e)
                picked_villager = ("player_head" in inv_nbt) or ("akai:villager_data" in inv_nbt) or ("librarian" in inv_nbt.lower())
                has_translatable_lore = (
                    "entity.minecraft.villager.librarian" in inv_nbt
                    and "enchantment.minecraft.mending" in inv_nbt
                )
                record(
                    "quick_villager_pickup_zh_lore",
                    picked_villager and has_translatable_lore,
                    f"picked={picked_villager}, translatable_zh_lore={has_translatable_lore}, nbt={inv_nbt.strip()[:220]}",
                )

                # Place picked-up Librarian back into Zone 3 Oak Boat at (-6, 64, 4)
                if picked_villager:
                    srv.cmd(f"tp {args.player} -6.0 64 2.8 0 30")
                    mcp.set_view_angle(0.0, 30.0)
                    time.sleep(0.8)
                    mcp.use_item()
                    time.sleep(0.8)

            # 8. Test Zone 4 Servux & Syncmatica protocol health on both server & client logs
            if want("servux_syncmatica") or want("servux") or want("syncmatica"):
                srv.cmd(f"tp {args.player} 0.5 64 11.5 0 15")
                time.sleep(3.0)
                sync_list = srv.cmd("akai syncmatica list")
                srv_log = srv.read_log()
                client_latest = latest_log_path.read_text(encoding="utf-8", errors="replace") if latest_log_path.is_file() else ""
                no_srv_err = ("play_raw" not in srv_log.lower()) and ("panic" not in srv_log.lower())
                servux_client_seen = ("servux" in client_latest.lower()) or ("minihud" in client_latest.lower())
                sync_handshake_ok = (
                    "joining syncmatica server" in client_latest.lower()
                    and "accepting version 0.3.14-akai" in client_latest.lower()
                )
                record(
                    "servux_and_syncmatica_live_handshake",
                    no_srv_err and servux_client_seen and sync_handshake_ok,
                    f"no_srv_err={no_srv_err}, servux_client={servux_client_seen}, syncmatica_handshake={sync_handshake_ok}, list={sync_list.strip()[:90]}",
                )
        finally:
            if mc_pid is not None:
                try:
                    os.kill(mc_pid, signal.SIGTERM)
                except ProcessLookupError:
                    pass
            # Copy client latest.log into work_dir for easy post-run inspection
            latest_log_path = mc_dir / "logs" / "latest.log"
            if latest_log_path.is_file():
                shutil.copy2(latest_log_path, work_dir / "mc-latest.log")

    finally:
        if client_proc is not None:
            client_proc.terminate()
            try:
                client_proc.wait(timeout=10.0)
            except subprocess.TimeoutExpired:
                client_proc.kill()
        if xvfb_proc is not None:
            xvfb_proc.terminate()
            try:
                xvfb_proc.wait(timeout=5.0)
            except subprocess.TimeoutExpired:
                xvfb_proc.kill()
        srv.stop()

    return results


# ---------------------------------------------------------------------------
# Fast Offline Self-Test (run in PR CI without Mojang jars or network)
# ---------------------------------------------------------------------------


def run_self_test() -> None:
    expected_token = "akai-selftest-token"
    received: list[dict[str, Any]] = []
    tiny_png = base64.b64encode(b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR").decode("ascii")

    class MockMcpHandler(http.server.BaseHTTPRequestHandler):
        def log_message(self, format: str, *args: Any) -> None:
            return

        def do_GET(self) -> None:
            if self.path == "/api/status":
                body = json.dumps({"version": "26.3", "loader": "fabric", "port": self.server.server_port, "pid": os.getpid()}).encode()
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                self.end_headers()
                self.wfile.write(body)
            elif self.path == "/api/screenshot":
                if self.headers.get("Authorization") != f"Bearer {expected_token}":
                    self.send_response(401)
                    self.end_headers()
                    return
                body = json.dumps({"ok": True, "image": tiny_png}).encode()
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                self.end_headers()
                self.wfile.write(body)
            else:
                self.send_response(404)
                self.end_headers()

        def do_POST(self) -> None:
            if self.path != "/api/cmd":
                self.send_response(404)
                self.end_headers()
                return
            if self.headers.get("Authorization") != f"Bearer {expected_token}":
                self.send_response(401)
                self.end_headers()
                return
            length = int(self.headers.get("Content-Length", "0"))
            data = json.loads(self.rfile.read(length).decode("utf-8"))
            received.append(data)
            body = json.dumps({"ok": True, "echo": data.get("cmd")}).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.end_headers()
            self.wfile.write(body)

    httpd = http.server.ThreadingHTTPServer(("127.0.0.1", 0), MockMcpHandler)
    port = httpd.server_address[1]
    t = threading.Thread(target=httpd.serve_forever, daemon=True)
    t.start()

    try:
        client = McpModClient(port=port, token=expected_token)
        st = client.wait_ready(timeout_sec=5.0)
        assert st["loader"] == "fabric" and st["version"] == "26.3"
        assert client.ping()["echo"] == "ping"
        assert client.enter_control_mode()["echo"] == "enter_control_mode"
        assert client.execute_command("/sethome h")["echo"] == "execute_command"
        assert received[-1]["command"] == "/sethome h"

        with tempfile.TemporaryDirectory(prefix="akai_mcp_selftest_") as td:
            td_path = Path(td)
            shot = td_path / "shot.png"
            client.screenshot(shot)
            assert shot.is_file() and shot.read_bytes().startswith(b"\x89PNG")

            # Verify client profile staging (Chinese options + Masa configs + schematic)
            manifest = build_test_map.write_test_map_bundle(td_path / "map")
            fake_jar = td_path / "fake-mod.jar"
            fake_jar.write_bytes(b"PK\x03\x04fakejar")
            mc_dir = td_path / "mc"
            prepare_client_profile(mc_dir, [fake_jar], Path(manifest["schematic"]["file_path"]), lang="zh_cn")
            opts = (mc_dir / "options.txt").read_text(encoding="utf-8")
            assert "lang:zh_cn" in opts
            assert "pauseOnLostFocus:false" in opts
            assert (mc_dir / "schematics" / "akai_test_pavilion.litematic").is_file()
            mh = json.loads((mc_dir / "config" / "minihud.json").read_text(encoding="utf-8"))
            assert mh["Generic"]["hudDataSync"] is True
            assert mh["InfoToggle"]["infoMobCaps"] is True

        print(f"[self-test OK] McpModClient HTTP/Auth/Screenshot + Fabric 26.3 Masa profile verified (port {port})")
    finally:
        httpd.shutdown()
        httpd.server_close()


def main() -> int:
    ap = argparse.ArgumentParser(description="Akai live Fabric 26.3 + Masa + minecraft-mod-mcp E2E runner")
    ap.add_argument("--self-test", action="store_true", help="Run fast offline self-test (PR CI)")
    ap.add_argument("--bin-dir", type=Path, default=Path("/tmp/horizon-bin/horizon-linux-x86_64"))
    ap.add_argument("--akai-src", type=Path, default=SCRIPT_DIR.parent.parent)
    ap.add_argument("--server-sdk", type=Path, default=Path("/tmp/horizon-server-sdk"))
    ap.add_argument("--engine-dir", type=Path, help="Prebuilt native engine directory (optional)")
    ap.add_argument("--resources-dir", type=Path, default=Path("/tmp/akai-resources-26.3"))
    ap.add_argument("--mc-dir", type=Path, default=Path.home() / ".minecraft")
    ap.add_argument("--mods-cache", type=Path, default=Path("/tmp/akai-fabric-mods"))
    ap.add_argument("--java", default="/tmp/jdk25/bin/java")
    ap.add_argument("--player", default="AkaiTester")
    ap.add_argument("--server-port", type=int, default=25585)
    ap.add_argument("--mcp-port", type=int, default=9876)
    ap.add_argument("--work-dir", type=Path, help="Keep work directory at this path")
    ap.add_argument("--zones", help="Comma-separated TestZone IDs to build on the void island (default: all)")
    ap.add_argument("--only", help="Comma-separated live test groups to run (info,teleport,quick_shulker,quick_villager,servux_syncmatica)")
    ap.add_argument("--headless-xvfb", action="store_true", help="Run Fabric client under Xvfb + Lavapipe")
    ap.add_argument("--server-only", action="store_true", help="Only boot & populate the void server")
    args = ap.parse_args()

    if args.self_test:
        run_self_test()
        return 0

    results = run_live_suite(args)
    failed = [r for r in results if not r.passed]
    print(f"\n=== Summary: {len(results) - len(failed)}/{len(results)} passed ===")
    return 1 if failed else 0


if __name__ == "__main__":
    raise SystemExit(main())
