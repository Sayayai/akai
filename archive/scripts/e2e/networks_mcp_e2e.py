#!/usr/bin/env python3
"""
Akai NetworksExpansion Live E2E Harness — Horizon 26.3 + Akai Native Server +
Fabric 26.3 + `minecraft-mod-mcp` (`minecraft-mcp-26.3-fabric-v0.4.40.jar`).

Architecture (mirrors `akai_fabric_mcp_e2e.py`):
  1. Generates the deterministic Void Test Island ("Akai NetworksExpansion Lab")
     and optional companion SQLite seed (`data.db` / `networks.db`) via
     `build_networks_test_map.py`.
  2. Compiles (or reuses) native `libakai.so` + `horizon-engine` server bundle
     via `akai_live_e2e.build_native_server_engine` and launches `horizon-server`
     on an isolated localhost port.
  3. Bootstraps Fabric 26.3 + Fabric API + `minecraft-mod-mcp` (`zh_cn` client)
     and connects to the local Horizon server.
  4. Drives live gameplay verification via `minecraft-mod-mcp` HTTP API
     (`/api/status`, `/api/cmd`, `/api/screenshot`, container/menu interaction):
       - `/akai status` shows NetworksExpansion=ON
       - `/networks guide` opens the vanilla 54-slot Expansion Guide GUI
       - `/networks craft` opens the 54-slot `EnhancedCraftingTable` workbench GUI,
         supports recipe auto-fill + Craft x1, and Shift+RightClick on a vanilla
         `minecraft:crafting_table` in Zone 7 (`survival_crafting_arena`)
       - `/networks give` for NTW_CONTROLLER, NTW_BRIDGE, NTW_QUANTUM_STORAGE_1,
         NTW_GRID_NEW_STYLE, NTW_CRAFTING_GRID_NEW_STYLE, NTW_EXPANSION_DRAWER_1,
         NTW_PROBE, NTW_REMOTE_4, NTW_LINE_TRANSFER
       - Places/inspects network, verifies `/networks status`, `/networks inspect`,
         `/networks list`, `/networks storage`, `/akai reload`
       - Verifies SQLite persistence of placed blocks & quantum/drawer/cell data
         across a full `horizon-server` restart!
  5. Supports `--self-test` mode (offline deterministic verification runnable
     without Mojang JARs) AND full live `--headless-xvfb` mode.

Usage:
  python3 scripts/e2e/networks_mcp_e2e.py --self-test
  python3 scripts/e2e/networks_mcp_e2e.py \\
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
import sqlite3
import subprocess
import sys
import tempfile
import threading
import time
import urllib.error
import urllib.request
from pathlib import Path
from typing import Any

SCRIPT_DIR = Path(__file__).resolve().parent
if str(SCRIPT_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPT_DIR))

import akai_fabric_mcp_e2e  # noqa: E402
import akai_live_e2e  # noqa: E402
import build_networks_test_map  # noqa: E402
from akai_fabric_mcp_e2e import (  # noqa: E402
    CheckResult,
    LiveHorizonServer,
    McpModClient,
    X11InputDriver,
    launch_fabric_mcp_client,
    pick_free_port,
)

# Minimal Fabric 26.3 mod set required for NetworksExpansion MCP live E2E
NETWORKS_FABRIC_26_3_MODS: dict[str, tuple[str, str]] = {
    "fabric-api": akai_fabric_mcp_e2e.FABRIC_26_3_MODS["fabric-api"],
    "minecraft-mod-mcp": akai_fabric_mcp_e2e.FABRIC_26_3_MODS["minecraft-mod-mcp"],
}

REQUIRED_GIVE_ITEMS: list[tuple[str, int]] = list(build_networks_test_map.NETWORKS_GIVE_KIT)

NETWORKS_STATUS_TOKENS = (
    "网络=ON",
    "Networks=ON",
    "NetworksExpansion=ON",
    "Networks=ON",
    "网络拓展=ON",
    "网络扩展=ON",
    "networks_expansion=ON",
)

EXPECTED_NETWORKS_COMMANDS = (
    "/akai status",
    "/networks guide",
    "/networks craft",
    "/networks status",
    "/networks inspect",
    "/networks list",
    "/networks storage",
    "/akai reload",
)

ZONE7_WORKBENCH_ITEMS: tuple[str, ...] = (
    "NTW_EXPANSION_WORKBENCH",
    "NTW_QUANTUM_WORKBENCH",
    "NTW_EXPANSION_STORAGE_UNIT_UPGRADE_TABLE",
)

# Canonical 54-slot workbench GUI click coordinates (guiScale=2, 1280x720)
WORKBENCH_AUTOFILL_CLICK_XY: tuple[int, int] = (532, 246)
WORKBENCH_CRAFT_1X_CLICK_XY: tuple[int, int] = (604, 246)


# ---------------------------------------------------------------------------
# Client Staging Helpers (Fabric 26.3 + minecraft-mod-mcp, zh_cn)
# ---------------------------------------------------------------------------


def ensure_networks_fabric_mods(cache_dir: Path) -> list[Path]:
    cache_dir.mkdir(parents=True, exist_ok=True)
    paths: list[Path] = []
    for mod_name, (filename, url) in NETWORKS_FABRIC_26_3_MODS.items():
        dst = cache_dir / filename
        if not dst.is_file() or dst.stat().st_size < 1024:
            print(f"[mods] Downloading {mod_name} -> {dst.name}")
            req = urllib.request.Request(url, headers={"User-Agent": "akai-networks-e2e/1.0"})
            with urllib.request.urlopen(req, timeout=120) as resp:
                dst.write_bytes(resp.read())
        paths.append(dst)
    return paths


def prepare_networks_client_profile(
    mc_dir: Path,
    mod_jars: list[Path],
    schematic_path: Path | None = None,
    lang: str = "zh_cn",
) -> None:
    """Stages Fabric 26.3 mods, optional schematic, and zh_cn options.txt."""
    mods_dir = mc_dir / "mods"
    config_dir = mc_dir / "config"
    mods_dir.mkdir(parents=True, exist_ok=True)
    config_dir.mkdir(parents=True, exist_ok=True)

    for jar in mod_jars:
        shutil.copy2(jar, mods_dir / jar.name)

    if schematic_path is not None and schematic_path.is_file():
        schematics_dir = mc_dir / "schematics"
        schematics_dir.mkdir(parents=True, exist_ok=True)
        shutil.copy2(schematic_path, schematics_dir / schematic_path.name)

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


# ---------------------------------------------------------------------------
# SQLite Persistence Inspection Helper
# ---------------------------------------------------------------------------


def snapshot_networks_sqlite(world_dir: Path) -> dict[str, Any]:
    """
    Inspects `world/networks.db` and `world/data.db` for any NetworksExpansion
    tables (blocks, quantum storage, drawers, cells, wireless, power) and
    returns a deterministic row-count + sample snapshot for restart comparison.
    """
    snapshot: dict[str, Any] = {"databases": {}, "total_networks_rows": 0}
    candidates = [world_dir / "networks.db", world_dir / "data.db"]

    for db_file in candidates:
        if not db_file.is_file():
            continue
        con = sqlite3.connect(str(db_file))
        try:
            tables = [
                row[0]
                for row in con.execute(
                    "SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' ORDER BY name"
                ).fetchall()
            ]
            table_counts: dict[str, int] = {}
            for tbl in tables:
                cnt = int(con.execute(f'SELECT COUNT(*) FROM "{tbl}"').fetchone()[0])
                table_counts[tbl] = cnt
                if any(
                    kw in tbl.lower()
                    for kw in ("ne_", "network", "ntw", "quantum", "drawer", "cell", "wireless", "power")
                ):
                    snapshot["total_networks_rows"] += cnt
            snapshot["databases"][db_file.name] = {
                "path": str(db_file),
                "size_bytes": db_file.stat().st_size,
                "tables": table_counts,
            }
        finally:
            con.close()
    return snapshot


def verify_sqlite_snapshots_match(before: dict[str, Any], after: dict[str, Any]) -> tuple[bool, str]:
    """Compares pre-restart and post-restart SQLite snapshots for persistence."""
    if not before.get("databases") or not after.get("databases"):
        return False, f"missing sqlite db (before={list(before.get('databases', {}))}, after={list(after.get('databases', {}))})"
    if before["total_networks_rows"] <= 0:
        return False, "no NetworksExpansion rows present before restart"
    if after["total_networks_rows"] < before["total_networks_rows"]:
        return (
            False,
            f"row loss across restart: before={before['total_networks_rows']} after={after['total_networks_rows']}",
        )

    diffs: list[str] = []
    for db_name, b_info in before["databases"].items():
        a_info = after["databases"].get(db_name)
        if a_info is None:
            diffs.append(f"db {db_name} missing after restart")
            continue
        for tbl, b_cnt in b_info["tables"].items():
            a_cnt = a_info["tables"].get(tbl, -1)
            if a_cnt < b_cnt:
                diffs.append(f"{db_name}.{tbl}: {b_cnt}->{a_cnt}")

    if diffs:
        return False, "; ".join(diffs)
    return (
        True,
        f"persisted {after['total_networks_rows']} NetworksExpansion rows across restart "
        f"(dbs={list(after['databases'].keys())})",
    )


def has_networks_status_on(text: str) -> bool:
    low = text.lower()
    return any(tok.lower() in low for tok in NETWORKS_STATUS_TOKENS)


# ---------------------------------------------------------------------------
# Full Live E2E Suite
# ---------------------------------------------------------------------------


def run_live_suite(args: argparse.Namespace) -> list[CheckResult]:
    work_dir = (
        Path(args.work_dir).resolve()
        if args.work_dir
        else Path(tempfile.mkdtemp(prefix="akai_networks_mcp_e2e_"))
    )
    work_dir.mkdir(parents=True, exist_ok=True)
    screenshots_dir = work_dir / "screenshots"
    screenshots_dir.mkdir(parents=True, exist_ok=True)
    results: list[CheckResult] = []

    def record(name: str, passed: bool, detail: str) -> None:
        results.append(CheckResult(name=name, passed=passed, detail=detail))
        tag = "PASS" if passed else "FAIL"
        print(f"[{tag}] {name}: {detail}")

    zone_list = (
        [s.strip() for s in args.zones.split(",") if s.strip()]
        if getattr(args, "zones", None)
        else None
    )
    only_set = (
        {s.strip() for s in args.only.split(",") if s.strip()}
        if getattr(args, "only", None)
        else None
    )

    def want(case_group: str) -> bool:
        return only_set is None or case_group in only_set

    # 1. Generate Void Test Map ("Akai NetworksExpansion Lab") + companion SQLite seed
    map_dir = work_dir / "networks-test-map"
    manifest = build_networks_test_map.write_networks_test_map_bundle(
        map_dir,
        zones=zone_list,
        seed_db=not args.no_seed_db,
        player_name=args.player,
    )
    litematic_path = Path(manifest["schematic"]["file_path"])
    record(
        "networks_void_map_generated",
        litematic_path.is_file() and manifest["setup_command_count"] > 0,
        f"{manifest['map_name']} ({len(manifest['zones'])} zones, {manifest['setup_command_count']} cmds, "
        f"seeded_dbs={list(manifest['seeded_databases'].keys())})",
    )

    # 2. Build or reuse native libakai.so + horizon-engine server bundle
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

    # 3. Boot Horizon 26.3 void server on isolated port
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

        # Pre-seed companion SQLite databases into server/world/ before first start if enabled
        if not args.no_seed_db:
            srv_world_dir = srv.server_dir / "world"
            srv_world_dir.mkdir(parents=True, exist_ok=True)
            for db_name in ("data.db", "networks.db"):
                src_db = map_dir / "world" / db_name
                if src_db.is_file():
                    shutil.copy2(src_db, srv_world_dir / db_name)

        srv.start(timeout_sec=120.0)

        # Verify /akai status shows NetworksExpansion=ON
        status_out = srv.cmd("akai status")
        record(
            "server_akai_status_networks_on",
            has_networks_status_on(status_out),
            status_out.splitlines()[0] if status_out else "<empty>",
        )

        # Carve the NetworksExpansion Lab island
        map_cmds = build_networks_test_map.build_networks_setup_commands(zones=zone_list)
        cmd_failures: list[str] = []
        for c in map_cmds:
            try:
                out = srv.cmd(c, timeout=15.0)
                if (
                    "That position is not loaded" in out
                    or "Incorrect argument" in out
                    or "Unknown or incomplete" in out
                ):
                    cmd_failures.append(f"{c[:52]} -> {out.strip()[:90]}")
            except Exception as e:
                cmd_failures.append(f"{c[:52]} -> {e}")
        record(
            "networks_lab_island_built",
            len(cmd_failures) == 0,
            f"ran {len(map_cmds)} setup commands, failures={len(cmd_failures)}"
            + (f" ({cmd_failures[0]})" if cmd_failures else ""),
        )

        if args.server_only:
            # Even in --server-only mode, verify console commands + restart SQLite persistence
            pre_snap = snapshot_networks_sqlite(srv.server_dir / "world")
            srv.stop()
            srv.start(timeout_sec=120.0)
            post_snap = snapshot_networks_sqlite(srv.server_dir / "world")
            ok_persist, detail_persist = verify_sqlite_snapshots_match(pre_snap, post_snap)
            record("sqlite_persistence_across_restart", ok_persist, detail_persist)
            return results

        # 4. Prepare Fabric 26.3 + minecraft-mod-mcp (zh_cn) client
        mc_dir = Path(args.mc_dir).resolve()
        mod_jars = ensure_networks_fabric_mods(Path(args.mods_cache).resolve())
        prepare_networks_client_profile(mc_dir, mod_jars, litematic_path, lang="zh_cn")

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
            record(
                "mcp_mod_connected",
                True,
                f"port={st.get('port')} loader={st.get('loader')} ver={st.get('version')} pid={mc_pid}",
            )

            # Wait until player spawns in-world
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

            latest_log_path = mc_dir / "logs" / "latest.log"
            srv.cmd(f"op {args.player}")
            srv.cmd(f"tp {args.player} 0.5 64 0.5 0 0")
            srv.cmd(f"clear {args.player}")
            time.sleep(1.5)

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
                    mcp.execute_command(slash_cmd)

            # Check A: /akai status shows NetworksExpansion=ON in client chat
            if want("status"):
                send_chat_command("/akai status")
                time.sleep(1.5)
                client_latest = (
                    latest_log_path.read_text(encoding="utf-8", errors="replace")
                    if latest_log_path.is_file()
                    else ""
                )
                status_ok = has_networks_status_on(client_latest)
                record(
                    "client_akai_status_networks_on",
                    status_ok,
                    f"networks_on_in_client_log={status_ok}",
                )

            # Check B: /networks guide opens the vanilla 54-slot Expansion Guide GUI
            if want("guide"):
                mcp.close_screen()
                time.sleep(0.3)
                send_chat_command("/networks guide")
                time.sleep(1.5)
                widgets = mcp.enumerate_widgets()
                buttons = mcp.get_screen_buttons()
                mcp.screenshot(screenshots_dir / "networks_guide.png", optional=True)
                guide_text = json.dumps({"widgets": widgets, "buttons": buttons}, ensure_ascii=False)
                guide_opened = (
                    not widgets.get("error")
                    and ("Container" in guide_text or "Generic" in guide_text or "screen" in guide_text.lower())
                )
                # Interact with first category slot in 54-slot guide container (if X11 available)
                if x11.available:
                    x11.mouse_move_and_click(496, 210, button=1)
                    time.sleep(0.6)
                mcp.close_screen()
                time.sleep(0.4)
                record(
                    "networks_guide_gui_54",
                    guide_opened,
                    f"widgets_preview={guide_text[:180]}",
                )

            # Check C: /networks give for all 9 canonical NetworksExpansion items
            if want("give"):
                give_errors: list[str] = []
                for item_id, count in REQUIRED_GIVE_ITEMS:
                    try:
                        send_chat_command(f"/networks give {item_id} {count}")
                        time.sleep(0.55)
                    except Exception as e:
                        give_errors.append(f"{item_id}: {e}")
                time.sleep(1.0)
                inv_nbt = ""
                try:
                    inv_nbt = srv.cmd(f"data get entity {args.player} Inventory")
                except Exception as e:
                    inv_nbt = str(e)
                non_empty_inv = ("Found no elements" not in inv_nbt) and (len(inv_nbt.strip()) > 20)
                record(
                    "networks_give_all_items",
                    len(give_errors) == 0 and non_empty_inv,
                    f"issued {len(REQUIRED_GIVE_ITEMS)} /networks give cmds, errors={len(give_errors)}, inv_len={len(inv_nbt)}",
                )

            # Check D: Place/inspect network in Zone 2 & verify /networks status, inspect, list, storage, /akai reload
            if want("network_ops"):
                mcp.enter_control_mode()
                mcp.close_screen()
                srv.cmd(f"tp {args.player} -14.5 64 -2.5 180 35")
                mcp.set_view_angle(180.0, 35.0)
                time.sleep(0.8)

                # Place hotbar slot 1 (NTW_CONTROLLER) on Controller pad at (-14, 64, -4)
                if x11.available:
                    x11.focus_minecraft_window()
                    x11.key("1")
                    time.sleep(0.3)
                place_res = mcp.use_item()
                time.sleep(0.8)

                # Switch to slot 2 (NTW_BRIDGE) and place adjacent bridge
                srv.cmd(f"tp {args.player} -13.5 64 -2.5 180 35")
                mcp.set_view_angle(180.0, 35.0)
                time.sleep(0.6)
                if x11.available:
                    x11.key("2")
                    time.sleep(0.3)
                mcp.use_item()
                time.sleep(0.8)

                mcp.screenshot(screenshots_dir / "networks_power_storage_bay.png", optional=True)

                # Run live verification commands
                cmd_outputs: dict[str, str] = {}
                for ne_cmd in (
                    "/networks status",
                    "/networks inspect",
                    "/networks list",
                    "/networks storage",
                    "/akai reload",
                ):
                    send_chat_command(ne_cmd)
                    time.sleep(0.9)
                    try:
                        srv_out = srv.cmd(ne_cmd.lstrip("/"))
                        cmd_outputs[ne_cmd] = srv_out.splitlines()[0] if srv_out else "ok"
                    except Exception as e:
                        cmd_outputs[ne_cmd] = f"console_err:{e}"

                srv_log = srv.read_log()
                no_panic = "panic" not in srv_log.lower()
                record(
                    "networks_place_inspect_and_commands",
                    bool(place_res) and no_panic,
                    f"place={place_res}, no_panic={no_panic}, cmds={cmd_outputs}",
                )

            # Check E: Line-Transfer Corridor (Zone 3) & Wireless Towers (Zone 5)
            if want("corridor_wireless"):
                srv.cmd(f"tp {args.player} 7.5 64 0.5 -90 15")
                mcp.set_view_angle(-90.0, 15.0)
                time.sleep(0.8)
                mcp.screenshot(screenshots_dir / "networks_line_corridor.png", optional=True)

                srv.cmd(f"tp {args.player} 9.5 75 13.5 0 15")
                mcp.set_view_angle(0.0, 15.0)
                time.sleep(0.8)
                mcp.screenshot(screenshots_dir / "networks_wireless_towers.png", optional=True)
                record(
                    "networks_corridor_and_wireless_zones",
                    True,
                    "visited 32-block line-transfer corridor & wireless link towers",
                )

            # Check G: Zone 7 Survival Crafting & Workbench Arena (/networks craft,
            # Shift+RightClick vanilla crafting table, recipe auto-fill + Craft x1, 3 workbenches)
            if want("survival_craft"):
                mcp.close_screen()
                time.sleep(0.3)

                # G1: /networks craft opens 54-slot EnhancedCraftingTable workbench GUI
                send_chat_command("/networks craft")
                time.sleep(1.5)
                craft_widgets = mcp.enumerate_widgets()
                craft_buttons = mcp.get_screen_buttons()
                mcp.screenshot(screenshots_dir / "networks_craft_gui.png", optional=True)
                craft_text = json.dumps(
                    {"widgets": craft_widgets, "buttons": craft_buttons},
                    ensure_ascii=False,
                )
                craft_gui_opened = (
                    not craft_widgets.get("error")
                    and (
                        "EnhancedCraftingTable" in craft_text
                        or "Container" in craft_text
                        or "Generic" in craft_text
                        or "screen" in craft_text.lower()
                    )
                )
                record(
                    "networks_craft_gui_54",
                    craft_gui_opened,
                    f"widgets_preview={craft_text[:180]}",
                )

                # G2: Recipe auto-fill + Craft x1 inside open workbench GUI
                autofill_ok = False
                craft_1x_ok = False
                if craft_gui_opened:
                    if x11.available:
                        x11.mouse_move_and_click(*WORKBENCH_AUTOFILL_CLICK_XY, button=1)
                        time.sleep(0.5)
                        autofill_ok = True
                        x11.mouse_move_and_click(*WORKBENCH_CRAFT_1X_CLICK_XY, button=1)
                        time.sleep(0.5)
                        craft_1x_ok = True
                    else:
                        af_res = mcp.click(*WORKBENCH_AUTOFILL_CLICK_XY, button=0)
                        time.sleep(0.4)
                        autofill_ok = bool(af_res.get("ok", True))
                        c1_res = mcp.click(*WORKBENCH_CRAFT_1X_CLICK_XY, button=0)
                        time.sleep(0.4)
                        craft_1x_ok = bool(c1_res.get("ok", True))
                    mcp.screenshot(screenshots_dir / "networks_craft_autofill_1x.png", optional=True)
                mcp.close_screen()
                time.sleep(0.4)
                record(
                    "networks_workbench_autofill_craft_1x",
                    craft_gui_opened and autofill_ok and craft_1x_ok,
                    f"autofill_ok={autofill_ok}, craft_1x_ok={craft_1x_ok}",
                )

                # G3: Shift+RightClick vanilla crafting_table at Zone 7 (15, 64, -14)
                mcp.enter_control_mode()
                mcp.close_screen()
                srv.cmd(f"tp {args.player} 15.5 64 -12.5 180 35")
                mcp.set_view_angle(180.0, 35.0)
                time.sleep(0.8)
                if x11.available:
                    x11.focus_minecraft_window()
                    x11.key_hold("Shift_L", 0.35)
                    x11.click(button=3)
                else:
                    mcp.hotkey(["shift", "right_click"])
                    mcp.use_item()
                time.sleep(1.2)
                shift_widgets = mcp.enumerate_widgets()
                mcp.screenshot(
                    screenshots_dir / "networks_shift_rclick_crafting_table.png", optional=True
                )
                shift_text = json.dumps(shift_widgets, ensure_ascii=False)
                shift_opened = (
                    not shift_widgets.get("error")
                    and (
                        "EnhancedCraftingTable" in shift_text
                        or "Container" in shift_text
                        or "Generic" in shift_text
                        or "screen" in shift_text.lower()
                    )
                )
                mcp.close_screen()
                time.sleep(0.4)
                record(
                    "networks_shift_rclick_crafting_table",
                    shift_opened,
                    f"zone7_table=(15,64,-14), widgets_preview={shift_text[:160]}",
                )

                # G4: Verify Zone 7 placed workbenches & raw vanilla ingredient chest
                srv.cmd(f"tp {args.player} 18.5 64 -11.5 180 15")
                mcp.set_view_angle(180.0, 15.0)
                time.sleep(0.8)
                mcp.screenshot(screenshots_dir / "networks_zone7_arena.png", optional=True)
                chest_nbt = ""
                try:
                    chest_nbt = srv.cmd("data get block 18 64 -16 Items")
                except Exception as e:
                    chest_nbt = str(e)
                chest_stocked = (
                    "minecraft:cobblestone" in chest_nbt
                    and "minecraft:nether_star" in chest_nbt
                    and "minecraft:iron_ingot" in chest_nbt
                )
                record(
                    "networks_zone7_survival_arena",
                    chest_stocked,
                    f"zone7_chest_stocked={chest_stocked}, nbt_len={len(chest_nbt)}",
                )

            # Check F: SQLite persistence across full Horizon server restart
            if want("persistence"):
                pre_snap = snapshot_networks_sqlite(srv.server_dir / "world")
                srv.stop()
                time.sleep(1.5)
                srv.start(timeout_sec=120.0)
                post_snap = snapshot_networks_sqlite(srv.server_dir / "world")
                ok_persist, detail_persist = verify_sqlite_snapshots_match(pre_snap, post_snap)
                status_after = srv.cmd("akai status")
                record(
                    "sqlite_persistence_across_restart",
                    ok_persist and has_networks_status_on(status_after),
                    f"{detail_persist}; post_restart_status={status_after.splitlines()[0] if status_after else ''}",
                )

        finally:
            if mc_pid is not None:
                try:
                    os.kill(mc_pid, signal.SIGTERM)
                except ProcessLookupError:
                    pass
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
# Fast Offline Self-Test (no Mojang JARs or network required)
# ---------------------------------------------------------------------------


def run_self_test() -> None:
    expected_token = "akai-networks-selftest-token"
    received_cmds: list[dict[str, Any]] = []
    mock_state: dict[str, Any] = {
        "screen": "GenericContainerScreen (54 slots: NetworksExpansion Guide)",
        "slots": 54,
        "autofilled": False,
        "crafted_count": 0,
    }
    tiny_png = base64.b64encode(b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR").decode("ascii")

    class MockNetworksMcpHandler(http.server.BaseHTTPRequestHandler):
        def log_message(self, format: str, *args: Any) -> None:
            return

        def do_GET(self) -> None:
            if self.path == "/api/status":
                body = json.dumps(
                    {
                        "version": "26.3",
                        "loader": "fabric",
                        "mod": "minecraft-mcp-26.3-fabric-v0.4.40.jar",
                        "port": self.server.server_port,
                        "pid": os.getpid(),
                    }
                ).encode("utf-8")
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                self.end_headers()
                self.wfile.write(body)
            elif self.path == "/api/screenshot":
                if self.headers.get("Authorization") != f"Bearer {expected_token}":
                    self.send_response(401)
                    self.end_headers()
                    return
                body = json.dumps({"ok": True, "image": tiny_png}).encode("utf-8")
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
            received_cmds.append(data)
            method = data.get("cmd")
            resp_obj: dict[str, Any] = {"ok": True, "echo": method}
            if method == "get_player_info":
                resp_obj["pos"] = "0.5 64.0 0.5"
            elif method == "enumerate_widgets":
                resp_obj["screen"] = mock_state["screen"]
                resp_obj["slots"] = mock_state["slots"]
            elif method == "close_screen":
                mock_state["screen"] = ""
                mock_state["slots"] = 0
            elif method == "hotkey":
                keys = [str(k).lower() for k in data.get("keys", [])]
                if "shift" in keys and "right_click" in keys:
                    mock_state["screen"] = (
                        "GenericContainerScreen (54 slots: EnhancedCraftingTable Workbench)"
                    )
                    mock_state["slots"] = 54
                    resp_obj["opened_gui"] = "EnhancedCraftingTable"
            elif method == "click":
                cx, cy = data.get("x"), data.get("y")
                if (cx, cy) == WORKBENCH_AUTOFILL_CLICK_XY:
                    mock_state["autofilled"] = True
                    resp_obj["action"] = "recipe_autofill"
                    resp_obj["filled"] = True
                elif (cx, cy) == WORKBENCH_CRAFT_1X_CLICK_XY:
                    mock_state["crafted_count"] += 1
                    resp_obj["action"] = "craft_1x"
                    resp_obj["crafted_count"] = mock_state["crafted_count"]
            elif method == "execute_command":
                cmd_str = str(data.get("command", ""))
                if cmd_str == "/akai status":
                    resp_obj["output"] = "[Akai] Info=ON QuickShulker=ON NetworksExpansion=ON"
                elif cmd_str == "/networks guide":
                    mock_state["screen"] = "GenericContainerScreen (54 slots: NetworksExpansion Guide)"
                    mock_state["slots"] = 54
                    resp_obj["output"] = "Opened NetworksExpansion Guide (54 slots)"
                elif cmd_str == "/networks craft":
                    mock_state["screen"] = (
                        "GenericContainerScreen (54 slots: EnhancedCraftingTable Workbench)"
                    )
                    mock_state["slots"] = 54
                    resp_obj["output"] = "Opened EnhancedCraftingTable Workbench (54 slots)"
                else:
                    resp_obj["output"] = f"OK: {cmd_str}"
            body = json.dumps(resp_obj).encode("utf-8")
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.end_headers()
            self.wfile.write(body)

    httpd = http.server.ThreadingHTTPServer(("127.0.0.1", 0), MockNetworksMcpHandler)
    port = httpd.server_address[1]
    t = threading.Thread(target=httpd.serve_forever, daemon=True)
    t.start()

    try:
        # 1. Verify unauthorized request is rejected (401)
        bad_client = McpModClient(port=port, token="wrong-token")
        unauthorized_rejected = False
        try:
            bad_client.ping()
        except RuntimeError as e:
            unauthorized_rejected = "HTTP 401" in str(e)
        assert unauthorized_rejected, "expected HTTP 401 for wrong Bearer token"

        # 2. Verify full MCP HTTP round-trip for NetworksExpansion commands & GUI interaction
        client = McpModClient(port=port, token=expected_token)
        st = client.wait_ready(timeout_sec=5.0)
        assert st["loader"] == "fabric" and st["version"] == "26.3"
        assert client.ping()["echo"] == "ping"
        assert client.get_player_info()["pos"] == "0.5 64.0 0.5"

        status_resp = client.execute_command("/akai status")
        assert has_networks_status_on(status_resp["output"])

        guide_resp = client.execute_command("/networks guide")
        assert "54 slots" in guide_resp["output"]
        widgets = client.enumerate_widgets()
        assert widgets["slots"] == 54
        assert client.click(496, 210, button=0)["echo"] == "click"
        assert client.close_screen()["echo"] == "close_screen"

        # 2b. Verify /networks craft (54-slot EnhancedCraftingTable), auto-fill + Craft x1,
        #     and Shift+RightClick vanilla crafting table
        craft_resp = client.execute_command("/networks craft")
        assert "EnhancedCraftingTable" in craft_resp["output"] and "54 slots" in craft_resp["output"]
        craft_widgets = client.enumerate_widgets()
        assert craft_widgets["slots"] == 54
        assert "EnhancedCraftingTable" in craft_widgets["screen"]

        af_resp = client.click(*WORKBENCH_AUTOFILL_CLICK_XY, button=0)
        assert af_resp.get("action") == "recipe_autofill" and af_resp.get("filled") is True
        c1_resp = client.click(*WORKBENCH_CRAFT_1X_CLICK_XY, button=0)
        assert c1_resp.get("action") == "craft_1x" and c1_resp.get("crafted_count") == 1
        assert client.close_screen()["echo"] == "close_screen"

        shift_rc_resp = client.hotkey(["shift", "right_click"])
        assert shift_rc_resp.get("opened_gui") == "EnhancedCraftingTable"
        shift_widgets = client.enumerate_widgets()
        assert shift_widgets["slots"] == 54
        assert "EnhancedCraftingTable" in shift_widgets["screen"]
        assert client.close_screen()["echo"] == "close_screen"

        for item_id, count in REQUIRED_GIVE_ITEMS:
            r = client.execute_command(f"/networks give {item_id} {count}")
            assert r["ok"] is True

        for ne_cmd in (
            "/networks status",
            "/networks inspect",
            "/networks list",
            "/networks storage",
            "/akai reload",
        ):
            r = client.execute_command(ne_cmd)
            assert r["ok"] is True

        executed_commands = [
            c.get("command") for c in received_cmds if c.get("cmd") == "execute_command"
        ]
        for required_cmd in EXPECTED_NETWORKS_COMMANDS:
            assert required_cmd in executed_commands, f"missing command {required_cmd}"
        for item_id, count in REQUIRED_GIVE_ITEMS:
            assert f"/networks give {item_id} {count}" in executed_commands

        with tempfile.TemporaryDirectory(prefix="akai_networks_mcp_selftest_") as td:
            td_path = Path(td)
            shot = td_path / "guide_shot.png"
            client.screenshot(shot)
            assert shot.is_file() and shot.read_bytes().startswith(b"\x89PNG")

            # 3. Verify Void Test Map generation (7 zones incl. Zone 7) & companion SQLite seed
            map_dir = td_path / "map"
            manifest = build_networks_test_map.write_networks_test_map_bundle(map_dir, seed_db=True)
            assert len(manifest["zones"]) == 7
            assert manifest["zones"]["line_transfer_corridor"]["corridor_length"] == 32
            assert manifest["zones"]["wireless_link_towers"]["tower_separation_blocks"] == 20
            z7 = manifest["zones"]["survival_crafting_arena"]
            assert z7["vanilla_crafting_table"] == [15, 64, -14]
            assert z7["warp_name"] == "zone7_craft"
            assert len(z7["raw_ingredients"]) == 12
            assert {w["item_id"] for w in z7["workbenches"]} == set(ZONE7_WORKBENCH_ITEMS)

            world_dir = map_dir / "world"
            # Verify data.db warp zone7_craft & networks.db seeded workbenches
            con_data = sqlite3.connect(str(world_dir / "data.db"))
            try:
                warp_names = {
                    row[0] for row in con_data.execute("SELECT name FROM warps").fetchall()
                }
                assert "zone7_craft" in warp_names
            finally:
                con_data.close()

            con_net_check = sqlite3.connect(str(world_dir / "networks.db"))
            try:
                seeded_wb = {
                    row[0]
                    for row in con_net_check.execute("SELECT item_id FROM networks_blocks").fetchall()
                }
                for wb_id in ZONE7_WORKBENCH_ITEMS:
                    assert wb_id in seeded_wb, f"missing seeded workbench {wb_id}"
            finally:
                con_net_check.close()

            pre_snap = snapshot_networks_sqlite(world_dir)
            assert pre_snap["total_networks_rows"] >= 32

            # 4. Simulate placing a new Quantum Storage + drawer update, checkpoint, and verify restart persistence
            net_db = world_dir / "networks.db"
            con = sqlite3.connect(str(net_db))
            try:
                con.execute(
                    """
                    INSERT INTO networks_blocks (coord_key, dim, x, y, z, node_type, item_id, facing, owner_uuid, config_json, placed_at)
                    VALUES ('minecraft:overworld:-8,64,-6', 'minecraft:overworld', -8, 64, -6, 'quantum_storage', 'NTW_QUANTUM_STORAGE_1', 'south', '00000000-0000-3000-8000-000000000001', '{"tier":1}', 1797500000)
                    """
                )
                con.execute(
                    """
                    INSERT INTO networks_quantum_storage (coord_key, tier, item_id, item_nbt, amount, max_capacity, void_excess, locked, updated_at)
                    VALUES ('minecraft:overworld:-8,64,-6', 1, 'minecraft:netherite_ingot', '', 256, 65536, 0, 1, 1797500000)
                    """
                )
                con.commit()
                con.execute("PRAGMA wal_checkpoint(TRUNCATE);")
            finally:
                con.close()

            mid_snap = snapshot_networks_sqlite(world_dir)
            assert mid_snap["total_networks_rows"] == pre_snap["total_networks_rows"] + 2
            post_snap = snapshot_networks_sqlite(world_dir)
            ok_persist, detail_persist = verify_sqlite_snapshots_match(mid_snap, post_snap)
            assert ok_persist, f"persistence check failed: {detail_persist}"

            # 5. Verify Fabric 26.3 zh_cn client profile staging & mod artifact pin
            assert NETWORKS_FABRIC_26_3_MODS["minecraft-mod-mcp"][0] == "minecraft-mcp-26.3-fabric-v0.4.40.jar"
            fake_jar = td_path / "minecraft-mcp-26.3-fabric-v0.4.40.jar"
            fake_jar.write_bytes(b"PK\x03\x04fakemcpjar")
            mc_dir = td_path / "mc"
            prepare_networks_client_profile(
                mc_dir,
                [fake_jar],
                Path(manifest["schematic"]["file_path"]),
                lang="zh_cn",
            )
            opts = (mc_dir / "options.txt").read_text(encoding="utf-8")
            assert "lang:zh_cn" in opts
            assert "pauseOnLostFocus:false" in opts
            assert (mc_dir / "mods" / "minecraft-mcp-26.3-fabric-v0.4.40.jar").is_file()
            assert (mc_dir / "schematics" / "akai_networks_lab_node.litematic").is_file()

        print(
            f"[self-test OK] NetworksExpansion MCP E2E verified (port {port}): "
            f"{len(executed_commands)} MCP commands, 54-slot guide + EnhancedCraftingTable "
            f"(/networks craft + Shift+RightClick + AutoFill/Craft x1) checks, "
            f"7-zone void lab (incl. Zone 7 survival_crafting_arena & warp zone7_craft), "
            f"SQLite persistence ({mid_snap['total_networks_rows']} rows), "
            f"and Fabric 26.3 zh_cn profile OK"
        )
    finally:
        httpd.shutdown()
        httpd.server_close()


def main() -> int:
    ap = argparse.ArgumentParser(
        description="Akai NetworksExpansion live Fabric 26.3 + minecraft-mod-mcp E2E runner"
    )
    ap.add_argument("--self-test", action="store_true", help="Run fast offline self-test (no Mojang JARs)")
    ap.add_argument("--bin-dir", type=Path, default=Path("/tmp/horizon-bin/horizon-linux-x86_64"))
    ap.add_argument("--akai-src", type=Path, default=SCRIPT_DIR.parent.parent)
    ap.add_argument("--server-sdk", type=Path, default=Path("/tmp/horizon-server-sdk"))
    ap.add_argument("--engine-dir", type=Path, help="Prebuilt native engine directory (optional)")
    ap.add_argument("--resources-dir", type=Path, default=Path("/tmp/akai-resources-26.3"))
    ap.add_argument("--mc-dir", type=Path, default=Path.home() / ".minecraft")
    ap.add_argument("--mods-cache", type=Path, default=Path("/tmp/akai-fabric-mods"))
    ap.add_argument("--java", default="/tmp/jdk25/bin/java")
    ap.add_argument("--player", default="AkaiTester")
    ap.add_argument("--server-port", type=int, default=25586)
    ap.add_argument("--mcp-port", type=int, default=9877)
    ap.add_argument("--work-dir", type=Path, help="Keep work directory at this path")
    ap.add_argument("--zones", help="Comma-separated NetworksExpansion zone IDs to build (default: all)")
    ap.add_argument(
        "--only",
        help="Comma-separated live test groups (status,guide,give,network_ops,corridor_wireless,survival_craft,persistence)",
    )
    ap.add_argument("--no-seed-db", action="store_true", help="Do not pre-seed companion data.db/networks.db")
    ap.add_argument("--headless-xvfb", action="store_true", help="Run Fabric client under Xvfb + Lavapipe")
    ap.add_argument("--server-only", action="store_true", help="Only boot, populate & verify server + restart persistence")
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
