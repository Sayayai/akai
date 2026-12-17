#!/usr/bin/env python3
"""
Akai NetworksExpansion Void Test Map & Companion SQLite Seeder.

Builds a deterministic MC 26.3 void-world test island ("Akai NetworksExpansion Lab")
by reusing `build_test_map.py` NBT/Litematica/TestZone helpers, with seven clearly
laid-out NetworksExpansion testing zones:

  - Zone 1 (  0, 64,   0): Spawn & Command Hub (/akai status, /networks guide, status/list/inspect/storage)
  - Zone 2 (-14, 64,  -4): Power & Storage Test Bay (Controller, Bridges, Quantum Storage, Expansion Drawer,
                           CellNet Drive/Monitor, Power Node/Outlet/Display, Grid & Crafting Grid)
  - Zone 3 (  8, 64,   0): Line-Transfer 32-Block Test Corridor (x=8..40 with 8m markers, chests, barrels, hoppers)
  - Zone 4 (-14, 64,  12): Crafting & Assembly Bay (Encoder, Auto-Crafter, Assembly Drive/Monitor/Workshop, recipe chests)
  - Zone 5 (  8, 64,  14): Wireless Link Towers (Tower A Transmitter at x=9 <-> Tower B Receiver at x=29, y=75)
  - Zone 6 (  0, 64, -14): Supply & Probe Depot (bulk stocked chests & NBT test items)
  - Zone 7 ( 18, 64, -14): Survival Crafting & Workbench Arena (Vanilla Crafting Table for Shift+RightClick
                           EnhancedCraftingTable, NTW_EXPANSION_WORKBENCH, NTW_QUANTUM_WORKBENCH,
                           NTW_EXPANSION_STORAGE_UNIT_UPGRADE_TABLE, & raw vanilla ingredient chest)

Also optionally pre-seeds companion SQLite databases (`world/data.db` matching Akai's
v1 STRICT schema + `world/networks.db` with pre-populated blocks, quantum storage,
drawers, CellNet cells, wireless links, and power grid state) so players or automated
`minecraft-mod-mcp` tests can immediately exercise every NetworksExpansion feature on join.

Usage:
  python3 scripts/e2e/build_networks_test_map.py --out /tmp/networks_test_world
  python3 scripts/e2e/build_networks_test_map.py --out-dir /tmp/networks_test_world --no-seed-db
  python3 scripts/e2e/build_networks_test_map.py --list-zones
  python3 scripts/e2e/build_networks_test_map.py --self-test
"""

from __future__ import annotations

import argparse
import gzip
import io
import json
import sqlite3
import sys
import tempfile
import time
import uuid
from pathlib import Path
from typing import Any, Callable

SCRIPT_DIR = Path(__file__).resolve().parent
if str(SCRIPT_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPT_DIR))

import build_test_map  # noqa: E402
from build_test_map import (  # noqa: E402
    LITEMATIC_SUBVERSION,
    LITEMATIC_VERSION,
    MC_DATA_VERSION,
    MC_VERSION,
    TAG_COMPOUND,
    TAG_END,
    VOID_WORLD_GENERATOR_SETTINGS,
    VOID_WORLD_LEVEL_TYPE,
    TestZone,
    decode_nbt_root,
    encode_nbt_root,
    nbt_byte,
    nbt_compound,
    nbt_int,
    nbt_list,
    nbt_long,
    nbt_long_array,
    nbt_string,
    pack_litematica_bit_array,
    syncmatica_file_hash,
    unpack_litematica_bit_array,
)

LAB_MAP_NAME = "Akai NetworksExpansion Lab (Void)"
LINE_CORRIDOR_LENGTH = 32
DEFAULT_TEST_PLAYER = "AkaiTester"

# Canonical NetworksExpansion test item kit (matches `/networks give <ITEM_ID> <COUNT>`)
NETWORKS_GIVE_KIT: list[tuple[str, int]] = [
    ("NTW_CONTROLLER", 1),
    ("NTW_BRIDGE", 16),
    ("NTW_QUANTUM_STORAGE_1", 2),
    ("NTW_GRID_NEW_STYLE", 1),
    ("NTW_CRAFTING_GRID_NEW_STYLE", 1),
    ("NTW_EXPANSION_DRAWER_1", 1),
    ("NTW_PROBE", 1),
    ("NTW_REMOTE_4", 1),
    ("NTW_LINE_TRANSFER", 1),
]


def offline_player_uuid(player_name: str) -> str:
    """Computes Minecraft's canonical offline-mode UUIDv3 (`OfflinePlayer:<name>`)."""
    import hashlib

    raw = bytearray(hashlib.md5(f"OfflinePlayer:{player_name}".encode("utf-8")).digest())
    raw[6] = (raw[6] & 0x0F) | 0x30
    raw[8] = (raw[8] & 0x3F) | 0x80
    return str(uuid.UUID(bytes=bytes(raw)))


def _sign_cmd(
    x: int,
    y: int,
    z: int,
    lines: tuple[str, str, str, str],
    rotation: int = 0,
    wood: str = "oak",
) -> str:
    """Formats an MC 26.3 standing sign setblock command with clean front_text."""
    msgs = ",".join(json.dumps(line, ensure_ascii=False) for line in lines)
    return (
        f"setblock {x} {y} {z} minecraft:{wood}_sign[rotation={rotation}]"
        f"{{front_text:{{messages:[{msgs}]}}}} replace"
    )


# ---------------------------------------------------------------------------
# NetworksExpansion Starter Pod Schematic (5x4x5 real .litematic)
# ---------------------------------------------------------------------------


def build_networks_pod_voxels() -> tuple[tuple[int, int, int], list[dict[str, Any]], list[int]]:
    """
    Builds a 5x4x5 NetworksExpansion Starter Pod schematic:
      - y=0: polished_deepslate base with cyan_concrete center
      - y=1: Controller anchor (lodestone at 2,1,2), Bridge arms (light_blue_stained_glass),
             Quantum Storage chest (2,1,1) & Drawer barrel (2,1,3)
      - y=2: Sea lantern status beacon at (2,2,2) + glass frame
      - y=3: Polished deepslate cap
    """
    sx, sy, sz = 5, 4, 5
    palette = [
        {"Name": "minecraft:air"},
        {"Name": "minecraft:polished_deepslate"},
        {"Name": "minecraft:cyan_concrete"},
        {"Name": "minecraft:lodestone"},
        {"Name": "minecraft:light_blue_stained_glass"},
        {"Name": "minecraft:sea_lantern"},
        {
            "Name": "minecraft:chest",
            "Properties": {"facing": "south", "type": "single", "waterlogged": "false"},
        },
        {"Name": "minecraft:barrel", "Properties": {"facing": "up", "open": "false"}},
    ]
    indices = [0] * (sx * sy * sz)

    def set_block(x: int, y: int, z: int, pal_idx: int) -> None:
        indices[(y * sz + z) * sx + x] = pal_idx

    # Floor (y = 0)
    for x in range(sx):
        for z in range(sz):
            inner = 1 <= x <= 3 and 1 <= z <= 3
            set_block(x, 0, z, 2 if inner else 1)

    # Core network pod (y = 1)
    set_block(2, 1, 2, 3)  # Controller anchor
    set_block(1, 1, 2, 4)  # West bridge
    set_block(3, 1, 2, 4)  # East bridge
    set_block(2, 1, 1, 6)  # Quantum storage chest
    set_block(2, 1, 3, 7)  # Drawer barrel

    # Beacon + corner pillars (y = 2)
    set_block(2, 2, 2, 5)
    for cx in (0, 4):
        for cz in (0, 4):
            set_block(cx, 1, cz, 1)
            set_block(cx, 2, cz, 4)
            set_block(cx, 3, cz, 1)

    # Roof cap (y = 3)
    for x in range(1, 4):
        for z in range(1, 4):
            set_block(x, 3, z, 4 if (x == 2 and z == 2) else 1)

    return (sx, sy, sz), palette, indices


def generate_networks_litematic(
    out_path: Path,
    name: str = "Akai NetworksExpansion Starter Pod",
    author: str = "AkaiNetworksE2E",
    timestamp_ms: int | None = None,
) -> dict[str, Any]:
    (sx, sy, sz), palette, indices = build_networks_pod_voxels()
    total_blocks = sum(1 for idx in indices if idx != 0)
    total_volume = sx * sy * sz
    now_ms = int(time.time() * 1000) if timestamp_ms is None else timestamp_ms
    packed_longs = pack_litematica_bit_array(indices, len(palette))

    chest_te = nbt_compound(
        {
            "id": nbt_string("minecraft:chest"),
            "x": nbt_int(2),
            "y": nbt_int(1),
            "z": nbt_int(1),
            "Items": nbt_list(
                TAG_COMPOUND,
                [
                    nbt_compound(
                        {
                            "Slot": nbt_byte(0),
                            "id": nbt_string("minecraft:diamond"),
                            "count": nbt_int(64),
                        }
                    ),
                    nbt_compound(
                        {
                            "Slot": nbt_byte(1),
                            "id": nbt_string("minecraft:iron_ingot"),
                            "count": nbt_int(64),
                        }
                    ),
                    nbt_compound(
                        {
                            "Slot": nbt_byte(2),
                            "id": nbt_string("minecraft:redstone"),
                            "count": nbt_int(64),
                        }
                    ),
                ],
            ),
        }
    )

    region = nbt_compound(
        {
            "Position": nbt_compound({"x": nbt_int(0), "y": nbt_int(0), "z": nbt_int(0)}),
            "Size": nbt_compound({"x": nbt_int(sx), "y": nbt_int(sy), "z": nbt_int(sz)}),
            "BlockStatePalette": nbt_list(
                TAG_COMPOUND,
                [build_test_map._palette_entry_to_nbt(p) for p in palette],
            ),
            "BlockStates": nbt_long_array(packed_longs),
            "TileEntities": nbt_list(TAG_COMPOUND, [chest_te]),
            "Entities": nbt_list(TAG_END, []),
            "PendingBlockTicks": nbt_list(TAG_END, []),
            "PendingFluidTicks": nbt_list(TAG_END, []),
        }
    )

    metadata = nbt_compound(
        {
            "Name": nbt_string(name),
            "Author": nbt_string(author),
            "Description": nbt_string(
                "Akai NetworksExpansion 5x4x5 starter network pod schematic for E2E verification."
            ),
            "RegionCount": nbt_int(1),
            "EnclosingSize": nbt_compound(
                {"x": nbt_int(sx), "y": nbt_int(sy), "z": nbt_int(sz)}
            ),
            "TotalBlocks": nbt_int(total_blocks),
            "TotalVolume": nbt_int(total_volume),
            "TimeCreated": nbt_long(now_ms),
            "TimeModified": nbt_long(now_ms),
        }
    )

    root = nbt_compound(
        {
            "Version": nbt_int(LITEMATIC_VERSION),
            "SubVersion": nbt_int(LITEMATIC_SUBVERSION),
            "MinecraftDataVersion": nbt_int(MC_DATA_VERSION),
            "Metadata": metadata,
            "Regions": nbt_compound({"NetworksStarterPod": region}),
        }
    )

    raw_nbt = encode_nbt_root(root, "")
    buf = io.BytesIO()
    with gzip.GzipFile(filename="", mode="wb", fileobj=buf, mtime=0) as gz:
        gz.write(raw_nbt)
    gz_bytes = buf.getvalue()

    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_bytes(gz_bytes)

    return {
        "file_path": str(out_path),
        "file_name": out_path.name,
        "name": name,
        "mc_version": MC_VERSION,
        "data_version": MC_DATA_VERSION,
        "litematic_version": LITEMATIC_VERSION,
        "size_bytes": len(gz_bytes),
        "enclosing_size": [sx, sy, sz],
        "total_blocks": total_blocks,
        "total_volume": total_volume,
        "syncmatica_hash": syncmatica_file_hash(gz_bytes),
    }


# ---------------------------------------------------------------------------
# Declarative NetworksExpansion Lab Zone Registry
# ---------------------------------------------------------------------------

NETWORKS_ZONE_REGISTRY: list[TestZone] = []


def register_networks_zone(
    zone_id: str,
    label: str,
    origin: list[int],
    tests: list[str],
    metadata: dict[str, Any] | None = None,
    kit_commands: Callable[[str], list[str]] | None = None,
) -> Callable[[Callable[[], list[str]]], Callable[[], list[str]]]:
    def _decorator(fn: Callable[[], list[str]]) -> Callable[[], list[str]]:
        NETWORKS_ZONE_REGISTRY.append(
            TestZone(
                zone_id=zone_id,
                label=label,
                origin=origin,
                tests=tests,
                build_commands=fn,
                metadata=metadata or {},
                kit_commands=kit_commands,
            )
        )
        return fn

    return _decorator


def build_base_lab_commands() -> list[str]:
    """Deterministic MC 26.3 void-world gamerules, chunk forceload, and main lab platform."""
    return [
        # 1. Deterministic MC 26.3 rules + force-load full NetworksExpansion Lab footprint
        "gamerule advance_time false",
        "gamerule advance_weather false",
        "gamerule spawn_mobs false",
        "gamerule keep_inventory true",
        "time set 6000",
        "weather clear",
        "setworldspawn 0 64 0",
        "forceload add -32 -32 48 32",
        # 2. Clear air volume (y=64..82) & lay base smooth_stone platform (-24..44, y=63, -24..28)
        "fill -24 64 -24 44 82 28 minecraft:air",
        "fill -24 63 -24 44 63 28 minecraft:smooth_stone",
        # Quartz perimeter border
        "fill -24 63 -24 44 63 -24 minecraft:quartz_block",
        "fill -24 63 28 44 63 28 minecraft:quartz_block",
        "fill -24 63 -24 -24 63 28 minecraft:quartz_block",
        "fill 44 63 -24 44 63 28 minecraft:quartz_block",
        # Light-gray glass safety parapet so players/items never fall into void
        "fill -24 64 -24 44 64 -24 minecraft:light_gray_stained_glass",
        "fill -24 64 28 44 64 28 minecraft:light_gray_stained_glass",
        "fill -24 64 -24 -24 64 28 minecraft:light_gray_stained_glass",
        "fill 44 64 -24 44 64 28 minecraft:light_gray_stained_glass",
        # Embedded sea lantern lighting grid across the lab
        "setblock 0 63 -8 minecraft:sea_lantern",
        "setblock 0 63 8 minecraft:sea_lantern",
        "setblock -14 63 -10 minecraft:sea_lantern",
        "setblock -14 63 4 minecraft:sea_lantern",
        "setblock -14 63 18 minecraft:sea_lantern",
        "setblock 16 63 -8 minecraft:sea_lantern",
        "setblock 32 63 -8 minecraft:sea_lantern",
        "setblock 18 63 15 minecraft:sea_lantern",
        "setblock 38 63 15 minecraft:sea_lantern",
    ]


def _hub_kit(player_name: str) -> list[str]:
    cmds = [f"networks give {item_id} {count}" for item_id, count in NETWORKS_GIVE_KIT]
    cmds.extend(
        [
            f"give {player_name} minecraft:diamond 64",
            f"give {player_name} minecraft:iron_ingot 64",
            f"give {player_name} minecraft:redstone 64",
            f"give {player_name} minecraft:chest 8",
        ]
    )
    return cmds


@register_networks_zone(
    zone_id="spawn_command_hub",
    label="Zone 1 — Spawn & Command Hub",
    origin=[0, 64, 0],
    metadata={
        "starter_chest": [2, 64, -2],
        "shulker_crate": [-2, 64, -2],
        "guide_sign": [0, 64, -3],
    },
    tests=[
        "akai_status_networks_on",
        "networks_guide_gui_54",
        "networks_give_kit",
        "networks_status_inspect_list_storage",
        "akai_reload",
    ],
    kit_commands=_hub_kit,
)
def _zone_spawn_command_hub() -> list[str]:
    return [
        "fill -3 63 -3 3 63 3 minecraft:white_concrete",
        "setblock 0 63 0 minecraft:gold_block",
        _sign_cmd(
            0,
            64,
            -3,
            (
                "Akai NetworksLab",
                "/akai status",
                "/networks guide",
                "/networks status",
            ),
            rotation=0,
        ),
        _sign_cmd(
            3,
            64,
            0,
            (
                "East -> 32m Line",
                "West -> Storage",
                "South -> Wireless",
                "North -> Depot",
            ),
            rotation=12,
        ),
        # Starter supply chest stocked with vanilla test materials
        (
            'setblock 2 64 -2 minecraft:chest[facing=south]{Items:['
            '{Slot:0b,id:"minecraft:diamond",count:64},'
            '{Slot:1b,id:"minecraft:emerald",count:64},'
            '{Slot:2b,id:"minecraft:iron_ingot",count:64},'
            '{Slot:3b,id:"minecraft:gold_ingot",count:64},'
            '{Slot:4b,id:"minecraft:redstone",count:64},'
            '{Slot:5b,id:"minecraft:oak_log",count:64},'
            '{Slot:6b,id:"minecraft:cobblestone",count:64},'
            '{Slot:7b,id:"minecraft:hopper",count:16},'
            '{Slot:8b,id:"minecraft:chest",count:16}'
            "]} replace"
        ),
        # Shulker test crate for nested container & transfer tests
        (
            'setblock -2 64 -2 minecraft:barrel[facing=south]{Items:['
            '{Slot:0b,id:"minecraft:cyan_shulker_box",count:1,components:{"minecraft:container":['
            '{slot:0,item:{id:"minecraft:diamond_block",count:16}},'
            '{slot:1,item:{id:"minecraft:netherite_ingot",count:8}}'
            "]}},"
            '{Slot:1b,id:"minecraft:book",count:32},'
            '{Slot:2b,id:"minecraft:paper",count:64}'
            "]} replace"
        ),
    ]


@register_networks_zone(
    zone_id="power_storage_bay",
    label="Zone 2 — Power & Storage Test Bay",
    origin=[-14, 64, -4],
    metadata={
        "controller_pad": [-14, 64, -4],
        "bridge_spine": [[-13, 64, -4], [-12, 64, -4], [-11, 64, -4], [-10, 64, -4]],
        "quantum_storage_pads": [[-12, 64, -6], [-10, 64, -6]],
        "drawer_pad": [-12, 64, -2],
        "cell_drive_pad": [-14, 64, 0],
        "power_node_pad": [-16, 64, -4],
        "grid_pad": [-10, 64, -2],
        "input_chest": [-16, 64, -2],
        "output_chest": [-16, 64, -6],
    },
    tests=[
        "controller_topology",
        "quantum_storage_io",
        "expansion_drawer_io",
        "cellnet_drive_persistence",
        "power_node_display",
        "grid_and_crafting_grid",
    ],
)
def _zone_power_storage_bay() -> list[str]:
    return [
        # Cyan/blue concrete pad for Power & Storage Bay (-19..-8, y=63, -8..2)
        "fill -19 63 -8 -8 63 2 minecraft:cyan_concrete",
        "fill -18 63 -7 -9 63 1 minecraft:light_blue_concrete",
        # Colored floor markers for each functional sub-bay
        "setblock -14 63 -4 minecraft:gold_block",       # Controller pad
        "fill -13 63 -4 -10 63 -4 minecraft:blue_concrete",  # Bridge spine
        "setblock -12 63 -6 minecraft:diamond_block",    # Quantum Storage #1 pad
        "setblock -10 63 -6 minecraft:diamond_block",    # Quantum Storage #2 pad
        "setblock -12 63 -2 minecraft:emerald_block",    # Expansion Drawer pad
        "setblock -14 63 0 minecraft:amethyst_block",    # CellNet Drive / Monitor pad
        "setblock -16 63 -4 minecraft:redstone_block",   # Power Node / Outlet pad
        "setblock -10 63 -2 minecraft:lapis_block",      # Grid & Crafting Grid pad
        # Zone signs
        _sign_cmd(
            -14,
            64,
            -7,
            ("Zone 2: Power", "& Storage Bay", "Controller+Grid", "Quantum/Drawer"),
            rotation=0,
        ),
        _sign_cmd(
            -16,
            64,
            0,
            ("CellNet Drive", "EnderDrive Bay", "SQLite Persist", "/networks list"),
            rotation=0,
        ),
        # Input chest stocked with items to import into Quantum/Drawer/Cell storage
        (
            'setblock -16 64 -2 minecraft:chest[facing=east]{Items:['
            '{Slot:0b,id:"minecraft:diamond",count:64},'
            '{Slot:1b,id:"minecraft:iron_ingot",count:64},'
            '{Slot:2b,id:"minecraft:gold_ingot",count:64},'
            '{Slot:3b,id:"minecraft:emerald",count:64},'
            '{Slot:4b,id:"minecraft:redstone",count:64},'
            '{Slot:5b,id:"minecraft:coal",count:64},'
            '{Slot:6b,id:"minecraft:quartz",count:64},'
            '{Slot:7b,id:"minecraft:lapis_lazuli",count:64}'
            "]} replace"
        ),
        # Output chest ready for export/pusher verification
        "setblock -16 64 -6 minecraft:chest[facing=east]{Items:[]} replace",
    ]


@register_networks_zone(
    zone_id="line_transfer_corridor",
    label="Zone 3 — Line-Transfer 32-Block Test Corridor",
    origin=[8, 64, 0],
    metadata={
        "corridor_start": [8, 64, 0],
        "corridor_end": [40, 64, 0],
        "corridor_length": LINE_CORRIDOR_LENGTH,
        "source_chest": [8, 64, 1],
        "midpoint_barrels": [[16, 64, 1], [24, 64, 1], [32, 64, 1]],
        "destination_chest": [40, 64, 1],
    },
    tests=[
        "line_transfer_32_block_reach",
        "line_transfer_pusher_grabber",
        "line_transfer_vanilla_io",
        "line_power_outlet",
    ],
)
def _zone_line_transfer_corridor() -> list[str]:
    cmds = [
        # 32-block corridor floor (x=8..40, z=-2..2, y=63)
        "fill 8 63 -2 40 63 2 minecraft:gray_concrete",
        "fill 8 63 0 40 63 0 minecraft:yellow_concrete",
        # Distance markers every 8 blocks (0m, 8m, 16m, 24m, 32m)
        "setblock 8 63 -1 minecraft:lime_concrete",
        "setblock 16 63 -1 minecraft:sea_lantern",
        "setblock 24 63 -1 minecraft:sea_lantern",
        "setblock 32 63 -1 minecraft:sea_lantern",
        "setblock 40 63 -1 minecraft:red_concrete",
        # Corridor signage
        _sign_cmd(
            8,
            64,
            -2,
            ("Zone 3: Line", "32-Block Track", "0m Start -> +X", "NTW_LINE_XFER"),
            rotation=0,
        ),
        _sign_cmd(
            24,
            64,
            -2,
            ("Midpoint 16m", "Barrels @ +Z", "8m / 16m / 24m", "Line Transfer"),
            rotation=0,
        ),
        _sign_cmd(
            40,
            64,
            -2,
            ("32m End Stop", "Dest Chest", "Line Limit OK", "Check Inventory"),
            rotation=0,
        ),
        # Source chest at 0m (x=8, z=1) stocked with transfer payload
        (
            'setblock 8 64 1 minecraft:chest[facing=north]{Items:['
            '{Slot:0b,id:"minecraft:cobblestone",count:64},'
            '{Slot:1b,id:"minecraft:iron_ingot",count:64},'
            '{Slot:2b,id:"minecraft:copper_ingot",count:64},'
            '{Slot:3b,id:"minecraft:redstone",count:64},'
            '{Slot:4b,id:"minecraft:diamond",count:32}'
            "]} replace"
        ),
        # Intermediate barrels at 8m, 16m, 24m along the 32-block line
        (
            'setblock 16 64 1 minecraft:barrel[facing=north]{Items:['
            '{Slot:0b,id:"minecraft:stone",count:64}'
            "]} replace"
        ),
        (
            'setblock 24 64 1 minecraft:barrel[facing=north]{Items:['
            '{Slot:0b,id:"minecraft:deepslate",count:64}'
            "]} replace"
        ),
        (
            'setblock 32 64 1 minecraft:barrel[facing=north]{Items:['
            '{Slot:0b,id:"minecraft:glass",count:64}'
            "]} replace"
        ),
        # Destination chest at 32m (x=40, z=1) + side hopper
        "setblock 40 64 1 minecraft:chest[facing=north]{Items:[]} replace",
        "setblock 40 64 2 minecraft:hopper[facing=north] replace",
    ]
    return cmds


@register_networks_zone(
    zone_id="crafting_assembly_bay",
    label="Zone 4 — Crafting & Assembly Bay",
    origin=[-14, 64, 12],
    metadata={
        "encoder_pad": [-14, 64, 12],
        "crafter_pad": [-12, 64, 12],
        "assembly_drive_pad": [-10, 64, 12],
        "assembly_workshop_pad": [-8, 64, 12],
        "recipe_chests": [[-14, 64, 15], [-12, 64, 15], [-10, 64, 15]],
    },
    tests=[
        "crafting_grid_recipe",
        "encoder_blueprint",
        "auto_crafter_execution",
        "assembly_workshop_automation",
    ],
)
def _zone_crafting_assembly_bay() -> list[str]:
    return [
        # Orange terracotta bay (-18..-6, y=63, 9..17)
        "fill -18 63 9 -6 63 17 minecraft:orange_terracotta",
        "fill -17 63 10 -7 63 16 minecraft:smooth_sandstone",
        # Machine anchor pads
        "setblock -14 63 12 minecraft:orange_concrete",  # Encoder
        "setblock -12 63 12 minecraft:orange_concrete",  # Auto-Crafter
        "setblock -10 63 12 minecraft:lime_concrete",    # Assembly Drive
        "setblock -8 63 12 minecraft:lime_concrete",     # Assembly Workshop
        # Vanilla workstations alongside automated pads
        "setblock -16 64 12 minecraft:crafting_table replace",
        "setblock -16 64 14 minecraft:furnace[facing=east] replace",
        # Signs
        _sign_cmd(
            -14,
            64,
            10,
            ("Zone 4: Craft", "& Assembly Bay", "Encoder/Crafter", "Workshop Bench"),
            rotation=0,
        ),
        # 3 stocked recipe ingredient chests
        (
            'setblock -14 64 15 minecraft:chest[facing=north]{Items:['
            '{Slot:0b,id:"minecraft:oak_planks",count:64},'
            '{Slot:1b,id:"minecraft:stick",count:64},'
            '{Slot:2b,id:"minecraft:cobblestone",count:64},'
            '{Slot:3b,id:"minecraft:iron_ingot",count:64}'
            "]} replace"
        ),
        (
            'setblock -12 64 15 minecraft:chest[facing=north]{Items:['
            '{Slot:0b,id:"minecraft:redstone",count:64},'
            '{Slot:1b,id:"minecraft:quartz",count:64},'
            '{Slot:2b,id:"minecraft:smooth_stone",count:64},'
            '{Slot:3b,id:"minecraft:redstone_torch",count:32}'
            "]} replace"
        ),
        (
            'setblock -10 64 15 minecraft:chest[facing=north]{Items:['
            '{Slot:0b,id:"minecraft:diamond",count:64},'
            '{Slot:1b,id:"minecraft:gold_ingot",count:64},'
            '{Slot:2b,id:"minecraft:obsidian",count:32},'
            '{Slot:3b,id:"minecraft:ender_pearl",count:16}'
            "]} replace"
        ),
    ]


@register_networks_zone(
    zone_id="wireless_link_towers",
    label="Zone 5 — Wireless Link Towers",
    origin=[8, 64, 14],
    metadata={
        "tower_a_base": [9, 64, 15],
        "tower_a_transmitter_pad": [9, 75, 15],
        "tower_b_base": [29, 64, 15],
        "tower_b_receiver_pad": [29, 75, 15],
        "tower_separation_blocks": 20,
    },
    tests=[
        "wireless_transmitter_receiver_link",
        "advanced_wireless_cross_tower",
        "wireless_remote_4_access",
    ],
)
def _zone_wireless_link_towers() -> list[str]:
    return [
        # Base pads for Tower A (x=7..11, z=13..17) and Tower B (x=27..31, z=13..17)
        "fill 7 63 13 11 63 17 minecraft:purple_concrete",
        "fill 27 63 13 31 63 17 minecraft:magenta_concrete",
        # Sightline walkway connecting Tower A & Tower B
        "fill 12 63 15 26 63 15 minecraft:light_gray_concrete",
        # Tower A (Transmitter, 3x3 quartz/obsidian pillar up to y=74)
        "fill 8 64 14 10 74 16 minecraft:quartz_pillar",
        "fill 9 65 15 9 73 15 minecraft:sea_lantern",
        "fill 8 74 14 10 74 16 minecraft:purple_concrete",
        "setblock 9 74 15 minecraft:obsidian",
        "fill 9 64 13 9 74 13 minecraft:ladder[facing=north]",
        # Tower B (Receiver, 3x3 quartz/obsidian pillar up to y=74)
        "fill 28 64 14 30 74 16 minecraft:quartz_pillar",
        "fill 29 65 15 29 73 15 minecraft:sea_lantern",
        "fill 28 74 14 30 74 16 minecraft:magenta_concrete",
        "setblock 29 74 15 minecraft:obsidian",
        "fill 29 64 13 29 74 13 minecraft:ladder[facing=north]",
        # Signs
        _sign_cmd(
            7,
            64,
            13,
            ("Zone 5: Tower A", "Transmitter Pad", "Top: (9,75,15)", "-> Tower B 20m"),
            rotation=0,
        ),
        _sign_cmd(
            27,
            64,
            13,
            ("Zone 5: Tower B", "Receiver Pad", "Top: (29,75,15)", "NTW_REMOTE_4"),
            rotation=0,
        ),
        # Base & top chests at both towers
        (
            'setblock 7 64 15 minecraft:chest[facing=west]{Items:['
            '{Slot:0b,id:"minecraft:ender_pearl",count:16},'
            '{Slot:1b,id:"minecraft:amethyst_shard",count:64}'
            "]} replace"
        ),
        "setblock 31 64 15 minecraft:chest[facing=east]{Items:[]} replace",
        "setblock 8 75 15 minecraft:chest[facing=east]{Items:[]} replace",
        "setblock 30 75 15 minecraft:chest[facing=west]{Items:[]} replace",
    ]


@register_networks_zone(
    zone_id="supply_and_probe_depot",
    label="Zone 6 — Supply & Probe Depot",
    origin=[0, 64, -14],
    metadata={
        "ores_chest": [-4, 64, -14],
        "tech_chest": [-1, 64, -14],
        "blocks_chest": [2, 64, -14],
        "nbt_chest": [5, 64, -14],
    },
    tests=[
        "probe_inspect_tool",
        "item_differenter_nbt_filter",
        "bulk_supply_restock",
    ],
)
def _zone_supply_and_probe_depot() -> list[str]:
    return [
        "fill -6 63 -17 7 63 -11 minecraft:light_gray_concrete",
        "fill -5 63 -16 6 63 -12 minecraft:white_terracotta",
        _sign_cmd(
            0,
            64,
            -12,
            ("Zone 6: Supply", "& Probe Depot", "Ores/Tech/NBT", "NTW_PROBE Ready"),
            rotation=0,
        ),
        (
            'setblock -4 64 -14 minecraft:chest[facing=south]{Items:['
            '{Slot:0b,id:"minecraft:raw_iron",count:64},'
            '{Slot:1b,id:"minecraft:raw_gold",count:64},'
            '{Slot:2b,id:"minecraft:raw_copper",count:64},'
            '{Slot:3b,id:"minecraft:diamond",count:64},'
            '{Slot:4b,id:"minecraft:emerald",count:64},'
            '{Slot:5b,id:"minecraft:ancient_debris",count:16}'
            "]} replace"
        ),
        (
            'setblock -1 64 -14 minecraft:chest[facing=south]{Items:['
            '{Slot:0b,id:"minecraft:redstone_block",count:64},'
            '{Slot:1b,id:"minecraft:observer",count:32},'
            '{Slot:2b,id:"minecraft:comparator",count:32},'
            '{Slot:3b,id:"minecraft:repeater",count:32},'
            '{Slot:4b,id:"minecraft:hopper",count:32}'
            "]} replace"
        ),
        (
            'setblock 2 64 -14 minecraft:chest[facing=south]{Items:['
            '{Slot:0b,id:"minecraft:stone",count:64},'
            '{Slot:1b,id:"minecraft:oak_planks",count:64},'
            '{Slot:2b,id:"minecraft:glass",count:64},'
            '{Slot:3b,id:"minecraft:polished_deepslate",count:64}'
            "]} replace"
        ),
        (
            'setblock 5 64 -14 minecraft:chest[facing=south]{Items:['
            '{Slot:0b,id:"minecraft:enchanted_book",count:1,components:{"minecraft:stored_enchantments":{"minecraft:mending":1}}},'
            '{Slot:1b,id:"minecraft:enchanted_book",count:1,components:{"minecraft:stored_enchantments":{"minecraft:efficiency":5}}},'
            '{Slot:2b,id:"minecraft:diamond_pickaxe",count:1,components:{"minecraft:enchantments":{"minecraft:unbreaking":3}}}'
            "]} replace"
        ),
    ]



# Raw vanilla ingredients stocked in Zone 7 so a survival player can craft
# the entire starter network from scratch.
ZONE7_RAW_INGREDIENTS: list[tuple[str, int]] = [
    ("minecraft:cobblestone", 64),
    ("minecraft:emerald", 64),
    ("minecraft:glass", 64),
    ("minecraft:copper_ingot", 64),
    ("minecraft:nether_star", 16),
    ("minecraft:hopper", 32),
    ("minecraft:ender_chest", 16),
    ("minecraft:oak_planks", 64),
    ("minecraft:chest", 32),
    ("minecraft:comparator", 32),
    ("minecraft:piston", 32),
    ("minecraft:iron_ingot", 64),
]


@register_networks_zone(
    zone_id="survival_crafting_arena",
    label="Zone 7 — Survival Crafting & Workbench Arena",
    origin=[18, 64, -14],
    metadata={
        "vanilla_crafting_table": [15, 64, -14],
        "expansion_workbench": [17, 64, -14],
        "quantum_workbench": [19, 64, -14],
        "storage_upgrade_table": [21, 64, -14],
        "raw_ingredients_chest": [18, 64, -16],
        "warp_name": "zone7_craft",
        "workbenches": [
            {
                "item_id": "NTW_EXPANSION_WORKBENCH",
                "block": "minecraft:smithing_table",
                "pos": [17, 64, -14],
            },
            {
                "item_id": "NTW_QUANTUM_WORKBENCH",
                "block": "minecraft:enchanting_table",
                "pos": [19, 64, -14],
            },
            {
                "item_id": "NTW_EXPANSION_STORAGE_UNIT_UPGRADE_TABLE",
                "block": "minecraft:anvil",
                "pos": [21, 64, -14],
            },
        ],
        "raw_ingredients": [item_id for item_id, _ in ZONE7_RAW_INGREDIENTS],
    },
    tests=[
        "networks_craft_gui_54",
        "shift_right_click_crafting_table",
        "workbench_recipe_autofill_craft_1x",
        "expansion_workbench_gui",
        "quantum_workbench_gui",
        "storage_unit_upgrade_table_gui",
        "survival_starter_network_crafting",
    ],
)
def _zone_survival_crafting_arena() -> list[str]:
    chest_items = ",".join(
        f'{{Slot:{slot}b,id:"{item_id}",count:{count}}}'
        for slot, (item_id, count) in enumerate(ZONE7_RAW_INGREDIENTS)
    )
    return [
        # Deepslate & polished diorite arena pad (x=12..24, y=63, z=-18..-10)
        "fill 12 63 -18 24 63 -10 minecraft:deepslate_tiles",
        "fill 13 63 -17 23 63 -11 minecraft:polished_diorite",
        # Colored floor markers beneath each crafting station
        "setblock 15 63 -14 minecraft:oak_planks",     # Vanilla crafting table (Shift+RightClick EnhancedCraftingTable)
        "setblock 17 63 -14 minecraft:emerald_block",  # NTW_EXPANSION_WORKBENCH
        "setblock 19 63 -14 minecraft:diamond_block",  # NTW_QUANTUM_WORKBENCH
        "setblock 21 63 -14 minecraft:iron_block",     # NTW_EXPANSION_STORAGE_UNIT_UPGRADE_TABLE
        "setblock 18 63 -16 minecraft:gold_block",     # Pre-stocked raw vanilla ingredient chest
        # Placed workstations
        "setblock 15 64 -14 minecraft:crafting_table replace",
        "setblock 17 64 -14 minecraft:smithing_table replace",
        "setblock 19 64 -14 minecraft:enchanting_table replace",
        "setblock 21 64 -14 minecraft:anvil[facing=south] replace",
        # Pre-stocked raw vanilla ingredient chest (all 12 starter-network ingredients)
        f"setblock 18 64 -16 minecraft:chest[facing=south]{{Items:[{chest_items}]}} replace",
        # Arena signage
        _sign_cmd(
            18,
            64,
            -11,
            ("Zone 7: Survival", "Crafting Arena", "/networks craft", "Shift+RClick Bench"),
            rotation=0,
        ),
        _sign_cmd(
            15,
            64,
            -13,
            ("Enhanced Table", "Shift+RightClick", "54-Slot GUI", "AutoFill+Craft1x"),
            rotation=0,
        ),
    ]


NETWORKS_MAP_ZONES: dict[str, dict[str, Any]] = {
    z.zone_id: z.to_manifest_dict() for z in NETWORKS_ZONE_REGISTRY
}


def resolve_networks_zones(zone_ids: list[str] | None = None) -> list[TestZone]:
    if not zone_ids:
        return list(NETWORKS_ZONE_REGISTRY)
    by_id = {z.zone_id: z for z in NETWORKS_ZONE_REGISTRY}
    unknown = [zid for zid in zone_ids if zid not in by_id]
    if unknown:
        raise ValueError(
            f"Unknown NetworksExpansion zone(s): {unknown}. Available: {list(by_id.keys())}"
        )
    return [by_id[zid] for zid in zone_ids]


def build_networks_setup_commands(zones: list[str] | None = None) -> list[str]:
    cmds = build_base_lab_commands()
    for z in resolve_networks_zones(zones):
        cmds.extend(z.build_commands())
    return cmds


def build_networks_player_kit_commands(
    player_name: str, zones: list[str] | None = None
) -> list[str]:
    cmds = [
        f"tp {player_name} 0.5 64 0.5 0 0",
        f"clear {player_name}",
    ]
    for z in resolve_networks_zones(zones):
        if z.kit_commands is not None:
            cmds.extend(z.kit_commands(player_name))
    return cmds


# ---------------------------------------------------------------------------
# Companion SQLite Database Seeder (`world/data.db` + `world/networks.db`)
# ---------------------------------------------------------------------------


def seed_akai_data_db(
    db_path: Path,
    player_name: str = DEFAULT_TEST_PLAYER,
    now_ts: int | None = None,
) -> dict[str, Any]:
    """
    Creates and seeds an Akai-compatible `world/data.db` (schema v1 STRICT)
    with the test player and warps to every NetworksExpansion Lab zone.
    """
    db_path.parent.mkdir(parents=True, exist_ok=True)
    if db_path.exists():
        db_path.unlink()
    ts = int(time.time()) if now_ts is None else now_ts
    player_uuid = offline_player_uuid(player_name)

    con = sqlite3.connect(str(db_path))
    try:
        con.executescript(
            """
            PRAGMA journal_mode = WAL;
            PRAGMA foreign_keys = ON;

            CREATE TABLE IF NOT EXISTS players (
                uuid         TEXT    PRIMARY KEY,
                last_name    TEXT    NOT NULL,
                updated_at   INTEGER NOT NULL,
                ignoring_tpa INTEGER NOT NULL DEFAULT 0,
                last_world   TEXT,
                last_x       REAL,
                last_y       REAL,
                last_z       REAL,
                last_yaw     REAL,
                last_pitch   REAL
            ) STRICT;
            CREATE INDEX IF NOT EXISTS idx_players_last_name
                ON players (last_name COLLATE NOCASE);

            CREATE TABLE IF NOT EXISTS homes (
                id           INTEGER PRIMARY KEY AUTOINCREMENT,
                owner_uuid   TEXT    NOT NULL,
                name         TEXT    NOT NULL,
                world        TEXT    NOT NULL,
                x            REAL    NOT NULL,
                y            REAL    NOT NULL,
                z            REAL    NOT NULL,
                yaw          REAL    NOT NULL,
                pitch        REAL    NOT NULL,
                created_at   INTEGER NOT NULL,
                FOREIGN KEY (owner_uuid) REFERENCES players (uuid) ON DELETE CASCADE
            ) STRICT;
            CREATE UNIQUE INDEX IF NOT EXISTS idx_homes_owner_name
                ON homes (owner_uuid, name COLLATE NOCASE);

            CREATE TABLE IF NOT EXISTS warps (
                id           INTEGER PRIMARY KEY AUTOINCREMENT,
                name         TEXT    NOT NULL,
                creator_uuid TEXT    NOT NULL,
                world        TEXT    NOT NULL,
                x            REAL    NOT NULL,
                y            REAL    NOT NULL,
                z            REAL    NOT NULL,
                yaw          REAL    NOT NULL,
                pitch        REAL    NOT NULL,
                description  TEXT    NOT NULL DEFAULT '',
                created_at   INTEGER NOT NULL,
                FOREIGN KEY (creator_uuid) REFERENCES players (uuid) ON DELETE RESTRICT
            ) STRICT;
            CREATE UNIQUE INDEX IF NOT EXISTS idx_warps_name
                ON warps (name COLLATE NOCASE);
            CREATE INDEX IF NOT EXISTS idx_warps_creator
                ON warps (creator_uuid);

            CREATE TABLE IF NOT EXISTS cooldowns (
                player_uuid  TEXT    NOT NULL,
                action_type  TEXT    NOT NULL,
                expires_at   INTEGER NOT NULL,
                PRIMARY KEY (player_uuid, action_type),
                FOREIGN KEY (player_uuid) REFERENCES players (uuid) ON DELETE CASCADE
            ) STRICT;
            CREATE INDEX IF NOT EXISTS idx_cooldowns_expires
                ON cooldowns (expires_at);

            PRAGMA user_version = 1;
            """
        )

        con.execute(
            """
            INSERT INTO players (uuid, last_name, updated_at, ignoring_tpa, last_world, last_x, last_y, last_z, last_yaw, last_pitch)
            VALUES (?, ?, ?, 0, 'minecraft:overworld', 0.5, 64.0, 0.5, 0.0, 0.0)
            """,
            (player_uuid, player_name, ts),
        )

        warps = [
            ("ne_hub", 0.5, 64.0, 0.5, 0.0, 0.0, "Zone 1: Spawn & Command Hub"),
            ("ne_storage", -11.5, 64.0, -1.5, 90.0, 10.0, "Zone 2: Power & Storage Test Bay"),
            ("ne_line", 7.5, 64.0, 0.5, -90.0, 10.0, "Zone 3: Line-Transfer 32-Block Corridor"),
            ("ne_craft", -12.5, 64.0, 11.5, 0.0, 10.0, "Zone 4: Crafting & Assembly Bay"),
            ("ne_wireless", 9.5, 64.0, 11.5, 0.0, -25.0, "Zone 5: Wireless Link Towers"),
            ("ne_depot", 0.5, 64.0, -11.5, 180.0, 10.0, "Zone 6: Supply & Probe Depot"),
            ("zone7_craft", 18.5, 64.0, -11.5, 180.0, 15.0, "Zone 7: Survival Crafting & Workbench Arena"),
        ]
        for name, x, y, z, yaw, pitch, desc in warps:
            con.execute(
                """
                INSERT INTO warps (name, creator_uuid, world, x, y, z, yaw, pitch, description, created_at)
                VALUES (?, ?, 'minecraft:overworld', ?, ?, ?, ?, ?, ?, ?)
                """,
                (name, player_uuid, x, y, z, yaw, pitch, desc, ts),
            )
        con.commit()
        con.execute("PRAGMA wal_checkpoint(TRUNCATE);")
    finally:
        con.close()

    return {
        "db_path": str(db_path),
        "schema_version": 1,
        "player_name": player_name,
        "player_uuid": player_uuid,
        "warps_seeded": len(warps),
    }


def seed_networks_db(
    db_path: Path,
    player_name: str = DEFAULT_TEST_PLAYER,
    now_ts: int | None = None,
) -> dict[str, Any]:
    """
    Creates and seeds a companion `world/networks.db` SQLite database (WAL mode)
    with a pre-wired NetworksExpansion topology across Zones 2, 3, and 5:
      - Controller, Bridges, Quantum Storage x2, Expansion Drawer x1,
        CellNet Drive + 2 pre-loaded Cells, Grid, Crafting Grid, Power Node,
        Line-Transfer anchor, and Wireless Transmitter <-> Receiver link.
    """
    db_path.parent.mkdir(parents=True, exist_ok=True)
    if db_path.exists():
        db_path.unlink()
    ts = int(time.time()) if now_ts is None else now_ts
    owner_uuid = offline_player_uuid(player_name)

    con = sqlite3.connect(str(db_path))
    try:
        con.executescript(
            """
            PRAGMA journal_mode = WAL;
            PRAGMA foreign_keys = ON;

            CREATE TABLE IF NOT EXISTS networks_meta (
                key   TEXT PRIMARY KEY,
                value TEXT NOT NULL
            ) STRICT;

            CREATE TABLE IF NOT EXISTS networks_blocks (
                coord_key   TEXT    PRIMARY KEY,
                dim         TEXT    NOT NULL,
                x           INTEGER NOT NULL,
                y           INTEGER NOT NULL,
                z           INTEGER NOT NULL,
                node_type   TEXT    NOT NULL,
                item_id     TEXT    NOT NULL,
                facing      TEXT    NOT NULL DEFAULT 'north',
                owner_uuid  TEXT    NOT NULL,
                config_json TEXT    NOT NULL DEFAULT '{}',
                placed_at   INTEGER NOT NULL
            ) STRICT;
            CREATE INDEX IF NOT EXISTS idx_networks_blocks_node_type
                ON networks_blocks (node_type);

            CREATE TABLE IF NOT EXISTS networks_quantum_storage (
                coord_key    TEXT    PRIMARY KEY,
                tier         INTEGER NOT NULL,
                item_id      TEXT    NOT NULL,
                item_nbt     TEXT    NOT NULL DEFAULT '',
                amount       INTEGER NOT NULL,
                max_capacity INTEGER NOT NULL,
                void_excess  INTEGER NOT NULL DEFAULT 0,
                locked       INTEGER NOT NULL DEFAULT 0,
                updated_at   INTEGER NOT NULL,
                FOREIGN KEY (coord_key) REFERENCES networks_blocks (coord_key) ON DELETE CASCADE
            ) STRICT;

            CREATE TABLE IF NOT EXISTS networks_drawers (
                coord_key    TEXT    NOT NULL,
                tier         INTEGER NOT NULL,
                slot         INTEGER NOT NULL,
                item_id      TEXT    NOT NULL,
                amount       INTEGER NOT NULL,
                max_capacity INTEGER NOT NULL,
                locked       INTEGER NOT NULL DEFAULT 0,
                void_excess  INTEGER NOT NULL DEFAULT 0,
                updated_at   INTEGER NOT NULL,
                PRIMARY KEY (coord_key, slot),
                FOREIGN KEY (coord_key) REFERENCES networks_blocks (coord_key) ON DELETE CASCADE
            ) STRICT;

            CREATE TABLE IF NOT EXISTS networks_cells (
                cell_id         TEXT    PRIMARY KEY,
                drive_coord_key TEXT    NOT NULL,
                slot            INTEGER NOT NULL,
                tier            INTEGER NOT NULL,
                max_types       INTEGER NOT NULL,
                max_bytes       INTEGER NOT NULL,
                contents_json   TEXT    NOT NULL DEFAULT '[]',
                updated_at      INTEGER NOT NULL,
                FOREIGN KEY (drive_coord_key) REFERENCES networks_blocks (coord_key) ON DELETE CASCADE
            ) STRICT;

            CREATE TABLE IF NOT EXISTS networks_wireless_links (
                transmitter_coord_key TEXT    PRIMARY KEY,
                receiver_coord_key    TEXT    NOT NULL,
                channel               TEXT    NOT NULL DEFAULT 'lab_main',
                owner_uuid            TEXT    NOT NULL,
                active                INTEGER NOT NULL DEFAULT 1,
                updated_at            INTEGER NOT NULL,
                FOREIGN KEY (transmitter_coord_key) REFERENCES networks_blocks (coord_key) ON DELETE CASCADE,
                FOREIGN KEY (receiver_coord_key)    REFERENCES networks_blocks (coord_key) ON DELETE CASCADE
            ) STRICT;

            CREATE TABLE IF NOT EXISTS networks_power_grids (
                controller_coord_key TEXT    PRIMARY KEY,
                stored_energy        INTEGER NOT NULL,
                max_energy           INTEGER NOT NULL,
                tick_generation      INTEGER NOT NULL DEFAULT 0,
                tick_consumption     INTEGER NOT NULL DEFAULT 0,
                updated_at           INTEGER NOT NULL,
                FOREIGN KEY (controller_coord_key) REFERENCES networks_blocks (coord_key) ON DELETE CASCADE
            ) STRICT;

            PRAGMA user_version = 1;
            """
        )

        con.executemany(
            "INSERT INTO networks_meta (key, value) VALUES (?, ?)",
            [
                ("lab_name", LAB_MAP_NAME),
                ("mc_version", MC_VERSION),
                ("seeded_by", "build_networks_test_map.py"),
                ("seeded_at", str(ts)),
            ],
        )

        def ck(x: int, y: int, z: int, dim: str = "minecraft:overworld") -> str:
            return f"{dim}:{x},{y},{z}"

        blocks = [
            # Zone 2: Power & Storage Bay core network
            (-14, 64, -4, "controller", "NTW_CONTROLLER", "north", {"max_nodes": 2000}),
            (-13, 64, -4, "bridge", "NTW_BRIDGE", "east", {}),
            (-12, 64, -4, "bridge", "NTW_BRIDGE", "east", {}),
            (-11, 64, -4, "bridge", "NTW_BRIDGE", "east", {}),
            (-10, 64, -4, "bridge", "NTW_BRIDGE", "east", {}),
            (-12, 64, -5, "bridge", "NTW_BRIDGE", "north", {}),
            (-10, 64, -5, "bridge", "NTW_BRIDGE", "north", {}),
            (-12, 64, -3, "bridge", "NTW_BRIDGE", "south", {}),
            (-10, 64, -3, "bridge", "NTW_BRIDGE", "south", {}),
            (-12, 64, -6, "quantum_storage", "NTW_QUANTUM_STORAGE_1", "south", {"tier": 1}),
            (-10, 64, -6, "quantum_storage", "NTW_QUANTUM_STORAGE_1", "south", {"tier": 1}),
            (-12, 64, -2, "networks_drawer", "NTW_EXPANSION_DRAWER_1", "north", {"tier": 1, "slots": 4}),
            (-14, 64, 0, "cell_drive", "NTW_CELL_DRIVE", "north", {"slots": 10}),
            (-10, 64, -2, "grid", "NTW_GRID_NEW_STYLE", "south", {"new_style": True}),
            (-9, 64, -2, "grid", "NTW_CRAFTING_GRID_NEW_STYLE", "south", {"crafting": True}),
            (-16, 64, -4, "power_node", "NTW_POWER_NODE_1", "east", {"rate": 5000}),
            # Zone 3: Line-Transfer 32-block corridor anchor
            (8, 64, 0, "line_transfer", "NTW_LINE_TRANSFER", "east", {"max_distance": 32, "transport_mode": "both"}),
            # Zone 5: Wireless Link Towers
            (9, 75, 15, "wireless_transmitter", "NTW_WIRELESS_TRANSMITTER", "east", {"channel": "lab_main"}),
            (29, 75, 15, "wireless_receiver", "NTW_WIRELESS_RECEIVER", "west", {"channel": "lab_main"}),
            # Zone 7: Survival Crafting & Workbench Arena
            (17, 64, -14, "expansion_workbench", "NTW_EXPANSION_WORKBENCH", "south", {"workbench": "expansion"}),
            (19, 64, -14, "quantum_workbench", "NTW_QUANTUM_WORKBENCH", "south", {"workbench": "quantum"}),
            (21, 64, -14, "storage_unit_upgrade_table", "NTW_EXPANSION_STORAGE_UNIT_UPGRADE_TABLE", "south", {"workbench": "storage_upgrade"}),
        ]

        for x, y, z, node_type, item_id, facing, cfg in blocks:
            con.execute(
                """
                INSERT INTO networks_blocks (coord_key, dim, x, y, z, node_type, item_id, facing, owner_uuid, config_json, placed_at)
                VALUES (?, 'minecraft:overworld', ?, ?, ?, ?, ?, ?, ?, ?, ?)
                """,
                (ck(x, y, z), x, y, z, node_type, item_id, facing, owner_uuid, json.dumps(cfg), ts),
            )

        # Quantum storage rows
        quantum_rows = [
            (ck(-12, 64, -6), 1, "minecraft:diamond", "", 4096, 65536, 0, 1, ts),
            (ck(-10, 64, -6), 1, "minecraft:iron_ingot", "", 16384, 65536, 1, 0, ts),
        ]
        con.executemany(
            """
            INSERT INTO networks_quantum_storage (coord_key, tier, item_id, item_nbt, amount, max_capacity, void_excess, locked, updated_at)
            VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
            """,
            quantum_rows,
        )

        # Expansion drawer rows (4 slots in drawer at -12,64,-2)
        drawer_rows = [
            (ck(-12, 64, -2), 1, 0, "minecraft:emerald", 2048, 32768, 1, 0, ts),
            (ck(-12, 64, -2), 1, 1, "minecraft:gold_ingot", 4096, 32768, 0, 0, ts),
            (ck(-12, 64, -2), 1, 2, "minecraft:redstone", 8192, 32768, 0, 1, ts),
            (ck(-12, 64, -2), 1, 3, "minecraft:coal", 1024, 32768, 0, 0, ts),
        ]
        con.executemany(
            """
            INSERT INTO networks_drawers (coord_key, tier, slot, item_id, amount, max_capacity, locked, void_excess, updated_at)
            VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
            """,
            drawer_rows,
        )

        # CellNet cells inside Drive at -14,64,0
        cell_rows = [
            (
                "cell-lab-001",
                ck(-14, 64, 0),
                0,
                1,
                63,
                4096,
                json.dumps(
                    [
                        {"item_id": "minecraft:quartz", "amount": 512},
                        {"item_id": "minecraft:lapis_lazuli", "amount": 1024},
                    ]
                ),
                ts,
            ),
            (
                "cell-lab-002",
                ck(-14, 64, 0),
                1,
                2,
                63,
                16384,
                json.dumps(
                    [
                        {"item_id": "minecraft:obsidian", "amount": 256},
                        {"item_id": "minecraft:ender_pearl", "amount": 128},
                    ]
                ),
                ts,
            ),
        ]
        con.executemany(
            """
            INSERT INTO networks_cells (cell_id, drive_coord_key, slot, tier, max_types, max_bytes, contents_json, updated_at)
            VALUES (?, ?, ?, ?, ?, ?, ?, ?)
            """,
            cell_rows,
        )

        # Wireless link between Tower A & Tower B
        con.execute(
            """
            INSERT INTO networks_wireless_links (transmitter_coord_key, receiver_coord_key, channel, owner_uuid, active, updated_at)
            VALUES (?, ?, 'lab_main', ?, 1, ?)
            """,
            (ck(9, 75, 15), ck(29, 75, 15), owner_uuid, ts),
        )

        # Power grid state for Zone 2 Controller
        con.execute(
            """
            INSERT INTO networks_power_grids (controller_coord_key, stored_energy, max_energy, tick_generation, tick_consumption, updated_at)
            VALUES (?, 250000, 1000000, 5000, 320, ?)
            """,
            (ck(-14, 64, -4), ts),
        )

        con.commit()
        con.execute("PRAGMA wal_checkpoint(TRUNCATE);")
    finally:
        con.close()

    return {
        "db_path": str(db_path),
        "schema_version": 1,
        "blocks_seeded": len(blocks),
        "quantum_seeded": len(quantum_rows),
        "drawers_seeded": len(drawer_rows),
        "cells_seeded": len(cell_rows),
        "wireless_links_seeded": 1,
        "power_grids_seeded": 1,
    }


# ---------------------------------------------------------------------------
# Bundle Writer
# ---------------------------------------------------------------------------


def write_networks_test_map_bundle(
    out_dir: Path,
    zones: list[str] | None = None,
    seed_db: bool = True,
    player_name: str = DEFAULT_TEST_PLAYER,
) -> dict[str, Any]:
    out_dir.mkdir(parents=True, exist_ok=True)

    litematic_path = out_dir / "akai_networks_lab_node.litematic"
    schematic_meta = generate_networks_litematic(litematic_path)

    selected = resolve_networks_zones(zones)
    setup_cmds = build_networks_setup_commands(zones)
    kit_cmds = build_networks_player_kit_commands(player_name, zones)

    (out_dir / "map_setup_commands.txt").write_text(
        "\n".join(setup_cmds) + "\n", encoding="utf-8"
    )
    (out_dir / "player_kit_commands.txt").write_text(
        "\n".join(kit_cmds) + "\n", encoding="utf-8"
    )

    seeded_dbs: dict[str, Any] = {}
    if seed_db:
        world_dir = out_dir / "world"
        seeded_dbs["data_db"] = seed_akai_data_db(world_dir / "data.db", player_name=player_name)
        seeded_dbs["networks_db"] = seed_networks_db(world_dir / "networks.db", player_name=player_name)

    manifest = {
        "map_name": LAB_MAP_NAME,
        "mc_version": MC_VERSION,
        "data_version": MC_DATA_VERSION,
        "world": {
            "level_type": VOID_WORLD_LEVEL_TYPE,
            "generator_settings": VOID_WORLD_GENERATOR_SETTINGS,
        },
        "zones": {z.zone_id: z.to_manifest_dict() for z in selected},
        "networks_give_kit": [{"item_id": k, "count": c} for k, c in NETWORKS_GIVE_KIT],
        "schematic": schematic_meta,
        "seeded_databases": seeded_dbs,
        "setup_command_count": len(setup_cmds),
        "player_kit_command_count": len(kit_cmds),
    }
    (out_dir / "map_manifest.json").write_text(
        json.dumps(manifest, indent=2, ensure_ascii=False) + "\n",
        encoding="utf-8",
    )
    return manifest


# ---------------------------------------------------------------------------
# Offline Self-Test
# ---------------------------------------------------------------------------


def run_self_test() -> None:
    with tempfile.TemporaryDirectory(prefix="akai_ne_map_selftest_") as td:
        out = Path(td)
        manifest = write_networks_test_map_bundle(out, seed_db=True)

        # 1. Verify .litematic round-trip
        lit_path = Path(manifest["schematic"]["file_path"])
        assert lit_path.is_file(), "litematic file missing"
        raw = gzip.decompress(lit_path.read_bytes())
        root_name, root = decode_nbt_root(raw)
        assert root_name == ""
        assert root["Version"] == LITEMATIC_VERSION
        assert root["SubVersion"] == LITEMATIC_SUBVERSION
        assert root["MinecraftDataVersion"] == MC_DATA_VERSION

        region = root["Regions"]["NetworksStarterPod"]
        palette = region["BlockStatePalette"]
        decoded = unpack_litematica_bit_array(region["BlockStates"], 5 * 4 * 5, len(palette))
        (sx, sy, sz), expected_palette, expected_indices = build_networks_pod_voxels()
        assert (sx, sy, sz) == (5, 4, 5)
        assert len(palette) == len(expected_palette)
        assert decoded == expected_indices, "LitematicaBitArray round-trip mismatch"
        assert uuid.UUID(manifest["schematic"]["syncmatica_hash"]).version == 3

        # 2. Verify all 7 zones & commands
        expected_zones = {
            "spawn_command_hub",
            "power_storage_bay",
            "line_transfer_corridor",
            "crafting_assembly_bay",
            "wireless_link_towers",
            "supply_and_probe_depot",
            "survival_crafting_arena",
        }
        assert set(NETWORKS_MAP_ZONES.keys()) == expected_zones
        cmds = build_networks_setup_commands()
        assert any("forceload add" in c for c in cmds)
        assert any("oak_sign" in c for c in cmds)
        assert any("fill 8 63 0 40 63 0 minecraft:yellow_concrete" in c for c in cmds)
        assert any("setblock 40 64 1 minecraft:chest" in c for c in cmds)
        assert any("setblock 9 74 15 minecraft:obsidian" in c for c in cmds)
        assert any("setblock 29 74 15 minecraft:obsidian" in c for c in cmds)
        # Zone 7 workbenches & raw vanilla ingredient chest
        assert any("setblock 15 64 -14 minecraft:crafting_table" in c for c in cmds)
        assert any("setblock 17 64 -14 minecraft:smithing_table" in c for c in cmds)
        assert any("setblock 19 64 -14 minecraft:enchanting_table" in c for c in cmds)
        assert any("setblock 21 64 -14 minecraft:anvil" in c for c in cmds)
        zone7_chest_cmds = [c for c in cmds if "setblock 18 64 -16 minecraft:chest" in c]
        assert len(zone7_chest_cmds) == 1
        for ingredient_id, _ in ZONE7_RAW_INGREDIENTS:
            assert ingredient_id in zone7_chest_cmds[0], f"missing {ingredient_id} in Zone 7 chest"

        # Verify subset filtering
        line_only = build_networks_setup_commands(["line_transfer_corridor"])
        assert any("fill 8 63 0 40 63 0" in c for c in line_only)
        assert not any("setblock 29 74 15" in c for c in line_only)
        assert not any("setblock 17 64 -14" in c for c in line_only)

        # 3. Verify companion SQLite databases (data.db + networks.db)
        data_db = Path(manifest["seeded_databases"]["data_db"]["db_path"])
        net_db = Path(manifest["seeded_databases"]["networks_db"]["db_path"])
        assert data_db.is_file() and net_db.is_file()

        con_data = sqlite3.connect(str(data_db))
        try:
            assert con_data.execute("PRAGMA user_version").fetchone()[0] == 1
            assert con_data.execute("SELECT COUNT(*) FROM players").fetchone()[0] == 1
            assert con_data.execute("SELECT COUNT(*) FROM warps").fetchone()[0] == 7
            warp_names = {
                row[0] for row in con_data.execute("SELECT name FROM warps").fetchall()
            }
            assert "zone7_craft" in warp_names
        finally:
            con_data.close()

        con_net = sqlite3.connect(str(net_db))
        try:
            assert con_net.execute("SELECT COUNT(*) FROM networks_blocks").fetchone()[0] == 22
            seeded_items = {
                row[0] for row in con_net.execute("SELECT item_id FROM networks_blocks").fetchall()
            }
            for wb_id in (
                "NTW_EXPANSION_WORKBENCH",
                "NTW_QUANTUM_WORKBENCH",
                "NTW_EXPANSION_STORAGE_UNIT_UPGRADE_TABLE",
            ):
                assert wb_id in seeded_items, f"missing seeded workbench {wb_id}"
            assert con_net.execute("SELECT COUNT(*) FROM networks_quantum_storage").fetchone()[0] == 2
            assert con_net.execute("SELECT COUNT(*) FROM networks_drawers").fetchone()[0] == 4
            assert con_net.execute("SELECT COUNT(*) FROM networks_cells").fetchone()[0] == 2
            assert con_net.execute("SELECT COUNT(*) FROM networks_wireless_links").fetchone()[0] == 1
            assert con_net.execute("SELECT COUNT(*) FROM networks_power_grids").fetchone()[0] == 1
        finally:
            con_net.close()

        print(
            f"[self-test OK] {LAB_MAP_NAME}: {len(NETWORKS_ZONE_REGISTRY)} zones, "
            f"{len(cmds)} setup cmds, {lit_path.name} ({manifest['schematic']['size_bytes']} B), "
            f"data.db (7 warps incl. zone7_craft) & networks.db (22 blocks incl. 3 workbenches / "
            f"2 quantum / 4 drawer slots / 2 cells)"
        )


def main() -> int:
    ap = argparse.ArgumentParser(
        description="Build Akai NetworksExpansion Lab void test map, .litematic & companion SQLite seed"
    )
    ap.add_argument(
        "--out",
        "--out-dir",
        dest="out_dir",
        type=Path,
        help="Output directory for map manifest, commands, .litematic & seeded SQLite DBs",
    )
    ap.add_argument(
        "--zones",
        help="Comma-separated zone IDs to build (default: all registered NetworksExpansion zones)",
    )
    ap.add_argument("--player", default=DEFAULT_TEST_PLAYER, help="Player name for starter kit & SQLite seed")
    ap.add_argument("--no-seed-db", action="store_true", help="Skip companion SQLite data.db/networks.db seeding")
    ap.add_argument("--list-zones", action="store_true", help="List all registered NetworksExpansion TestZones")
    ap.add_argument("--self-test", action="store_true", help="Run offline self-verification tests")
    args = ap.parse_args()

    if args.list_zones:
        for z in NETWORKS_ZONE_REGISTRY:
            print(f"{z.zone_id:26s} origin={z.origin}  {z.label}")
        return 0
    if args.self_test:
        run_self_test()
        return 0
    if not args.out_dir:
        ap.error("Specify --out / --out-dir, --list-zones, or --self-test")

    zone_list = [s.strip() for s in args.zones.split(",") if s.strip()] if args.zones else None
    manifest = write_networks_test_map_bundle(
        args.out_dir,
        zones=zone_list,
        seed_db=not args.no_seed_db,
        player_name=args.player,
    )
    print(json.dumps(manifest, indent=2, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
