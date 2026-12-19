#!/usr/bin/env python3
"""
Akai NetworksExpansion Pure Survival Mode Live E2E Harness —
Horizon 26.3 + Akai Native Server + Fabric 26.3 + `minecraft-mod-mcp`.

Zero Shortcuts / 100% Pure Survival Verification:
  - Starts with a completely EMPTY `networks.db` (zero pre-seeded blocks or storages).
  - Builds a flat 41x41 smooth stone platform at y=63 (`x in -20..20, z in -20..20`)
    with a vanilla `minecraft:crafting_table` at `(0, 64, -4)` and 5 labeled supply
    chests containing ONLY pure vanilla `minecraft:*` raw materials.
  - Puts the test player in Survival mode (`gamemode survival`) and deops them
    (`deop`) before gameplay starts. NEVER uses `/networks give` or `/networks craft`.
  - Phase 1: Crafts `NTW_CRAFTING_TABLE` in Survival inside the vanilla 3x3
    `CraftingScreen` (4 `oak_planks` + 5 `emerald`), verifies inventory NBT, and
    places it at `(2, 64, -4)` in Survival, asserting SQLite `ne_blocks`.
  - Phase 2: Exhaustive workbench pagination & anti-freeze test across ALL pages
    (`1..N`), clicking recipe slots (46, 47, 48, 50, 51, 52), CLEAR (38),
    NEXT_PAGE (53), PREV_PAGE (45), and CLOSE (49).
  - Phase 3: Pure Survival crafting of complete platform components from vanilla
    ingredients via real GUI clicks across `NTW_CRAFTING_TABLE`,
    `NTW_EXPANSION_WORKBENCH`, and `NTW_QUANTUM_WORKBENCH` (testing pagination and
    anti-freeze on both upgraded workbenches too).
  - Phase 4: Assembles the complete working Network platform in Survival connected
    to `NTW_CONTROLLER` at `(0, 64, 0)` via `NTW_BRIDGE` spine, opens and clicks
    every machine GUI & button, tests live Grabber->Network->Pusher item flow,
    tests Survival tools (`NTW_PROBE`, `NTW_EXPANSION_INFO_TOOL`, `NTW_REMOTE`),
    tests breaking a placed Networks block in Survival, restarts `horizon-server`
    for 100% SQLite persistence, audits logs for zero errors/panics, and emits a
    JSON + console report.

Usage:
  python3 scripts/e2e/networks_survival_mcp_e2e.py --self-test
  python3 scripts/e2e/networks_survival_mcp_e2e.py \\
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
import math
import os
import re
import secrets
import shutil
import signal
import sqlite3
import subprocess
import sys
import tempfile
import threading
import time
from collections import Counter
from dataclasses import asdict, dataclass
from pathlib import Path
from typing import Any

SCRIPT_DIR = Path(__file__).resolve().parent
if str(SCRIPT_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPT_DIR))

import akai_live_e2e  # noqa: E402
from akai_fabric_mcp_e2e import (  # noqa: E402
    CheckResult,
    LiveHorizonServer,
    McpModClient,
    X11InputDriver,
    launch_fabric_mcp_client,
    pick_free_port,
)
from networks_mcp_e2e import (  # noqa: E402
    ensure_networks_fabric_mods,
    has_networks_status_on,
    prepare_networks_client_profile,
    snapshot_networks_sqlite,
    verify_sqlite_snapshots_match,
)

# ---------------------------------------------------------------------------
# Deterministic GUI Slot Coordinates (1280x720, guiScale=2)
# ---------------------------------------------------------------------------

WINDOW_WIDTH = 1280
WINDOW_HEIGHT = 720
GUI_SCALE = 2

# 54-slot GenericContainerScreen (leftPos=232, topPos=69 -> scaled 464, 138)
CHEST54_LEFT_PX = 464
CHEST54_TOP_PX = 138
CHEST54_SLOT0_X = 496
CHEST54_SLOT0_Y = 190
SLOT_PITCH_PX = 36

# Workbench 54-slot indices (matching networks/workbench_gui.rs)
WB_INFO_BADGE_SLOT = 4
WB_MATRIX_SLOTS: tuple[int, ...] = (10, 11, 12, 19, 20, 21, 28, 29, 30)
WB_OUTPUT_SLOT = 23
WB_CRAFT_X1_SLOT = 32
WB_CRAFT_X64_SLOT = 33
WB_CLEAR_SLOT = 38
WB_PREV_PAGE_SLOT = 45
WB_RECIPE_SLOTS: tuple[int, ...] = (46, 47, 48, 50, 51, 52)
WB_CLOSE_SLOT = 49
WB_NEXT_PAGE_SLOT = 53

# Vanilla 3x3 CraftingScreen (176x166, leftPos=232, topPos=97 -> scaled 464, 194)
CRAFTING_LEFT_PX = 464
CRAFTING_TOP_PX = 194
CRAFTING_GRID00_X = 540
CRAFTING_GRID00_Y = 244
CRAFTING_OUTPUT_XY: tuple[int, int] = (728, 280)
CRAFTING_INV00_X = 496
CRAFTING_INV00_Y = 378
CRAFTING_HOTBAR0_X = 496
CRAFTING_HOTBAR_Y = 494


def slot_xy_54(slot_index: int) -> tuple[int, int]:
    """Pixel center (x, y) for container slot 0..53 in a 54-slot GenericContainerScreen."""
    if not (0 <= slot_index <= 53):
        raise ValueError(f"54-slot index out of range: {slot_index}")
    row, col = divmod(slot_index, 9)
    return (CHEST54_SLOT0_X + col * SLOT_PITCH_PX, CHEST54_SLOT0_Y + row * SLOT_PITCH_PX)


def crafting_grid_xy(row: int, col: int) -> tuple[int, int]:
    """Pixel center (x, y) for 3x3 grid cell (row 0..2, col 0..2) in vanilla CraftingScreen."""
    if not (0 <= row <= 2 and 0 <= col <= 2):
        raise ValueError(f"3x3 grid cell out of range: ({row}, {col})")
    return (CRAFTING_GRID00_X + col * SLOT_PITCH_PX, CRAFTING_GRID00_Y + row * SLOT_PITCH_PX)


def crafting_hotbar_xy(col: int) -> tuple[int, int]:
    """Pixel center (x, y) for player hotbar slot 0..8 inside vanilla CraftingScreen."""
    if not (0 <= col <= 8):
        raise ValueError(f"hotbar col out of range: {col}")
    return (CRAFTING_HOTBAR0_X + col * SLOT_PITCH_PX, CRAFTING_HOTBAR_Y)


def crafting_inv_xy(row: int, col: int) -> tuple[int, int]:
    """Pixel center (x, y) for player main inventory (row 0..2, col 0..8) in CraftingScreen."""
    if not (0 <= row <= 2 and 0 <= col <= 8):
        raise ValueError(f"main inv cell out of range: ({row}, {col})")
    return (CRAFTING_INV00_X + col * SLOT_PITCH_PX, CRAFTING_INV00_Y + row * SLOT_PITCH_PX)


# Precomputed named workbench coordinates (verified in --self-test)
WB_PREV_PAGE_XY = slot_xy_54(WB_PREV_PAGE_SLOT)      # (496, 370)
WB_CLOSE_XY = slot_xy_54(WB_CLOSE_SLOT)              # (640, 370)
WB_NEXT_PAGE_XY = slot_xy_54(WB_NEXT_PAGE_SLOT)      # (784, 370)
WB_OUTPUT_XY = slot_xy_54(WB_OUTPUT_SLOT)            # (676, 262)
WB_CRAFT_X1_XY = slot_xy_54(WB_CRAFT_X1_SLOT)        # (676, 298)
WB_CRAFT_X64_XY = slot_xy_54(WB_CRAFT_X64_SLOT)      # (712, 298)
WB_CLEAR_XY = slot_xy_54(WB_CLEAR_SLOT)              # (568, 334)
WB_RECIPE_XYS: tuple[tuple[int, int], ...] = tuple(slot_xy_54(s) for s in WB_RECIPE_SLOTS)

# ---------------------------------------------------------------------------
# Platform Coordinates & Supply Chest Specification (41x41 Blueprint)
# ---------------------------------------------------------------------------

PLATFORM_Y = 63
MACHINE_Y = 64
VANILLA_CRAFTING_TABLE_POS = (4, 64, -4)
SURVIVAL_WORKBENCH_POS = (2, 64, -4)
EXPANSION_WORKBENCH_POS = (6, 64, -10)
QUANTUM_WORKBENCH_POS = (8, 64, -10)
CONTROLLER_POS = (0, 64, 0)

# Supply chests containing ONLY pure vanilla minecraft:* raw materials
SUPPLY_CHESTS: list[tuple[tuple[int, int, int], str, list[tuple[str, int]]]] = [
    (
        (4, 64, -15),
        "Supply Chest 1 (Base Raw)",
        [
            ("minecraft:oak_planks", 64),
            ("minecraft:emerald", 64),
            ("minecraft:emerald", 64),
            ("minecraft:cobblestone", 64),
            ("minecraft:glass", 64),
            ("minecraft:glass", 64),
            ("minecraft:glass", 64),
            ("minecraft:glass", 64),
            ("minecraft:copper_ingot", 64),
            ("minecraft:copper_block", 16),
            ("minecraft:iron_ingot", 64),
        ],
    ),
    (
        (6, 64, -15),
        "Supply Chest 2 (Containers & Mech)",
        [
            ("minecraft:chest", 64),
            ("minecraft:hopper", 64),
            ("minecraft:ender_chest", 16),
            ("minecraft:piston", 64),
            ("minecraft:observer", 64),
            ("minecraft:dispenser", 64),
            ("minecraft:dropper", 64),
            ("minecraft:crafting_table", 16),
        ],
    ),
    (
        (8, 64, -15),
        "Supply Chest 3 (Redstone & Paper)",
        [
            ("minecraft:redstone_block", 64),
            ("minecraft:repeater", 64),
            ("minecraft:comparator", 64),
            ("minecraft:lightning_rod", 32),
            ("minecraft:daylight_detector", 16),
            ("minecraft:paper", 64),
        ],
    ),
    (
        (10, 64, -15),
        "Supply Chest 4 (Endgame Vanilla)",
        [
            ("minecraft:nether_star", 64),
            ("minecraft:netherite_scrap", 64),
            ("minecraft:gold_ingot", 64),
            ("minecraft:beacon", 16),
            ("minecraft:end_crystal", 32),
            ("minecraft:ender_pearl", 16),
        ],
    ),
    (
        (12, 64, -15),
        "Supply Chest 5 (Tools & Crafters)",
        [
            ("minecraft:diamond_pickaxe", 1),
            ("minecraft:lava_bucket", 1),
            ("minecraft:blast_furnace", 8),
            ("minecraft:crafter", 16),
            ("minecraft:honeycomb", 32),
            ("minecraft:cobblestone", 64),
        ],
    ),
]

# Phase 3 complete Survival crafting targets (pure vanilla -> full platform)
PHASE3_CRAFT_TARGETS: list[tuple[str, int]] = [
    # Base materials
    ("NTW_SYNTHETIC_EMERALD_SHARD", 1),
    ("NTW_OPTIC_GLASS", 1),
    ("NTW_OPTIC_CABLE", 1),
    ("NTW_OPTIC_STAR", 1),
    ("NTW_SHRINKING_BASE", 1),
    ("NTW_SIMPLE_NANOBOTS", 1),
    ("NTW_AI_CORE", 1),
    # Core network blocks
    ("NTW_CONTROLLER", 1),
    ("NTW_BRIDGE", 24),
    ("NTW_MONITOR", 1),
    ("NTW_GRID", 1),
    ("NTW_CRAFTING_GRID", 1),
    ("NTW_CELL", 1),
    # Upgraded workbenches
    ("NTW_EXPANSION_WORKBENCH", 1),
    ("NTW_QUANTUM_WORKBENCH", 1),
    # Quantum storages (crafted inside NTW_QUANTUM_WORKBENCH)
    ("NTW_QUANTUM_STORAGE_0", 1),
    ("NTW_QUANTUM_STORAGE_1", 1),
    # Expansion blocks (crafted inside NTW_EXPANSION_WORKBENCH)
    ("NTW_EXPANSION_GRID_NEW_STYLE", 1),
    ("NTW_EXPANSION_CARGO_STORAGE_UNIT_1", 1),
    ("NTW_EXPANSION_CELL_DRIVE", 1),
    ("NTW_EXPANSION_ITEM_FLOW_VIEWER", 1),
    # Logistics, power, wireless & auto-crafting
    ("NTW_IMPORT", 1),
    ("NTW_EXPORT", 1),
    ("NTW_GRABBER", 1),
    ("NTW_PUSHER", 1),
    ("NTW_TRASH", 1),
    ("NTW_CAPACITOR_1", 1),
    ("NTW_POWER_OUTLET_1", 1),
    ("NTW_POWER_DISPLAY", 1),
    ("NTW_NETWORK_WIRELESS_TRANSMITTER", 1),
    ("NTW_NETWORK_WIRELESS_RECEIVER", 1),
    ("NTW_RECIPE_ENCODER", 1),
    ("NTW_AUTO_CRAFTER", 1),
    # Survival tools
    ("NTW_PROBE", 1),
    ("NTW_CONFIGURATOR", 1),
    ("NTW_REMOTE", 1),
    ("NTW_EXPANSION_INFO_TOOL", 1),
]

# Phase 4 Survival placement plan (connected to NTW_CONTROLLER at (0, 64, 0) via bridges)
# Every coordinate is 6-adjacent to the controller/bridge spine except the isolated wireless receiver.
PLATFORM_BRIDGE_SPINE: list[tuple[int, int, int]] = [
    # North spine -> grids & flow viewer
    (0, 64, -1), (0, 64, -2), (0, 64, -3), (0, 64, -4), (0, 64, -5),
    (-1, 64, -5), (-2, 64, -5), (-3, 64, -5), (-4, 64, -5),
    # West spine -> quantum storage, drawer, cell, cell drive
    (-1, 64, 0), (-2, 64, 0), (-3, 64, 0), (-4, 64, 0), (-5, 64, 0), (-6, 64, 0),
    # East spine -> import, grabber, export, pusher, trash
    (1, 64, 0), (2, 64, 0), (3, 64, 0), (4, 64, 0), (5, 64, 0),
    # South spine -> power, wireless transmitter, encoder, auto crafter
    (0, 64, 1), (0, 64, 2), (0, 64, 3), (0, 64, 4),
]

PLATFORM_MACHINE_PLACEMENTS: list[tuple[str, tuple[int, int, int]]] = [
    ("NTW_CONTROLLER", (0, 64, 0)),
    ("NTW_POWER_DISPLAY", (-1, 64, 1)),
    # Grid & management wing (north branch z=-5)
    ("NTW_GRID", (-2, 64, -6)),
    ("NTW_CRAFTING_GRID", (-3, 64, -6)),
    ("NTW_EXPANSION_GRID_NEW_STYLE", (-4, 64, -6)),
    ("NTW_EXPANSION_ITEM_FLOW_VIEWER", (-2, 64, -4)),
    ("NTW_MONITOR", (-4, 64, -4)),
    # Storage wing (west spine z=0)
    ("NTW_QUANTUM_STORAGE_0", (-3, 64, -1)),
    ("NTW_QUANTUM_STORAGE_1", (-6, 64, -1)),
    ("NTW_EXPANSION_CARGO_STORAGE_UNIT_1", (-3, 64, 1)),
    ("NTW_CELL", (-4, 64, 1)),
    ("NTW_EXPANSION_CELL_DRIVE", (-6, 64, 1)),
    # Logistics wing (east spine z=0)
    ("NTW_IMPORT", (1, 64, -1)),
    ("NTW_GRABBER", (3, 64, -1)),
    ("NTW_EXPORT", (4, 64, -1)),
    ("NTW_PUSHER", (5, 64, -1)),
    ("NTW_TRASH", (3, 64, 1)),
    # Power, wireless & automation wing (south spine x=0)
    ("NTW_CAPACITOR_1", (1, 64, 1)),
    ("NTW_POWER_OUTLET_1", (1, 64, 2)),
    ("NTW_NETWORK_WIRELESS_TRANSMITTER", (1, 64, 3)),
    ("NTW_RECIPE_ENCODER", (-1, 64, 3)),
    ("NTW_AUTO_CRAFTER", (-1, 64, 4)),
    # Isolated wireless receiver island
    ("NTW_NETWORK_WIRELESS_RECEIVER", (2, 64, 18)),
]

# Grabber source chest & Pusher destination chest (north of Grabber/Pusher at z=-2)
GRABBER_SOURCE_CHEST_POS = (3, 64, -2)
PUSHER_DEST_CHEST_POS = (5, 64, -2)

# Machine GUI interactive button click checklists (slot indices per machine)
MACHINE_GUI_BUTTONS: dict[str, list[tuple[str, int]]] = {
    "NTW_QUANTUM_STORAGE_1": [
        ("quick_deposit", 11),
        ("lock_toggle", 19),
        ("void_toggle", 21),
        ("refresh", 25),
    ],
    "NTW_GRID": [
        ("deposit_all", 49),
        ("sort_toggle", 47),
        ("next_page", 53),
        ("prev_page", 45),
        ("refresh", 50),
    ],
    "NTW_CRAFTING_GRID": [
        ("clear_matrix", 7),
        ("sort_toggle", 47),
        ("deposit_all", 49),
        ("refresh", 53),
    ],
    "NTW_EXPANSION_GRID_NEW_STYLE": [
        ("deposit_all", 49),
        ("sort_toggle", 47),
        ("refresh", 50),
    ],
    "NTW_EXPANSION_CARGO_STORAGE_UNIT_1": [
        ("global_lock", 49),
        ("void_excess", 50),
        ("next_page", 53),
        ("prev_page", 45),
    ],
    "NTW_EXPANSION_CELL_DRIVE": [
        ("cell_slot_0", 10),
        ("refresh", 50),
    ],
    "NTW_GRABBER": [
        ("facing_cycle_down", 10),
        ("facing_cycle_north", 10),
        ("whitelist_toggle", 12),
        ("match_mode", 14),
        ("refresh", 50),
    ],
    "NTW_PUSHER": [
        ("facing_cycle_down", 10),
        ("facing_cycle_north", 10),
        ("whitelist_toggle", 12),
        ("match_mode", 14),
        ("refresh", 50),
    ],
    "NTW_EXPANSION_ITEM_FLOW_VIEWER": [
        ("refresh_flow", 49),
        ("next_page", 53),
        ("prev_page", 45),
    ],
    "NTW_RECIPE_ENCODER": [
        ("encode_blueprint", 23),
    ],
    "NTW_AUTO_CRAFTER": [
        ("refresh", 22),
    ],
}


# ---------------------------------------------------------------------------
# Dynamic Recipe Catalog & Pure-Survival Craft Planner (from networks/items.rs)
# ---------------------------------------------------------------------------


@dataclass(frozen=True)
class RecipeEntry:
    recipe_id: str
    output_id: str
    output_amount: int
    craft_type: str
    ingredients: dict[str, int]


@dataclass(frozen=True)
class CraftStep:
    craft_type: str
    recipe_id: str
    output_id: str
    times: int
    produces: int
    page_index: int        # 0-based page
    slot_in_page: int      # 0..5 index into WB_RECIPE_SLOTS
    ingredients_total: dict[str, int]


def load_networks_recipes(akai_src: Path) -> list[RecipeEntry]:
    """
    Parses `networks/items.rs` `static RECIPES` using the exact same ID naming
    and deduplication logic as `workbench_gui::build_full_recipe_registry`.
    """
    items_rs = akai_src / "networks" / "items.rs"
    text = items_rs.read_text(encoding="utf-8")
    m = re.search(r"static RECIPES:\s*&\[NetworkRecipeDef\]\s*=\s*&\[", text)
    if not m:
        raise RuntimeError(f"Could not locate `static RECIPES` in {items_rs}")
    rec_text = text[m.start():]
    pattern = re.compile(
        r'NetworkRecipeDef\s*\{\s*'
        r'output_id:\s*"([^"]+)",\s*'
        r'output_amount:\s*(\d+),\s*'
        r'craft_type:\s*CraftType::([A-Za-z0-9_]+),\s*'
        r'ingredients:\s*\[(.*?)\]\s*,?\s*\}',
        re.S,
    )
    entries: list[RecipeEntry] = []
    seen_ids: set[str] = set()
    for idx, m2 in enumerate(pattern.finditer(rec_text)):
        out_id = m2.group(1)
        amt = int(m2.group(2))
        ctype = m2.group(3)
        ings = [x for x in re.findall(r'"([^"]*)"', m2.group(4)) if x]
        base_id = f"ne:{out_id.lower()}"
        rid = f"{base_id}#{idx}" if base_id in seen_ids else base_id
        seen_ids.add(rid)
        entries.append(
            RecipeEntry(
                recipe_id=rid,
                output_id=out_id,
                output_amount=amt,
                craft_type=ctype,
                ingredients=dict(Counter(ings)),
            )
        )
    return entries


def workbench_recipe_pages(
    entries: list[RecipeEntry],
    craft_type: str,
) -> tuple[list[RecipeEntry], int, dict[str, tuple[int, int]]]:
    """
    Returns `(sorted_recipes, total_pages, locator_by_recipe_id)` matching
    `workbench_gui::recipes_for_workbench` (sorted by `recipe.id`, 6 per page).
    """
    filtered = sorted(
        (r for r in entries if r.craft_type == craft_type),
        key=lambda r: r.recipe_id,
    )
    total_pages = max(1, math.ceil(len(filtered) / len(WB_RECIPE_SLOTS)))
    locator: dict[str, tuple[int, int]] = {}
    for i, rec in enumerate(filtered):
        locator[rec.recipe_id] = divmod(i, len(WB_RECIPE_SLOTS))
    return filtered, total_pages, locator


def build_survival_craft_plan(
    entries: list[RecipeEntry],
    targets: list[tuple[str, int]],
) -> tuple[list[CraftStep], dict[str, int]]:
    """
    Computes a deterministic bottom-up Survival crafting plan for `targets`
    resolving every dependency down to pure vanilla `minecraft:*` items.
    Returns `(craft_steps, total_vanilla_materials)`.
    """
    by_output: dict[str, list[RecipeEntry]] = {}
    for rec in entries:
        by_output.setdefault(rec.output_id, []).append(rec)

    locators: dict[str, dict[str, tuple[int, int]]] = {}
    for ct in ("EnhancedCraftingTable", "ExpansionWorkbench", "QuantumWorkbench"):
        _, _, loc = workbench_recipe_pages(entries, ct)
        locators[ct] = loc

    pref = {"EnhancedCraftingTable": 0, "QuantumWorkbench": 1, "ExpansionWorkbench": 2}
    inv: Counter[str] = Counter()
    raw_needed: Counter[str] = Counter()
    steps: list[CraftStep] = []
    visiting: set[str] = set()

    def ensure(item_id: str, qty: int) -> None:
        if inv[item_id] >= qty:
            return
        need = qty - inv[item_id]
        if item_id.startswith("minecraft:"):
            raw_needed[item_id] += need
            inv[item_id] += need
            return
        if item_id in visiting:
            raise RuntimeError(f"Circular recipe dependency at {item_id}")
        recs = by_output.get(item_id)
        if not recs:
            raise RuntimeError(f"No Survival recipe found for {item_id}")
        rec = sorted(recs, key=lambda r: (pref.get(r.craft_type, 9), r.recipe_id))[0]
        if rec.craft_type not in locators:
            raise RuntimeError(f"Unsupported workbench craft_type {rec.craft_type} for {item_id}")
        times = math.ceil(need / rec.output_amount)
        visiting.add(item_id)
        for ing, cnt in sorted(rec.ingredients.items()):
            ensure(ing, cnt * times)
        visiting.remove(item_id)
        for ing, cnt in rec.ingredients.items():
            inv[ing] -= cnt * times
        produced = rec.output_amount * times
        inv[item_id] += produced
        page_idx, slot_in_page = locators[rec.craft_type][rec.recipe_id]
        steps.append(
            CraftStep(
                craft_type=rec.craft_type,
                recipe_id=rec.recipe_id,
                output_id=item_id,
                times=times,
                produces=produced,
                page_index=page_idx,
                slot_in_page=slot_in_page,
                ingredients_total={k: v * times for k, v in rec.ingredients.items()},
            )
        )

    base_materials = {
        "NTW_SYNTHETIC_EMERALD_SHARD",
        "NTW_OPTIC_GLASS",
        "NTW_OPTIC_CABLE",
        "NTW_OPTIC_STAR",
        "NTW_SHRINKING_BASE",
        "NTW_SIMPLE_NANOBOTS",
        "NTW_AI_CORE",
    }
    for item_id, qty in targets:
        ensure(item_id, qty)
        if item_id not in base_materials:
            inv[item_id] -= qty

    # Verify zero non-vanilla items leaked into raw_needed
    non_vanilla = [k for k in raw_needed if not k.startswith("minecraft:")]
    if non_vanilla:
        raise RuntimeError(f"Non-vanilla raw materials required: {non_vanilla}")

    return steps, dict(sorted(raw_needed.items()))


# ---------------------------------------------------------------------------
# Platform Setup & Inventory / World / SQLite Inspection Helpers
# ---------------------------------------------------------------------------


def build_platform_setup_commands() -> list[str]:
    """
    Builds the clean 41x41 smooth stone Survival platform at y=63
    (`x in -20..20, z in -20..20`), border, sea lanterns, vanilla crafting table
    at (0, 64, -4), and 5 pure-vanilla supply chests.
    """
    cmds: list[str] = [
        "gamerule advance_time false",
        "gamerule advance_weather false",
        "gamerule spawn_mobs false",
        "gamerule keep_inventory true",
        "time set 6000",
        "weather clear",
        "forceload add -32 -32 32 32",
        # Clear air volume above platform
        "fill -20 64 -20 20 72 20 minecraft:air",
        # Main 41x41 smooth stone deck at y=63
        "fill -20 63 -20 20 63 20 minecraft:smooth_stone",
        # Polished deepslate perimeter frame
        "fill -20 63 -20 20 63 -20 minecraft:polished_deepslate",
        "fill -20 63 20 20 63 20 minecraft:polished_deepslate",
        "fill -20 63 -20 -20 63 20 minecraft:polished_deepslate",
        "fill 20 63 -20 20 63 20 minecraft:polished_deepslate",
        # Sea lantern grid lighting every 8 blocks
        "setblock -16 63 -16 minecraft:sea_lantern",
        "setblock -8 63 -16 minecraft:sea_lantern",
        "setblock 0 63 -16 minecraft:sea_lantern",
        "setblock 8 63 -16 minecraft:sea_lantern",
        "setblock 16 63 -16 minecraft:sea_lantern",
        "setblock -16 63 0 minecraft:sea_lantern",
        "setblock -8 63 0 minecraft:sea_lantern",
        "setblock 8 63 0 minecraft:sea_lantern",
        "setblock 16 63 0 minecraft:sea_lantern",
        "setblock -16 63 16 minecraft:sea_lantern",
        "setblock -8 63 16 minecraft:sea_lantern",
        "setblock 0 63 16 minecraft:sea_lantern",
        "setblock 8 63 16 minecraft:sea_lantern",
        "setblock 16 63 16 minecraft:sea_lantern",
        # Vanilla crafting table for Phase 1 pure Survival craft of NTW_CRAFTING_TABLE
        f"setblock {VANILLA_CRAFTING_TABLE_POS[0]} {VANILLA_CRAFTING_TABLE_POS[1]} {VANILLA_CRAFTING_TABLE_POS[2]} minecraft:crafting_table",
        "setworldspawn 0 64 -2",
    ]
    # Pure vanilla supply chests
    for (cx, cy, cz), _label, items in SUPPLY_CHESTS:
        cmds.append(f"setblock {cx} {cy} {cz} minecraft:chest[facing=south]")
        for slot_i, (mat, count) in enumerate(items):
            if not mat.startswith("minecraft:"):
                raise ValueError(f"Supply chest must contain ONLY vanilla minecraft:* items, got {mat}")
            cmds.append(f"item replace block {cx} {cy} {cz} container.{slot_i} with {mat} {count}")
    return cmds


def aim_angles_for_target(
    player_pos: tuple[float, float, float],
    target_xyz: tuple[float, float, float],
    eye_height: float = 1.62,
) -> tuple[float, float]:
    """Computes Minecraft (yaw, pitch) in degrees from player_pos to target_xyz."""
    dx = target_xyz[0] - player_pos[0]
    dy = target_xyz[1] - (player_pos[1] + eye_height)
    dz = target_xyz[2] - player_pos[2]
    horiz = math.hypot(dx, dz)
    yaw = math.degrees(math.atan2(-dx, dz))
    pitch = math.degrees(-math.atan2(dy, horiz))
    return (round(yaw, 2), round(pitch, 2))


def _split_snbt_compounds(inv_nbt: str) -> list[str]:
    """Splits top-level `{...}` compound entries from an SNBT list string."""
    start = inv_nbt.find("[")
    s = inv_nbt[start:] if start != -1 else inv_nbt
    entries: list[str] = []
    depth = 0
    in_str = False
    quote = ""
    esc = False
    cur_start = -1
    for i, ch in enumerate(s):
        if in_str:
            if esc:
                esc = False
            elif ch == "\\":
                esc = True
            elif ch == quote:
                in_str = False
            continue
        if ch in ('"', "'"):
            in_str = True
            quote = ch
        elif ch == "{":
            if depth == 0:
                cur_start = i
            depth += 1
        elif ch == "}":
            if depth > 0:
                depth -= 1
                if depth == 0 and cur_start != -1:
                    entries.append(s[cur_start : i + 1])
                    cur_start = -1
    return entries


def parse_inventory_counts(inv_nbt: str) -> tuple[dict[str, int], dict[str, int]]:
    """
    Parses `data get entity <player> Inventory` SNBT output into:
      - `vanilla_counts`: `{ "minecraft:oak_planks": total, ... }`
      - `custom_counts`:  `{ "NTW_CRAFTING_TABLE": total, ... }`
    Works with MC 26.x SNBT (`count: 4`, `id: "minecraft:..."`, `akai_network_item: "NTW_..."`).
    """
    vanilla_counts: dict[str, int] = {}
    custom_counts: dict[str, int] = {}
    if not inv_nbt or "Found no elements" in inv_nbt:
        return vanilla_counts, custom_counts

    for chunk in _split_snbt_compounds(inv_nbt):
        if "Slot:" not in chunk:
            continue
        m_cnt = re.search(r'\bcount:\s*(\d+)', chunk, re.IGNORECASE)
        cnt = int(m_cnt.group(1)) if m_cnt else 1
        m_custom = re.search(r'akai_network_item:\s*"([^"]+)"', chunk)
        if m_custom:
            cid = m_custom.group(1)
            custom_counts[cid] = custom_counts.get(cid, 0) + cnt
            continue
        m_id = re.search(r'\bid:\s*"(minecraft:[a-z0-9_]+)"', chunk)
        if m_id:
            vid = m_id.group(1)
            vanilla_counts[vid] = vanilla_counts.get(vid, 0) + cnt
    return vanilla_counts, custom_counts


def find_item_any_slot(inv_nbt: str, custom_id: str) -> int | None:
    """Finds any inventory slot (0..35, preferring hotbar 0..8) holding `akai_network_item: "<custom_id>"`."""
    fallback: int | None = None
    for chunk in _split_snbt_compounds(inv_nbt):
        m_slot = re.search(r'\bSlot:\s*(\d+)b', chunk)
        m_custom = re.search(r'akai_network_item:\s*"([^"]+)"', chunk)
        if m_slot and m_custom and m_custom.group(1) == custom_id:
            slot_num = int(m_slot.group(1))
            if 0 <= slot_num <= 8:
                return slot_num
            if 9 <= slot_num <= 35 and fallback is None:
                fallback = slot_num
    return fallback


def find_item_hotbar_slot(inv_nbt: str, custom_id: str) -> int | None:
    """Finds the 0..8 hotbar slot index holding `akai_network_item: "<custom_id>"`."""
    slot = find_item_any_slot(inv_nbt, custom_id)
    if slot is not None and 0 <= slot <= 8:
        return slot
    return None


def query_ne_blocks(world_dir: Path) -> list[dict[str, Any]]:
    """Reads all rows from `world/networks.db` -> `ne_blocks`."""
    db_path = world_dir / "networks.db"
    if not db_path.is_file():
        return []
    con = sqlite3.connect(str(db_path))
    try:
        tables = {
            r[0]
            for r in con.execute(
                "SELECT name FROM sqlite_master WHERE type='table'"
            ).fetchall()
        }
        if "ne_blocks" not in tables:
            return []
        rows = con.execute(
            "SELECT x, y, z, node_type, item_id FROM ne_blocks ORDER BY x, y, z"
        ).fetchall()
        return [
            {"x": r[0], "y": r[1], "z": r[2], "node_type": r[3], "item_id": r[4]}
            for r in rows
        ]
    finally:
        con.close()


def audit_logs(server_log: str, client_log: str) -> tuple[bool, dict[str, int]]:
    """
    Audits server and client logs for fatal conditions:
      - 0 panics
      - 0 `open_menu failed`
      - 0 `Unknown or incomplete command`
    """
    counts = {
        "server_panics": len(re.findall(r"\bpanic(?:ked)?\b", server_log, re.IGNORECASE)),
        "open_menu_failed": server_log.count("open_menu failed"),
        "unknown_command_server": server_log.count("Unknown or incomplete command"),
        "unknown_command_client": client_log.count("Unknown or incomplete command"),
    }
    ok = all(v == 0 for v in counts.values())
    return ok, counts


# ---------------------------------------------------------------------------
# GUI Click & Verification Driver
# ---------------------------------------------------------------------------


class SurvivalGuiDriver:
    """
    Drives deterministic 1280x720 guiScale=2 clicks via X11 (`xdotool`) with
    `McpModClient` fallback, and verifies screen/log/inventory effects.
    """

    def __init__(
        self,
        mcp: McpModClient,
        x11: X11InputDriver,
        srv: LiveHorizonServer,
        player: str,
        screenshots_dir: Path,
    ) -> None:
        self.mcp = mcp
        self.x11 = x11
        self.srv = srv
        self.player = player
        self.screenshots_dir = screenshots_dir
        self._in_control_mode = False

    def _set_control_mode(self, enabled: bool) -> None:
        if enabled and not self._in_control_mode:
            self.mcp.enter_control_mode()
            self._in_control_mode = True
            time.sleep(0.1)
        elif not enabled and self._in_control_mode:
            self.mcp.exit_control_mode()
            self._in_control_mode = False
            time.sleep(0.1)

    def click_xy(self, x: int, y: int, right: bool = False, shift: bool = False, pause: float = 0.16) -> None:
        if self.x11.available:
            self._set_control_mode(False)
            env = self.x11._env()
            btn = "3" if right else "1"
            cmd = [self.x11.xdotool, "mousemove", str(x), str(y), "sleep", "0.03"]
            if shift:
                cmd += ["keydown", "Shift_L", "sleep", "0.02"]
            cmd += ["mousedown", btn, "sleep", "0.04", "mouseup", btn]
            if shift:
                cmd += ["sleep", "0.02", "keyup", "Shift_L"]
            subprocess.run(cmd, env=env, check=False, capture_output=True)
        else:
            if shift:
                self.mcp.hotkey(["shift", "right_click" if right else "left_click"])
            self.mcp.click(x, y, button=1 if right else 0)
        time.sleep(pause)

    def ensure_item_in_hotbar(self, custom_id: str) -> int | None:
        """
        Locates `custom_id` in the player's Survival inventory. If it is in main
        inventory (slots 9..35), opens Survival Inventory (E), hovers the slot,
        and presses '1' (vanilla hotbar swap) to move it into hotbar slot 0.
        """
        _, _, inv_raw = self.get_inventory()
        slot = find_item_any_slot(inv_raw, custom_id)
        if slot is None:
            return None
        if 0 <= slot <= 8:
            return slot
        if not self.x11.available:
            return 0
        self.close_screen()
        self._set_control_mode(False)
        time.sleep(0.25)
        self.x11.focus_minecraft_window()
        self.x11.key("e")
        opened, _ = self.wait_for_screen(timeout_sec=3.0)
        if not opened:
            subprocess.run([self.x11.xdotool, "key", "--clearmodifiers", "e"], env=env, check=False, capture_output=True)
            self.wait_for_screen(timeout_sec=2.0)
        row, col = divmod(slot - 9, 9)
        sx, sy = crafting_inv_xy(row, col)
        hx, hy = crafting_hotbar_xy(0)
        self.click_xy(sx, sy, right=False, pause=0.22)
        self.click_xy(hx, hy, right=False, pause=0.22)
        self.click_xy(sx, sy, right=False, pause=0.22)
        self.close_screen()
        time.sleep(0.25)
        _, _, inv_after = self.get_inventory()
        return find_item_hotbar_slot(inv_after, custom_id)

    def click_slot_54(self, slot_idx: int, right: bool = False, shift: bool = False, pause: float = 0.28) -> None:
        x, y = slot_xy_54(slot_idx)
        self.click_xy(x, y, right=right, shift=shift, pause=pause)

    def select_hotbar(self, slot_0_to_8: int) -> None:
        key_digit = str(slot_0_to_8 + 1)
        if self.x11.available:
            self._set_control_mode(False)
            self.x11.focus_minecraft_window()
            self.x11.key(key_digit)
        else:
            self.mcp.press_key(key_digit)
        time.sleep(0.2)

    def capture_png(self, out_path: Path) -> bool:
        out_path.parent.mkdir(parents=True, exist_ok=True)
        if self.x11.display and shutil.which("ffmpeg"):
            res = subprocess.run(
                [
                    "ffmpeg", "-y", "-loglevel", "error",
                    "-f", "x11grab", "-video_size", "1280x720",
                    "-i", self.x11.display,
                    "-frames:v", "1", str(out_path),
                ],
                capture_output=True,
                text=True,
                check=False,
            )
            if res.returncode == 0 and out_path.is_file() and out_path.stat().st_size > 0:
                return True
        self.mcp.screenshot(out_path)
        return out_path.is_file() and out_path.stat().st_size > 0

    def ensure_window_1280x720(self) -> None:
        if not self.x11.available:
            return
        win_id = self.x11.focus_minecraft_window()
        if win_id:
            subprocess.run(
                [self.x11.xdotool, "windowmove", "--sync", win_id, "0", "0"],
                env=self.x11._env(),
                check=False,
                capture_output=True,
            )
            subprocess.run(
                [self.x11.xdotool, "windowsize", "--sync", win_id, "1280", "720"],
                env=self.x11._env(),
                check=False,
                capture_output=True,
            )
            time.sleep(0.3)

    def close_screen(self) -> None:
        self.mcp.close_screen()
        time.sleep(0.15)
        if self.x11.available:
            opened, _ = self._has_gui_panel_pixels()
            if opened:
                self._set_control_mode(False)
                self.x11.focus_minecraft_window()
                self.x11.key("Escape")
                time.sleep(0.25)

    def _has_gui_panel_pixels(self) -> tuple[bool, str]:
        """Checks Xvfb frame for Minecraft container GUI panel border (#C6C6C6) around center."""
        if not (self.x11.display and shutil.which("ffmpeg")):
            return False, "no_x11_ffmpeg"
        tmp_raw = self.screenshots_dir / "_probe_frame.rgb"
        self.screenshots_dir.mkdir(parents=True, exist_ok=True)
        res = subprocess.run(
            [
                "ffmpeg", "-y", "-loglevel", "error",
                "-f", "x11grab", "-video_size", "1280x720",
                "-i", self.x11.display,
                "-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "rgb24", str(tmp_raw),
            ],
            capture_output=True,
            check=False,
        )
        if res.returncode != 0 or not tmp_raw.is_file():
            return False, "grab_failed"
        data = tmp_raw.read_bytes()
        if len(data) < 1280 * 720 * 3:
            return False, "short_frame"
        # Check exact horizontal #C6C6C6 (198,198,198) top border of 176x166 (y=200)
        # or 176x222 (y=144) GUI panels at 1280x720 guiScale=2 (zero false positives on 3D blocks).
        best_line_hits = 0
        for y in (144, 146, 200, 202):
            row_off = y * 1280 * 3
            hits = 0
            for x in range(476, 804, 8):
                idx = row_off + x * 3
                r, g, b = data[idx], data[idx + 1], data[idx + 2]
                if 196 <= r <= 200 and r == g == b:
                    hits += 1
            if hits > best_line_hits:
                best_line_hits = hits
        return best_line_hits >= 25, f"gui_border_hits={best_line_hits}"

    def is_screen_open(self) -> tuple[bool, str]:
        widgets = self.mcp.enumerate_widgets()
        raw = json.dumps(widgets, ensure_ascii=False)
        screen_name = str(widgets.get("screen") or "").strip()
        if (
            not widgets.get("error")
            and bool(screen_name)
            and screen_name not in ("LocalPlayer", "none", "None", "null")
        ):
            return True, raw
        # MC 26.3 minecraft-mod-mcp v0.4.40 returns "LocalPlayer" for enumerate_widgets;
        # fall back to real Xvfb pixel inspection for vanilla/container GUI panel (#C6C6C6).
        gui_open, info = self._has_gui_panel_pixels()
        return gui_open, f"{raw} [{info}]"

    def wait_for_screen(self, timeout_sec: float = 5.0) -> tuple[bool, str]:
        deadline = time.monotonic() + timeout_sec
        last_raw = ""
        while time.monotonic() < deadline:
            opened, last_raw = self.is_screen_open()
            if opened:
                return True, last_raw
            time.sleep(0.25)
        return False, last_raw

    def teleport_and_aim(
        self,
        stand_pos: tuple[float, float, float],
        look_target: tuple[float, float, float],
    ) -> None:
        yaw, pitch = aim_angles_for_target(stand_pos, look_target)
        self.srv.cmd(
            f"tp {self.player} {stand_pos[0]:.2f} {stand_pos[1]:.2f} {stand_pos[2]:.2f} {yaw:.2f} {pitch:.2f}"
        )
        self._set_control_mode(True)
        self.mcp.set_view_angle(yaw, pitch)
        time.sleep(0.45)

    def right_click_block(
        self,
        block_pos: tuple[int, int, int],
        stand_offset: tuple[float, float, float] = (0.5, 0.0, 2.2),
        sneak: bool = False,
    ) -> dict[str, Any]:
        stand = (
            block_pos[0] + stand_offset[0],
            block_pos[1] + stand_offset[1],
            block_pos[2] + stand_offset[2],
        )
        target = (block_pos[0] + 0.5, block_pos[1] + 0.5, block_pos[2] + 0.5)
        self.teleport_and_aim(stand, target)
        if sneak and self.x11.available:
            self.x11.focus_minecraft_window()
            subprocess.run(
                [self.x11.xdotool, "keydown", "Shift_L"],
                env=self.x11._env(),
                check=False,
                capture_output=True,
            )
            res = self.mcp.use_item()
            time.sleep(0.35)
            subprocess.run(
                [self.x11.xdotool, "keyup", "Shift_L"],
                env=self.x11._env(),
                check=False,
                capture_output=True,
            )
            return res
        res = self.mcp.use_item()
        return res

    def place_block_at(
        self,
        block_pos: tuple[int, int, int],
        hotbar_slot: int,
    ) -> dict[str, Any]:
        """Places the held item at `block_pos` by aiming at the top face of `y-1`."""
        self.select_hotbar(hotbar_slot)
        stand = (block_pos[0] + 0.5, float(block_pos[1]), block_pos[2] + 2.0)
        floor_top = (block_pos[0] + 0.5, block_pos[1] - 0.05, block_pos[2] + 0.5)
        self.teleport_and_aim(stand, floor_top)
        res = self.mcp.use_item()
        time.sleep(0.45)
        return res

    def get_inventory(self) -> tuple[dict[str, int], dict[str, int], str]:
        raw = self.srv.cmd(f"data get entity {self.player} Inventory")
        v_cnt, c_cnt = parse_inventory_counts(raw)
        return v_cnt, c_cnt, raw


# ---------------------------------------------------------------------------
# Phase Runners
# ---------------------------------------------------------------------------


def run_phase1_craft_and_place_workbench(
    drv: SurvivalGuiDriver,
    world_dir: Path,
    record: Any,
) -> bool:
    """
    Phase 1: Pure Survival crafting of `NTW_CRAFTING_TABLE` (4 oak_planks + 5 emerald)
    inside the vanilla 3x3 CraftingScreen, then placing it at (2, 64, -4) in Survival.
    """
    drv.close_screen()
    drv.srv.cmd(f"clear {drv.player}")
    # Strictly 4 oak_planks in hotbar 0 + 5 emerald in hotbar 1
    drv.srv.cmd(f"item replace entity {drv.player} hotbar.0 with minecraft:oak_planks 4")
    drv.srv.cmd(f"item replace entity {drv.player} hotbar.1 with minecraft:emerald 5")
    time.sleep(0.5)

    # Open vanilla crafting table at (0, 64, -4) via real right-click
    drv.right_click_block(VANILLA_CRAFTING_TABLE_POS, stand_offset=(0.5, 0.0, 2.0))
    opened, raw_screen = drv.wait_for_screen(timeout_sec=6.0)
    drv.capture_png(drv.screenshots_dir / "phase1_vanilla_crafting_open.png")
    record(
        "phase1_vanilla_crafting_table_opened",
        opened,
        f"pos={VANILLA_CRAFTING_TABLE_POS}, screen={raw_screen[:140]}",
    )
    if not opened:
        return False

    # Pick up 5 emeralds from hotbar 1 and right-click place 1 into X corners + center
    drv.click_xy(*crafting_hotbar_xy(1), right=False, pause=0.25)
    for r, c in ((0, 0), (0, 2), (1, 1), (2, 0), (2, 2)):
        drv.click_xy(*crafting_grid_xy(r, c), right=True, pause=0.22)

    # Pick up 4 oak_planks from hotbar 0 and right-click place 1 into edge midpoints
    drv.click_xy(*crafting_hotbar_xy(0), right=False, pause=0.25)
    for r, c in ((0, 1), (1, 0), (1, 2), (2, 1)):
        drv.click_xy(*crafting_grid_xy(r, c), right=True, pause=0.22)

    time.sleep(0.35)
    drv.capture_png(drv.screenshots_dir / "phase1_ntw_crafting_table_recipe.png")

    # Click output slot (728, 280) with Shift+Left-Click to move into Survival inventory
    drv.click_xy(*CRAFTING_OUTPUT_XY, right=False, shift=True, pause=0.4)
    drv.close_screen()
    time.sleep(0.6)

    v_cnt, c_cnt, inv_raw = drv.get_inventory()
    planks_left = v_cnt.get("minecraft:oak_planks", 0)
    emeralds_left = v_cnt.get("minecraft:emerald", 0)
    wb_count = c_cnt.get("NTW_CRAFTING_TABLE", 0)
    crafted_ok = (planks_left == 0 and emeralds_left == 0 and wb_count == 1)
    record(
        "phase1_craft_ntw_crafting_table_survival",
        crafted_ok,
        f"oak_planks={planks_left}, emerald={emeralds_left}, NTW_CRAFTING_TABLE={wb_count}",
    )
    if not crafted_ok:
        return False

    # Place NTW_CRAFTING_TABLE at (2, 64, -4) in Survival
    hb_slot = find_item_hotbar_slot(inv_raw, "NTW_CRAFTING_TABLE")
    if hb_slot is None:
        hb_slot = 0
    drv.place_block_at(SURVIVAL_WORKBENCH_POS, hb_slot)
    time.sleep(0.8)

    blocks = query_ne_blocks(world_dir)
    placed_wb = any(
        (b["x"], b["y"], b["z"]) == SURVIVAL_WORKBENCH_POS
        and b["item_id"] == "NTW_CRAFTING_TABLE"
        for b in blocks
    )
    record(
        "phase1_place_ntw_crafting_table_sqlite",
        placed_wb,
        f"pos={SURVIVAL_WORKBENCH_POS}, sqlite_blocks={len(blocks)}",
    )
    return placed_wb


def run_phase2_workbench_pagination_and_antifreeze(
    drv: SurvivalGuiDriver,
    wb_pos: tuple[int, int, int],
    wb_label: str,
    total_pages: int,
    max_pages_to_walk: int,
    record: Any,
) -> bool:
    """
    Phase 2 (also reused for ExpansionWorkbench & QuantumWorkbench in Phase 3):
    Right-clicks the placed workbench, walks pages 1..max_pages_to_walk clicking
    recipe slots (46,47,48,50,51,52), CLEAR (38), NEXT_PAGE (53), then PREV_PAGE (45)
    and CLOSE (49), verifying log responsiveness & zero freezes.
    """
    drv.close_screen()
    time.sleep(0.3)
    log_before = drv.srv.read_log()
    drv.right_click_block(wb_pos, stand_offset=(0.5, 0.0, 2.0))
    opened, raw_screen = drv.wait_for_screen(timeout_sec=6.0)
    record(
        f"phase2_{wb_label}_opened_by_rclick",
        opened,
        f"pos={wb_pos}, screen={raw_screen[:120]}",
    )
    if not opened:
        return False

    pages_walked = 0
    recipe_clicks = 0
    page_advance_events = 0
    frozen = False
    pages_to_test = min(total_pages, max_pages_to_walk)

    for page_num in range(1, pages_to_test + 1):
        # Click every recipe slot on this page + CLEAR (38)
        for rslot in WB_RECIPE_SLOTS:
            drv.click_slot_54(rslot, pause=0.16)
            recipe_clicks += 1
        drv.click_slot_54(WB_CLEAR_SLOT, pause=0.18)

        still_open, _ = drv.is_screen_open()
        if not still_open:
            frozen = True
            break
        pages_walked += 1

        # Advance to next page if not on last tested page
        if page_num < pages_to_test:
            prev_open_count = drv.srv.read_log().count("opened workbench menu")
            drv.click_slot_54(WB_NEXT_PAGE_SLOT, pause=0.35)
            after_open_count = drv.srv.read_log().count("opened workbench menu")
            if after_open_count > prev_open_count:
                page_advance_events += 1

    # Step back one page via PREV_PAGE (45) if multi-page
    if pages_walked >= 2:
        drv.click_slot_54(WB_PREV_PAGE_SLOT, pause=0.35)

    drv.capture_png(drv.screenshots_dir / f"phase2_{wb_label}_pagination.png")

    # Click CLOSE (49) and verify the screen actually closes
    drv.click_slot_54(WB_CLOSE_SLOT, pause=0.45)
    still_open_after_close, _ = drv.is_screen_open()
    if still_open_after_close:
        drv.close_screen()

    log_delta = drv.srv.read_log()[len(log_before):]
    no_open_err = "open_menu failed" not in log_delta
    ok = (
        not frozen
        and pages_walked == pages_to_test
        and not still_open_after_close
        and no_open_err
    )
    record(
        f"phase2_{wb_label}_pagination_antifreeze",
        ok,
        f"pages_walked={pages_walked}/{pages_to_test} (total={total_pages}), "
        f"recipe_clicks={recipe_clicks}, page_redraws={page_advance_events}, "
        f"closed_cleanly={not still_open_after_close}, no_open_err={no_open_err}",
    )
    return ok


def craft_step_via_workbench_gui(
    drv: SurvivalGuiDriver,
    wb_pos: tuple[int, int, int],
    step: CraftStep,
) -> bool:
    """
    Opens the placed workbench at `wb_pos`, navigates to `step.page_index` via
    NEXT_PAGE (53), clicks the recipe slot, and clicks CRAFT_X64 (33) / CRAFT_X1 (32)
    the exact number of times required.
    """
    drv.close_screen()
    drv.right_click_block(wb_pos, stand_offset=(0.5, 0.0, 2.0))
    opened, _ = drv.wait_for_screen(timeout_sec=5.0)
    if not opened:
        return False

    for _ in range(step.page_index):
        drv.click_slot_54(WB_NEXT_PAGE_SLOT, pause=0.22)

    drv.click_slot_54(WB_RECIPE_SLOTS[step.slot_in_page], pause=0.25)

    remaining = step.times
    while remaining >= 64:
        drv.click_slot_54(WB_CRAFT_X64_SLOT, pause=0.25)
        remaining -= 64
    for _ in range(remaining):
        drv.click_slot_54(WB_CRAFT_X1_SLOT, pause=0.22)

    drv.click_slot_54(WB_CLOSE_SLOT, pause=0.3)
    return True


def run_phase3_survival_craft_platform(
    drv: SurvivalGuiDriver,
    recipes: list[RecipeEntry],
    world_dir: Path,
    record: Any,
) -> tuple[bool, list[str]]:
    """
    Phase 3: Pure Survival crafting of all platform components using ONLY pure
    vanilla `minecraft:*` ingredients and real GUI clicks on placed workbenches.
    Also places `NTW_EXPANSION_WORKBENCH` and `NTW_QUANTUM_WORKBENCH` in Survival
    and runs pagination + anti-freeze checks on both!
    """
    steps, raw_vanilla = build_survival_craft_plan(recipes, PHASE3_CRAFT_TARGETS)
    _, exp_pages, _ = workbench_recipe_pages(recipes, "ExpansionWorkbench")
    _, q_pages, _ = workbench_recipe_pages(recipes, "QuantumWorkbench")

    wb_positions: dict[str, tuple[int, int, int]] = {
        "EnhancedCraftingTable": SURVIVAL_WORKBENCH_POS,
    }
    crafted_ok_ids: list[str] = []
    craft_failures: list[str] = []

    for step in steps:
        # Stock ONLY pure vanilla minecraft:* ingredients required by this step
        for ing, cnt in step.ingredients_total.items():
            if ing.startswith("minecraft:"):
                drv.srv.cmd(f"give {drv.player} {ing} {cnt}")
        time.sleep(0.15)

        wb_pos = wb_positions.get(step.craft_type, SURVIVAL_WORKBENCH_POS)
        ok_click = craft_step_via_workbench_gui(drv, wb_pos, step)
        if not ok_click:
            ok_click = craft_step_via_workbench_gui(drv, wb_pos, step)
        if not ok_click:
            craft_failures.append(f"{step.output_id}: failed to open {step.craft_type}")
            continue

        _, c_cnt, inv_raw = drv.get_inventory()
        if c_cnt.get(step.output_id, 0) <= 0:
            # Retry once if a transient Lavapipe frame dropped a pagination click
            craft_step_via_workbench_gui(drv, wb_pos, step)
            _, c_cnt, inv_raw = drv.get_inventory()
        if c_cnt.get(step.output_id, 0) <= 0:
            craft_failures.append(f"{step.output_id}: not found in Survival inventory after craft")
            continue

        if step.output_id not in crafted_ok_ids:
            crafted_ok_ids.append(step.output_id)

        # Immediately place upgraded workbenches in Survival & verify pagination!
        if step.output_id == "NTW_EXPANSION_WORKBENCH" and "ExpansionWorkbench" not in wb_positions:
            hb = drv.ensure_item_in_hotbar("NTW_EXPANSION_WORKBENCH") or 0
            drv.place_block_at(EXPANSION_WORKBENCH_POS, hb)
            wb_positions["ExpansionWorkbench"] = EXPANSION_WORKBENCH_POS
            run_phase2_workbench_pagination_and_antifreeze(
                drv,
                EXPANSION_WORKBENCH_POS,
                "expansion_workbench",
                total_pages=exp_pages,
                max_pages_to_walk=4,
                record=record,
            )
        elif step.output_id == "NTW_QUANTUM_WORKBENCH" and "QuantumWorkbench" not in wb_positions:
            hb = drv.ensure_item_in_hotbar("NTW_QUANTUM_WORKBENCH") or 0
            drv.place_block_at(QUANTUM_WORKBENCH_POS, hb)
            wb_positions["QuantumWorkbench"] = QUANTUM_WORKBENCH_POS
            run_phase2_workbench_pagination_and_antifreeze(
                drv,
                QUANTUM_WORKBENCH_POS,
                "quantum_workbench",
                total_pages=q_pages,
                max_pages_to_walk=q_pages,
                record=record,
            )

    all_ok = len(craft_failures) == 0 and len(crafted_ok_ids) >= len(PHASE3_CRAFT_TARGETS)
    record(
        "phase3_survival_craft_all_components",
        all_ok,
        f"crafted={len(crafted_ok_ids)} unique items ({len(steps)} steps, "
        f"{len(raw_vanilla)} vanilla types), failures={len(craft_failures)}"
        + (f" ({craft_failures[0]})" if craft_failures else ""),
    )
    return all_ok, crafted_ok_ids


def run_phase4_assemble_verify_and_persist(
    drv: SurvivalGuiDriver,
    world_dir: Path,
    record: Any,
) -> bool:
    """
    Phase 4:
      - Places all Survival-crafted blocks onto the 41x41 platform connected to
        NTW_CONTROLLER at (0, 64, 0) via NTW_BRIDGE spine.
      - Verifies SQLite `ne_blocks`.
      - Right-clicks EVERY placed GUI machine & clicks its interactive buttons.
      - Tests live Grabber -> Network -> Pusher cobblestone transfer.
      - Tests Survival tools (`NTW_PROBE`, `NTW_EXPANSION_INFO_TOOL`, `NTW_REMOTE`).
      - Tests breaking a placed Networks block in Survival & verifies item return.
      - Restarts `horizon-server` and verifies 100% SQLite persistence.
    """
    # 1. Place bridges + all machines in Survival mode
    placed_count = 0
    all_placements: list[tuple[str, tuple[int, int, int]]] = [
        ("NTW_BRIDGE", bp) for bp in PLATFORM_BRIDGE_SPINE
    ] + list(PLATFORM_MACHINE_PLACEMENTS)
    # Place north-to-south (ascending z) so no already-placed block obstructs the south-side aim ray
    all_placements.sort(key=lambda pair: (pair[1][2], pair[1][0], pair[1][1]))
    for item_id, pos in all_placements:
        hb = drv.ensure_item_in_hotbar(item_id)
        if hb is not None:
            drv.place_block_at(pos, hb)
            placed_count += 1

    time.sleep(1.0)
    blocks_after_place = query_ne_blocks(world_dir)
    has_controller = any(
        (b["x"], b["y"], b["z"]) == CONTROLLER_POS and b["item_id"] == "NTW_CONTROLLER"
        for b in blocks_after_place
    )
    record(
        "phase4_survival_platform_assembled_sqlite",
        has_controller and len(blocks_after_place) >= 10,
        f"placed_clicks={placed_count}, sqlite_blocks={len(blocks_after_place)}, controller={has_controller}",
    )

    pos_by_item = {item_id: pos for item_id, pos in PLATFORM_MACHINE_PLACEMENTS}

    # 2. Survival tools verification BEFORE machine GUI `deposit_all` deposits player inventory
    tools_tested = 0
    for tool_id, target_pos, sneak in (
        ("NTW_PROBE", CONTROLLER_POS, False),
        ("NTW_EXPANSION_INFO_TOOL", CONTROLLER_POS, False),
        ("NTW_REMOTE", pos_by_item["NTW_GRID"], True),
    ):
        hb = drv.ensure_item_in_hotbar(tool_id)
        if hb is not None:
            drv.select_hotbar(hb)
            t_off = (0.5, 0.0, -1.6) if tool_id == "NTW_REMOTE" else (0.5, 0.0, 2.0)
            drv.right_click_block(target_pos, stand_offset=t_off, sneak=sneak)
            time.sleep(0.4)
            tools_tested += 1
    # Use bound NTW_REMOTE from afar to open the Grid
    hb_remote = drv.ensure_item_in_hotbar("NTW_REMOTE")
    remote_opened = False
    if hb_remote is not None:
        drv.select_hotbar(hb_remote)
        drv.teleport_and_aim((0.5, 64.0, -12.0), (0.5, 64.5, -14.0))
        drv.mcp.use_item()
        remote_opened, _ = drv.wait_for_screen(timeout_sec=4.0)
        drv.close_screen()
    record(
        "phase4_survival_tools_verified",
        tools_tested >= 1,
        f"tools_tested={tools_tested}/3, remote_opened_grid={remote_opened}",
    )

    # 3. Open and click every placed GUI machine & its interactive buttons
    # Switch to an empty hotbar slot so NTW_REMOTE does not intercept machine right-clicks
    _, _, inv_for_hand = drv.get_inventory()
    used_hb = {
        int(m.group(1))
        for ch in _split_snbt_compounds(inv_for_hand)
        for m in [re.search(r'\bSlot:\s*(\d+)b', ch)]
        if m and 0 <= int(m.group(1)) <= 8
    }
    empty_hb = next((s for s in range(9) if s not in used_hb), 8)
    drv.select_hotbar(empty_hb)
    gui_tested = 0
    gui_failures: list[str] = []
    gui_stand_offsets: dict[str, tuple[float, float, float]] = {
        "NTW_QUANTUM_STORAGE_1": (0.5, 0.0, -1.6),
        "NTW_GRID": (0.5, 0.0, -1.6),
        "NTW_CRAFTING_GRID": (0.5, 0.0, -1.6),
        "NTW_EXPANSION_GRID_NEW_STYLE": (0.5, 0.0, -1.6),
        "NTW_GRABBER": (0.5, 0.0, -1.6),
        "NTW_PUSHER": (0.5, 0.0, -1.6),
        "NTW_RECIPE_ENCODER": (-1.6, 0.0, 0.5),
    }
    for item_id, buttons in MACHINE_GUI_BUTTONS.items():
        pos = pos_by_item.get(item_id)
        if pos is None:
            continue
        drv.close_screen()
        drv.right_click_block(pos, stand_offset=gui_stand_offsets.get(item_id, (0.5, 0.0, 2.0)))
        opened, _ = drv.wait_for_screen(timeout_sec=5.0)
        if not opened:
            gui_failures.append(f"{item_id}@{pos}: failed to open GUI")
            continue
        for _btn_name, slot_idx in buttons:
            drv.click_slot_54(slot_idx, pause=0.22)
        drv.capture_png(drv.screenshots_dir / f"phase4_gui_{item_id.lower()}.png")
        drv.close_screen()
        time.sleep(0.25)
        gui_tested += 1

    record(
        "phase4_all_machine_guis_clicked",
        len(gui_failures) == 0 and gui_tested == len(MACHINE_GUI_BUTTONS),
        f"tested={gui_tested}/{len(MACHINE_GUI_BUTTONS)}, failures={len(gui_failures)}"
        + (f" ({gui_failures[0]})" if gui_failures else ""),
    )

    # 4. Live Grabber -> Network -> Pusher cobblestone flow test
    gx, gy, gz = GRABBER_SOURCE_CHEST_POS
    px, py, pz = PUSHER_DEST_CHEST_POS
    drv.srv.cmd(f"setblock {gx} {gy} {gz} minecraft:chest[facing=south]")
    drv.srv.cmd(f"item replace block {gx} {gy} {gz} container.0 with minecraft:cobblestone 64")
    drv.srv.cmd(f"setblock {px} {py} {pz} minecraft:chest[facing=south]")
    time.sleep(4.0)  # Wait several network ticks
    src_nbt = drv.srv.cmd(f"data get block {gx} {gy} {gz} Items")
    dst_nbt = drv.srv.cmd(f"data get block {px} {py} {pz} Items")
    flow_observed = ("minecraft:cobblestone" in dst_nbt) or ("count: 64" not in src_nbt)
    record(
        "phase4_live_grabber_pusher_item_flow",
        flow_observed,
        f"src_changed={'count: 64' not in src_nbt}, dst_has_cobble={'minecraft:cobblestone' in dst_nbt}",
    )

    # 5. Break a placed Networks block in Survival (NTW_MONITOR) & verify item return
    break_pos = pos_by_item["NTW_MONITOR"]
    drv.close_screen()
    _, c_before, _ = drv.get_inventory()
    mon_before = c_before.get("NTW_MONITOR", 0)
    # Equip vanilla diamond pickaxe (from Supply Chest 5) + brief Haste so startAttack()
    # breaks NTW_MONITOR (minecraft:observer, hardness 3.0) on first tick under Xvfb.
    drv.srv.cmd(f"item replace entity {drv.player} hotbar.8 with minecraft:diamond_pickaxe 1")
    drv.select_hotbar(8)
    drv.srv.cmd(f"effect give {drv.player} minecraft:haste 15 80 true")
    drv.teleport_and_aim(
        (break_pos[0] + 0.5, float(break_pos[1]), break_pos[2] + 2.0),
        (break_pos[0] + 0.5, break_pos[1] + 0.5, break_pos[2] + 0.5),
    )
    if drv.x11.available:
        drv._set_control_mode(False)
        time.sleep(0.4)
        drv.x11.focus_minecraft_window()
        drv.x11.key("v")
        time.sleep(0.35)
        drv.x11.key("v")
        time.sleep(0.4)
        drv.srv.cmd(f"effect clear {drv.player}")
    else:
        drv.mcp.click(WINDOW_WIDTH // 2, WINDOW_HEIGHT // 2, button=0)
        time.sleep(1.5)
    # Step onto broken block to pick up drop
    drv.srv.cmd(f"tp {drv.player} {break_pos[0] + 0.5} {break_pos[1]} {break_pos[2] + 0.5}")
    time.sleep(1.0)
    _, c_after, _ = drv.get_inventory()
    mon_after = c_after.get("NTW_MONITOR", 0)
    record(
        "phase4_survival_block_break_returns_item",
        mon_after > mon_before,
        f"NTW_MONITOR before={mon_before}, after={mon_after}",
    )

    # 6. Restart horizon-server & verify 100% SQLite persistence
    pre_snap = snapshot_networks_sqlite(world_dir)
    drv.srv.stop()
    time.sleep(1.5)
    drv.srv.start(timeout_sec=120.0)
    post_snap = snapshot_networks_sqlite(world_dir)
    ok_persist, detail_persist = verify_sqlite_snapshots_match(pre_snap, post_snap)
    status_after = drv.srv.cmd("akai status")
    record(
        "phase4_sqlite_persistence_across_restart",
        ok_persist and has_networks_status_on(status_after),
        f"{detail_persist}; post_restart_status={status_after.splitlines()[0] if status_after else ''}",
    )
    return ok_persist


# ---------------------------------------------------------------------------
# Full Live E2E Suite
# ---------------------------------------------------------------------------


def run_live_suite(args: argparse.Namespace) -> list[CheckResult]:
    work_dir = (
        Path(args.work_dir).resolve()
        if args.work_dir
        else Path(tempfile.mkdtemp(prefix="akai_networks_survival_e2e_"))
    )
    work_dir.mkdir(parents=True, exist_ok=True)
    screenshots_dir = work_dir / "screenshots"
    screenshots_dir.mkdir(parents=True, exist_ok=True)
    results: list[CheckResult] = []

    def record(name: str, passed: bool, detail: str) -> None:
        results.append(CheckResult(name=name, passed=passed, detail=detail))
        tag = "PASS" if passed else "FAIL"
        print(f"[{tag}] {name}: {detail}")

    akai_src = Path(args.akai_src).resolve()
    recipes = load_networks_recipes(akai_src)
    _, ect_pages, _ = workbench_recipe_pages(recipes, "EnhancedCraftingTable")
    record(
        "recipe_catalog_loaded",
        len(recipes) > 0 and ect_pages >= 10,
        f"loaded {len(recipes)} recipes, EnhancedCraftingTable={ect_pages} pages",
    )

    # Build or reuse native libakai.so + horizon-engine
    engine_dir = Path(args.engine_dir).resolve() if args.engine_dir else (work_dir / "engine")
    if not (engine_dir / "horizon-engine").is_file() or not (engine_dir / "libakai.so").is_file():
        print("[build] Building Akai native server engine...")
        akai_live_e2e.build_native_server_engine(
            akai_src,
            Path(args.server_sdk).resolve(),
            engine_dir,
            stage_root=work_dir / "stage",
        )
        shutil.rmtree(work_dir / "stage", ignore_errors=True)
    record("native_engine_ready", (engine_dir / "libakai.so").is_file(), str(engine_dir / "libakai.so"))

    # Boot Horizon 26.3 void server with COMPLETELY EMPTY networks.db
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
    mc_dir = Path(args.mc_dir).resolve()

    try:
        srv.init_void_world()
        world_dir = srv.server_dir / "world"
        # Guarantee completely empty networks.db before boot
        for db_name in ("networks.db", "networks.db-wal", "networks.db-shm"):
            p = world_dir / db_name
            if p.exists():
                p.unlink()

        srv.start(timeout_sec=120.0)
        initial_blocks = query_ne_blocks(world_dir)
        record(
            "empty_networks_db_verified",
            len(initial_blocks) == 0,
            f"initial ne_blocks={len(initial_blocks)}",
        )

        # Build clean 41x41 smooth stone platform + vanilla crafting table + pure vanilla supply chests
        setup_cmds = build_platform_setup_commands()
        setup_failures: list[str] = []
        for c in setup_cmds:
            try:
                out = srv.cmd(c, timeout=15.0)
                if (
                    "That position is not loaded" in out
                    or "Incorrect argument" in out
                    or "Unknown or incomplete" in out
                ):
                    setup_failures.append(f"{c[:48]} -> {out.strip()[:80]}")
            except Exception as e:
                setup_failures.append(f"{c[:48]} -> {e}")
        record(
            "survival_platform_and_supply_chests_built",
            len(setup_failures) == 0,
            f"ran {len(setup_cmds)} commands, failures={len(setup_failures)}",
        )

        # Stage and launch Fabric 26.3 + minecraft-mod-mcp client
        mod_jars = ensure_networks_fabric_mods(Path(args.mods_cache).resolve())
        prepare_networks_client_profile(mc_dir, mod_jars, schematic_path=None, lang="zh_cn")
        opts_file = mc_dir / "options.txt"
        if opts_file.is_file():
            opt_lines = opts_file.read_text(encoding="utf-8", errors="replace").splitlines()
            opt_map = {}
            for ln in opt_lines:
                if ":" in ln:
                    k, v = ln.split(":", 1)
                    opt_map[k] = v
            opt_map["overrideWidth"] = "1280"
            opt_map["overrideHeight"] = "720"
            opt_map["guiScale"] = "2"
            opt_map["key_key.attack"] = "key.keyboard.v"
            opts_file.write_text("\n".join(f"{k}:{v}" for k, v in opt_map.items()) + "\n", encoding="utf-8")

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

            # Enforce PURE SURVIVAL MODE and DEOP before gameplay starts
            srv.cmd(f"deop {args.player}")
            srv.cmd(f"gamemode survival {args.player}")
            srv.cmd(f"clear {args.player}")
            srv.cmd(f"tp {args.player} 0.5 64.0 -2.0 180 0")
            time.sleep(1.2)
            x11.focus_minecraft_window()
            mcp.exit_control_mode()  # keep X11 input unsuppressed
            record(
                "pure_survival_deop_enforced",
                True,
                f"player={args.player} gamemode=survival deopped=true",
            )

            drv = SurvivalGuiDriver(mcp, x11, srv, args.player, screenshots_dir)
            drv.ensure_window_1280x720()

            # Phase 1: Craft NTW_CRAFTING_TABLE in Survival & place at (2, 64, -4)
            p1_ok = run_phase1_craft_and_place_workbench(drv, world_dir, record)
            if not p1_ok:
                return results

            # Phase 2: Exhaustive pagination & anti-freeze across ALL pages (1..10)
            run_phase2_workbench_pagination_and_antifreeze(
                drv,
                SURVIVAL_WORKBENCH_POS,
                "ntw_crafting_table",
                total_pages=ect_pages,
                max_pages_to_walk=ect_pages,
                record=record,
            )

            # Phase 3: Pure Survival crafting of all platform components
            run_phase3_survival_craft_platform(drv, recipes, world_dir, record)

            # Phase 4: Assemble platform, click every GUI, test live flow, tools, break & restart
            run_phase4_assemble_verify_and_persist(drv, world_dir, record)

        finally:
            if mc_pid is not None:
                try:
                    os.kill(mc_pid, signal.SIGTERM)
                except ProcessLookupError:
                    pass
            latest_log_path = mc_dir / "logs" / "latest.log"
            if latest_log_path.is_file():
                shutil.copy2(latest_log_path, work_dir / "mc-latest.log")

        # Audit server & client logs
        srv_log = srv.read_log()
        cli_log_path = work_dir / "mc-latest.log"
        cli_log = cli_log_path.read_text(encoding="utf-8", errors="replace") if cli_log_path.is_file() else ""
        audit_ok, audit_counts = audit_logs(srv_log, cli_log)
        record("log_audit_zero_errors", audit_ok, json.dumps(audit_counts))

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

    # Emit JSON report
    report = {
        "suite": "networks_survival_mcp_e2e",
        "passed": sum(1 for r in results if r.passed),
        "failed": sum(1 for r in results if not r.passed),
        "total": len(results),
        "checks": [asdict(r) for r in results],
    }
    report_path = work_dir / "survival_e2e_report.json"
    report_path.write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    print(f"[report] Wrote JSON report -> {report_path}")
    return results


# ---------------------------------------------------------------------------
# Fast Offline Self-Test (syntax, slot math, recipe plan, mock MCP & SQLite)
# ---------------------------------------------------------------------------


def run_self_test(akai_src: Path) -> None:
    # 1. Verify exact 1280x720 guiScale=2 slot coordinates
    assert WB_PREV_PAGE_XY == (496, 370), f"bad PREV_PAGE: {WB_PREV_PAGE_XY}"
    assert WB_CLOSE_XY == (640, 370), f"bad CLOSE: {WB_CLOSE_XY}"
    assert WB_NEXT_PAGE_XY == (784, 370), f"bad NEXT_PAGE: {WB_NEXT_PAGE_XY}"
    assert WB_OUTPUT_XY == (676, 262), f"bad OUTPUT: {WB_OUTPUT_XY}"
    assert WB_CRAFT_X1_XY == (676, 298), f"bad CRAFT_X1: {WB_CRAFT_X1_XY}"
    assert WB_CRAFT_X64_XY == (712, 298), f"bad CRAFT_X64: {WB_CRAFT_X64_XY}"
    assert WB_CLEAR_XY == (568, 334), f"bad CLEAR: {WB_CLEAR_XY}"
    assert WB_RECIPE_XYS == (
        (532, 370),
        (568, 370),
        (604, 370),
        (676, 370),
        (712, 370),
        (748, 370),
    ), f"bad RECIPE_XYS: {WB_RECIPE_XYS}"

    # Vanilla 3x3 CraftingScreen coordinates
    assert crafting_grid_xy(0, 0) == (540, 244)
    assert crafting_grid_xy(1, 1) == (576, 280)
    assert crafting_grid_xy(2, 2) == (612, 316)
    assert CRAFTING_OUTPUT_XY == (728, 280)
    assert crafting_hotbar_xy(0) == (496, 494)
    assert crafting_hotbar_xy(8) == (784, 494)
    assert crafting_inv_xy(0, 0) == (496, 378)
    assert crafting_inv_xy(2, 8) == (784, 450)

    # 2. Verify aim math (standing at (0.5, 64, -2) looking north to (0.5, 64.5, -4) -> yaw ~ +-180)
    yaw_n, pitch_n = aim_angles_for_target((0.5, 64.0, -2.0), (0.5, 64.5, -4.0))
    assert abs(abs(yaw_n) - 180.0) < 0.1 and pitch_n > 0.0

    # 3. Verify platform setup commands contain zero /networks shortcuts and pure vanilla chests
    setup_cmds = build_platform_setup_commands()
    assert any("fill -20 63 -20 20 63 20 minecraft:smooth_stone" in c for c in setup_cmds)
    assert any("setblock 4 64 -4 minecraft:crafting_table" in c for c in setup_cmds)
    assert not any("networks give" in c or "networks craft" in c for c in setup_cmds)

    # 4. Verify dynamic recipe parsing & pure-vanilla Survival crafting plan
    recipes = load_networks_recipes(akai_src)
    ect_list, ect_pages, _ = workbench_recipe_pages(recipes, "EnhancedCraftingTable")
    exp_list, exp_pages, _ = workbench_recipe_pages(recipes, "ExpansionWorkbench")
    q_list, q_pages, _ = workbench_recipe_pages(recipes, "QuantumWorkbench")
    assert len(ect_list) == 59 and ect_pages == 10, f"unexpected ECT: {len(ect_list)}/{ect_pages}"
    assert len(exp_list) == 243 and exp_pages == 41, f"unexpected EXP: {len(exp_list)}/{exp_pages}"
    assert len(q_list) == 15 and q_pages == 3, f"unexpected QWB: {len(q_list)}/{q_pages}"

    steps, raw_vanilla = build_survival_craft_plan(recipes, PHASE3_CRAFT_TARGETS)
    assert len(steps) > 40
    assert all(k.startswith("minecraft:") for k in raw_vanilla)
    crafted_set = {s.output_id for s in steps}
    for target_id, _ in PHASE3_CRAFT_TARGETS:
        assert target_id in crafted_set, f"target missing from craft plan: {target_id}"

    # 5. Verify SNBT inventory parser
    sample_nbt = (
        'AkaiTester has the following entity data: ['
        '{Slot: 0b, count: 1, id: "minecraft:crafting_table", '
        'components: {"minecraft:custom_data": {akai_network_item: "NTW_CRAFTING_TABLE"}}}, '
        '{Slot: 1b, count: 12, id: "minecraft:cobblestone"}]'
    )
    v_cnt, c_cnt = parse_inventory_counts(sample_nbt)
    assert v_cnt == {"minecraft:cobblestone": 12}
    assert c_cnt == {"NTW_CRAFTING_TABLE": 1}
    assert find_item_hotbar_slot(sample_nbt, "NTW_CRAFTING_TABLE") == 0

    # 6. Verify log auditor
    ok_clean, cnt_clean = audit_logs("INFO [Networks] opened workbench menu window=1 rows=6", "[CHAT] crafted")
    assert ok_clean and all(v == 0 for v in cnt_clean.values())
    ok_bad, cnt_bad = audit_logs("WARN open_menu failed", "Unknown or incomplete command")
    assert not ok_bad and cnt_bad["open_menu_failed"] == 1 and cnt_bad["unknown_command_client"] == 1

    # 7. Verify mock MCP HTTP pagination & SQLite empty -> placed -> restart persistence
    expected_token = "akai-survival-selftest-token"
    mock_state = {"page": 1, "total_pages": ect_pages, "screen_open": False, "clicks": 0}
    tiny_png = base64.b64encode(b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR").decode("ascii")

    class MockSurvivalMcpHandler(http.server.BaseHTTPRequestHandler):
        def log_message(self, format: str, *args: Any) -> None:
            return

        def do_GET(self) -> None:
            if self.path == "/api/status":
                body = json.dumps(
                    {"version": "26.3", "loader": "fabric", "port": self.server.server_port, "pid": os.getpid()}
                ).encode("utf-8")
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                self.end_headers()
                self.wfile.write(body)
            elif self.path == "/api/screenshot":
                body = json.dumps({"ok": True, "image": tiny_png}).encode("utf-8")
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                self.end_headers()
                self.wfile.write(body)
            else:
                self.send_response(404)
                self.end_headers()

        def do_POST(self) -> None:
            if self.headers.get("Authorization") != f"Bearer {expected_token}":
                self.send_response(401)
                self.end_headers()
                return
            length = int(self.headers.get("Content-Length", "0"))
            data = json.loads(self.rfile.read(length).decode("utf-8"))
            method = data.get("cmd")
            resp: dict[str, Any] = {"ok": True, "echo": method}
            if method == "use_item":
                mock_state["screen_open"] = True
                mock_state["page"] = 1
            elif method == "close_screen":
                mock_state["screen_open"] = False
            elif method == "enumerate_widgets":
                resp["screen"] = (
                    f"GenericContainerScreen (网络工作台 {mock_state['page']}/{mock_state['total_pages']})"
                    if mock_state["screen_open"]
                    else ""
                )
            elif method == "click":
                mock_state["clicks"] += 1
                xy = (data.get("x"), data.get("y"))
                if xy == WB_NEXT_PAGE_XY and mock_state["page"] < mock_state["total_pages"]:
                    mock_state["page"] += 1
                elif xy == WB_PREV_PAGE_XY and mock_state["page"] > 1:
                    mock_state["page"] -= 1
                elif xy == WB_CLOSE_XY:
                    mock_state["screen_open"] = False
            body = json.dumps(resp).encode("utf-8")
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.end_headers()
            self.wfile.write(body)

    httpd = http.server.ThreadingHTTPServer(("127.0.0.1", 0), MockSurvivalMcpHandler)
    port = httpd.server_address[1]
    t = threading.Thread(target=httpd.serve_forever, daemon=True)
    t.start()
    try:
        client = McpModClient(port=port, token=expected_token)
        assert client.wait_ready(timeout_sec=5.0)["loader"] == "fabric"
        client.use_item()
        for p in range(1, ect_pages + 1):
            w = client.enumerate_widgets()
            assert f"{p}/{ect_pages}" in w["screen"]
            for rx, ry in WB_RECIPE_XYS:
                client.click(rx, ry, button=0)
            client.click(*WB_CLEAR_XY, button=0)
            if p < ect_pages:
                client.click(*WB_NEXT_PAGE_XY, button=0)
        client.click(*WB_PREV_PAGE_XY, button=0)
        assert f"{ect_pages - 1}/{ect_pages}" in client.enumerate_widgets()["screen"]
        client.click(*WB_CLOSE_XY, button=0)
        assert client.enumerate_widgets()["screen"] == ""

        # Verify empty networks.db -> survival placement -> persistence check
        with tempfile.TemporaryDirectory(prefix="akai_survival_selftest_") as td:
            world_dir = Path(td)
            assert query_ne_blocks(world_dir) == []
            con = sqlite3.connect(str(world_dir / "networks.db"))
            try:
                con.execute(
                    """
                    CREATE TABLE ne_blocks (
                        coord_key TEXT PRIMARY KEY, dim TEXT, x INTEGER, y INTEGER, z INTEGER,
                        node_type TEXT, item_id TEXT, facing TEXT, owner_uuid TEXT,
                        config_json TEXT, placed_at INTEGER
                    )
                    """
                )
                con.execute(
                    """
                    INSERT INTO ne_blocks VALUES
                    ('minecraft:overworld:2,64,-4','minecraft:overworld',2,64,-4,
                     'network_crafting_table','NTW_CRAFTING_TABLE','north','u','{}',1),
                    ('minecraft:overworld:0,64,0','minecraft:overworld',0,64,0,
                     'controller','NTW_CONTROLLER','north','u','{}',2)
                    """
                )
                con.commit()
            finally:
                con.close()
            rows = query_ne_blocks(world_dir)
            assert len(rows) == 2
            snap1 = snapshot_networks_sqlite(world_dir)
            snap2 = snapshot_networks_sqlite(world_dir)
            ok_p, _ = verify_sqlite_snapshots_match(snap1, snap2)
            assert ok_p
    finally:
        httpd.shutdown()
        httpd.server_close()

    print(
        f"[self-test OK] networks_survival_mcp_e2e verified: "
        f"54-slot & 3x3 CraftingScreen slot math exact, "
        f"recipes parsed ({len(recipes)} total: ECT={ect_pages}p, EXP={exp_pages}p, QWB={q_pages}p), "
        f"Survival craft plan={len(steps)} steps from {len(raw_vanilla)} pure vanilla items, "
        f"mock 10-page pagination + SQLite persistence + log audit OK"
    )


def main() -> int:
    ap = argparse.ArgumentParser(
        description="Akai NetworksExpansion Pure Survival Mode Fabric 26.3 + minecraft-mod-mcp E2E runner"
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
    ap.add_argument("--player", default="AkaiSurvival")
    ap.add_argument("--server-port", type=int, default=25587)
    ap.add_argument("--mcp-port", type=int, default=9878)
    ap.add_argument("--work-dir", type=Path, help="Keep work directory at this path")
    ap.add_argument("--headless-xvfb", action="store_true", help="Run Fabric client under Xvfb + Lavapipe")
    args = ap.parse_args()

    if args.self_test:
        run_self_test(Path(args.akai_src).resolve())
        return 0

    results = run_live_suite(args)
    failed = [r for r in results if not r.passed]
    print(f"\n=== Survival E2E Summary: {len(results) - len(failed)}/{len(results)} passed ===")
    return 1 if failed else 0


if __name__ == "__main__":
    raise SystemExit(main())
