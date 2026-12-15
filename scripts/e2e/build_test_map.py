#!/usr/bin/env python3
"""
Akai Local E2E Void Test Map & Real .litematic Schematic Generator.

Designs a clean, deterministic void-world test island ("Akai Test Island") for
real Fabric 26.3 + Masa (MaLiLib / MiniHUD / Litematica / Syncmatica) +
minecraft-mod-mcp end-to-end testing:

  - World preset: minecraft:flat (minecraft:the_void, 1 layer air)
  - Zone 1 (0, 64, 0):   Spawn & Command Hub (Tab HUD, /akai, /sethome h, /home h, /warp, /back)
  - Zone 2 (8, 64, 0):   QuickShulker Station (Chest/Barrel/EnderChest pre-filled with Shulker Boxes,
                         workstations, and excluded blocks to test window==0 & window!=0 right-click)
  - Zone 3 (-9, 64, 0):  QuickVillager Pens (Master Librarian w/ Mending I book + Farmer + Boat/Minecart)
  - Zone 4 (-4, 64, 12): Servux & Syncmatica Arena (placement outline + reference pavilion + NBT chest
                         + genuine Litematica v7 MC 26.3 `.litematic` schematic file)

Usage:
  python3 scripts/e2e/build_test_map.py --out-dir /tmp/akai-test-map
  python3 scripts/e2e/build_test_map.py --self-test
"""

from __future__ import annotations

import argparse
import gzip
import hashlib
import io
import json
import math
import struct
import tempfile
import time
import uuid
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any, Callable

MC_VERSION = "26.3"
MC_DATA_VERSION = 5023  # Verified from 26.3.jar version.json (world_version)
LITEMATIC_VERSION = 7
LITEMATIC_SUBVERSION = 1

VOID_WORLD_LEVEL_TYPE = "minecraft:flat"
VOID_WORLD_GENERATOR_SETTINGS = json.dumps(
    {
        "biome": "minecraft:the_void",
        "layers": [{"block": "minecraft:air", "height": 1}],
    },
    separators=(",", ":"),
)

# ---------------------------------------------------------------------------
# Minimal Big-Endian NBT Writer & Reader (pure Python stdlib)
# ---------------------------------------------------------------------------

TAG_END = 0
TAG_BYTE = 1
TAG_SHORT = 2
TAG_INT = 3
TAG_LONG = 4
TAG_FLOAT = 5
TAG_DOUBLE = 6
TAG_BYTE_ARRAY = 7
TAG_STRING = 8
TAG_LIST = 9
TAG_COMPOUND = 10
TAG_INT_ARRAY = 11
TAG_LONG_ARRAY = 12


class NbtTag:
    __slots__ = ("tag_type", "value", "elem_type")

    def __init__(self, tag_type: int, value: Any, elem_type: int = TAG_END) -> None:
        self.tag_type = tag_type
        self.value = value
        self.elem_type = elem_type


def nbt_byte(v: int) -> NbtTag:
    return NbtTag(TAG_BYTE, int(v))


def nbt_short(v: int) -> NbtTag:
    return NbtTag(TAG_SHORT, int(v))


def nbt_int(v: int) -> NbtTag:
    return NbtTag(TAG_INT, int(v))


def nbt_long(v: int) -> NbtTag:
    return NbtTag(TAG_LONG, int(v))


def nbt_string(v: str) -> NbtTag:
    return NbtTag(TAG_STRING, str(v))


def nbt_list(elem_type: int, items: list[NbtTag]) -> NbtTag:
    return NbtTag(TAG_LIST, items, elem_type=elem_type)


def nbt_compound(entries: dict[str, NbtTag]) -> NbtTag:
    return NbtTag(TAG_COMPOUND, entries)


def nbt_long_array(values: list[int]) -> NbtTag:
    return NbtTag(TAG_LONG_ARRAY, values)


def _write_str(buf: io.BytesIO, s: str) -> None:
    raw = s.encode("utf-8")
    buf.write(struct.pack(">H", len(raw)))
    buf.write(raw)


def _write_payload(buf: io.BytesIO, tag: NbtTag) -> None:
    t = tag.tag_type
    v = tag.value
    if t == TAG_BYTE:
        buf.write(struct.pack(">b", v))
    elif t == TAG_SHORT:
        buf.write(struct.pack(">h", v))
    elif t == TAG_INT:
        buf.write(struct.pack(">i", v))
    elif t == TAG_LONG:
        buf.write(struct.pack(">q", v))
    elif t == TAG_FLOAT:
        buf.write(struct.pack(">f", v))
    elif t == TAG_DOUBLE:
        buf.write(struct.pack(">d", v))
    elif t == TAG_BYTE_ARRAY:
        buf.write(struct.pack(">i", len(v)))
        buf.write(bytes(v))
    elif t == TAG_STRING:
        _write_str(buf, v)
    elif t == TAG_LIST:
        buf.write(struct.pack(">Bi", tag.elem_type if v else TAG_END, len(v)))
        for item in v:
            _write_payload(buf, item)
    elif t == TAG_COMPOUND:
        for k, child in v.items():
            buf.write(struct.pack(">B", child.tag_type))
            _write_str(buf, k)
            _write_payload(buf, child)
        buf.write(struct.pack(">B", TAG_END))
    elif t == TAG_INT_ARRAY:
        buf.write(struct.pack(">i", len(v)))
        for x in v:
            buf.write(struct.pack(">i", x))
    elif t == TAG_LONG_ARRAY:
        buf.write(struct.pack(">i", len(v)))
        for x in v:
            # Convert unsigned 64-bit bit-patterns to signed int64 for big-endian NBT
            signed = x - (1 << 64) if x >= (1 << 63) else x
            buf.write(struct.pack(">q", signed))
    else:
        raise ValueError(f"Unsupported NBT tag type: {t}")


def encode_nbt_root(root: NbtTag, root_name: str = "") -> bytes:
    assert root.tag_type == TAG_COMPOUND
    buf = io.BytesIO()
    buf.write(struct.pack(">B", TAG_COMPOUND))
    _write_str(buf, root_name)
    _write_payload(buf, root)
    return buf.getvalue()


def _read_str(buf: io.BytesIO) -> str:
    (n,) = struct.unpack(">H", buf.read(2))
    return buf.read(n).decode("utf-8")


def _read_payload(buf: io.BytesIO, tag_type: int) -> Any:
    if tag_type == TAG_BYTE:
        return struct.unpack(">b", buf.read(1))[0]
    if tag_type == TAG_SHORT:
        return struct.unpack(">h", buf.read(2))[0]
    if tag_type == TAG_INT:
        return struct.unpack(">i", buf.read(4))[0]
    if tag_type == TAG_LONG:
        return struct.unpack(">q", buf.read(8))[0]
    if tag_type == TAG_FLOAT:
        return struct.unpack(">f", buf.read(4))[0]
    if tag_type == TAG_DOUBLE:
        return struct.unpack(">d", buf.read(8))[0]
    if tag_type == TAG_BYTE_ARRAY:
        (n,) = struct.unpack(">i", buf.read(4))
        return buf.read(n)
    if tag_type == TAG_STRING:
        return _read_str(buf)
    if tag_type == TAG_LIST:
        elem_type, n = struct.unpack(">Bi", buf.read(5))
        return [_read_payload(buf, elem_type) for _ in range(n)]
    if tag_type == TAG_COMPOUND:
        out: dict[str, Any] = {}
        while True:
            (child_type,) = struct.unpack(">B", buf.read(1))
            if child_type == TAG_END:
                break
            name = _read_str(buf)
            out[name] = _read_payload(buf, child_type)
        return out
    if tag_type == TAG_INT_ARRAY:
        (n,) = struct.unpack(">i", buf.read(4))
        return list(struct.unpack(f">{n}i", buf.read(4 * n)))
    if tag_type == TAG_LONG_ARRAY:
        (n,) = struct.unpack(">i", buf.read(4))
        return list(struct.unpack(f">{n}q", buf.read(8 * n)))
    raise ValueError(f"Unknown NBT tag type: {tag_type}")


def decode_nbt_root(raw: bytes) -> tuple[str, dict[str, Any]]:
    buf = io.BytesIO(raw)
    (tag_type,) = struct.unpack(">B", buf.read(1))
    if tag_type != TAG_COMPOUND:
        raise ValueError(f"Expected root TAG_Compound (10), got {tag_type}")
    name = _read_str(buf)
    return name, _read_payload(buf, TAG_COMPOUND)


# ---------------------------------------------------------------------------
# Litematica Bit-Packed BlockStates (LitematicaBitArray) + Syncmatica Hash
# ---------------------------------------------------------------------------


def pack_litematica_bit_array(indices: list[int], palette_len: int) -> list[int]:
    """
    Packs block palette indices into Litematica's LitematicaBitArray LongArray.
    Matches Litematica: bits_per_entry = max(2, ceil(log2(palette_len))),
    tightly packed across 64-bit longs (entries may straddle 64-bit boundaries).
    """
    bits = max(2, math.ceil(math.log2(max(2, palette_len))))
    total_bits = len(indices) * bits
    num_longs = (total_bits + 63) // 64
    longs = [0] * num_longs
    mask = (1 << bits) - 1

    for i, val in enumerate(indices):
        v = val & mask
        bit_pos = i * bits
        start_long = bit_pos >> 6
        start_offset = bit_pos & 63
        longs[start_long] |= (v << start_offset) & 0xFFFFFFFFFFFFFFFF
        end_long = ((i + 1) * bits - 1) >> 6
        if end_long != start_long:
            longs[end_long] |= v >> (64 - start_offset)
    return longs


def unpack_litematica_bit_array(
    longs: list[int], count: int, palette_len: int
) -> list[int]:
    bits = max(2, math.ceil(math.log2(max(2, palette_len))))
    mask = (1 << bits) - 1
    u64 = [x & 0xFFFFFFFFFFFFFFFF for x in longs]
    out: list[int] = []
    for i in range(count):
        bit_pos = i * bits
        start_long = bit_pos >> 6
        start_offset = bit_pos & 63
        end_long = ((i + 1) * bits - 1) >> 6
        if start_long == end_long:
            val = (u64[start_long] >> start_offset) & mask
        else:
            lo = u64[start_long] >> start_offset
            hi = u64[end_long] << (64 - start_offset)
            val = (lo | hi) & mask
        out.append(val)
    return out


def syncmatica_file_hash(data: bytes) -> str:
    """
    Computes Syncmatica's canonical double-MD5 UUIDv3 file hash
    (matches `syncmatica::util::crypto::syncmatica_file_hash` and Java
    `UUID.nameUUIDFromBytes(DigestUtils.md5Hex(file).getBytes(UTF_8))` or
    upstream Syncmatica `createChecksum`: md5 -> UUID.nameUUIDFromBytes(md5_bytes)).
    Note: Akai computes `java_uuid_v3(&md5(data))` (matching upstream Syncmatica).
    """
    first = hashlib.md5(data).digest()
    second = bytearray(hashlib.md5(first).digest())
    second[6] = (second[6] & 0x0F) | 0x30  # version 3
    second[8] = (second[8] & 0x3F) | 0x80  # IETF variant
    return str(uuid.UUID(bytes=bytes(second)))


# ---------------------------------------------------------------------------
# Akai Test Pavilion Schematic (5x5x5 real .litematic)
# ---------------------------------------------------------------------------


def build_pavilion_voxels() -> tuple[tuple[int, int, int], list[dict[str, Any]], list[int]]:
    """
    Builds a crisp 5x5x5 Akai Test Pavilion:
      - y=0: polished_deepslate floor with oak_planks center
      - y=1..3: 4 quartz_pillar corners, glass side windows, chest at (2,1,2)
      - y=4: polished_deepslate roof frame + sea_lantern center beacon
    Index order in Litematica: index = (y * sz + z) * sx + x
    """
    sx, sy, sz = 5, 5, 5
    palette = [
        {"Name": "minecraft:air"},
        {"Name": "minecraft:polished_deepslate"},
        {"Name": "minecraft:quartz_pillar", "Properties": {"axis": "y"}},
        {"Name": "minecraft:oak_planks"},
        {"Name": "minecraft:sea_lantern"},
        {"Name": "minecraft:glass"},
        {"Name": "minecraft:chest", "Properties": {"facing": "north", "type": "single", "waterlogged": "false"}},
    ]

    indices = [0] * (sx * sy * sz)

    def set_block(x: int, y: int, z: int, pal_idx: int) -> None:
        indices[(y * sz + z) * sx + x] = pal_idx

    # Floor (y = 0)
    for x in range(sx):
        for z in range(sz):
            is_inner = 1 <= x <= 3 and 1 <= z <= 3
            set_block(x, 0, z, 3 if is_inner else 1)

    # Pillars & Glass Walls (y = 1..3)
    for y in range(1, 4):
        for cx in (0, 4):
            for cz in (0, 4):
                set_block(cx, y, cz, 2)
        if y == 2:
            for i in (1, 2, 3):
                set_block(i, y, 4, 5)  # South window
                set_block(0, y, i, 5)  # West window
                set_block(4, y, i, 5)  # East window

    # Center Chest at (2, 1, 2)
    set_block(2, 1, 2, 6)

    # Roof (y = 4)
    for x in range(sx):
        for z in range(sz):
            if x == 2 and z == 2:
                set_block(x, 4, z, 4)  # Sea lantern center
            elif x in (0, 4) or z in (0, 4):
                set_block(x, 4, z, 1)  # Polished deepslate rim
            else:
                set_block(x, 4, z, 5)  # Glass skylight

    return (sx, sy, sz), palette, indices


def _palette_entry_to_nbt(entry: dict[str, Any]) -> NbtTag:
    comp: dict[str, NbtTag] = {"Name": nbt_string(entry["Name"])}
    if "Properties" in entry:
        comp["Properties"] = nbt_compound(
            {k: nbt_string(v) for k, v in entry["Properties"].items()}
        )
    return nbt_compound(comp)


def generate_litematic(
    out_path: Path,
    name: str = "Akai Test Pavilion",
    author: str = "AkaiE2E",
    timestamp_ms: int | None = None,
) -> dict[str, Any]:
    (sx, sy, sz), palette, indices = build_pavilion_voxels()
    total_blocks = sum(1 for idx in indices if idx != 0)
    total_volume = sx * sy * sz
    now_ms = int(time.time() * 1000) if timestamp_ms is None else timestamp_ms

    packed_longs = pack_litematica_bit_array(indices, len(palette))

    # Real TileEntity for the center chest at (2, 1, 2)
    chest_te = nbt_compound(
        {
            "id": nbt_string("minecraft:chest"),
            "x": nbt_int(2),
            "y": nbt_int(1),
            "z": nbt_int(2),
            "Items": nbt_list(
                TAG_COMPOUND,
                [
                    nbt_compound(
                        {
                            "Slot": nbt_byte(0),
                            "id": nbt_string("minecraft:diamond"),
                            "count": nbt_int(16),
                        }
                    ),
                    nbt_compound(
                        {
                            "Slot": nbt_byte(1),
                            "id": nbt_string("minecraft:emerald"),
                            "count": nbt_int(32),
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
                TAG_COMPOUND, [_palette_entry_to_nbt(p) for p in palette]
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
                "Akai E2E test pavilion schematic (5x5x5 with NBT chest) for Litematica + Syncmatica + Servux."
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
            "Regions": nbt_compound({"AkaiPavilion": region}),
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
# ---------------------------------------------------------------------------
# Declarative, Extensible Test-Map-as-Code Registry ("Akai Test Island")
#
# To add a new module test zone in the future, simply define a new function
# decorated with `@register_zone(...)` returning its setup commands (and an
# optional `kit` callback for player items). No binary world saves are ever
# committed to Git — every test run spins up a clean void world from code.
# ---------------------------------------------------------------------------


@dataclass(frozen=True)
class TestZone:
    zone_id: str
    label: str
    origin: list[int]
    tests: list[str]
    build_commands: Callable[[], list[str]]
    metadata: dict[str, Any] = field(default_factory=dict)
    kit_commands: Callable[[str], list[str]] | None = None

    def to_manifest_dict(self) -> dict[str, Any]:
        return {
            "label": self.label,
            "origin": self.origin,
            **self.metadata,
            "tests": list(self.tests),
        }


ZONE_REGISTRY: list[TestZone] = []


def register_zone(
    zone_id: str,
    label: str,
    origin: list[int],
    tests: list[str],
    metadata: dict[str, Any] | None = None,
    kit_commands: Callable[[str], list[str]] | None = None,
) -> Callable[[Callable[[], list[str]]], Callable[[], list[str]]]:
    def _decorator(fn: Callable[[], list[str]]) -> Callable[[], list[str]]:
        ZONE_REGISTRY.append(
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


def build_base_island_commands() -> list[str]:
    """Shared deterministic void-world rules, forceload, and base stone platform."""
    return [
        # 1. Deterministic MC 26.3 environment rules + force-load island chunks
        "gamerule advance_time false",
        "gamerule advance_weather false",
        "gamerule spawn_mobs false",
        "gamerule keep_inventory true",
        "time set 6000",
        "weather clear",
        "setworldspawn 0 64 0",
        "forceload add -16 -16 16 24",
        # 2. Clear air volume & lay down the void test island platform (33x41 at y=63)
        "fill -16 64 -16 16 74 24 minecraft:air",
        "fill -16 63 -16 16 63 24 minecraft:smooth_stone",
        # Quartz perimeter border
        "fill -16 63 -16 16 63 -16 minecraft:quartz_block",
        "fill -16 63 24 16 63 24 minecraft:quartz_block",
        "fill -16 63 -16 -16 63 24 minecraft:quartz_block",
        "fill 16 63 -16 16 63 24 minecraft:quartz_block",
        # Glass safety parapet around edges so entities never fall into void
        "fill -16 64 -16 16 64 -16 minecraft:light_gray_stained_glass",
        "fill -16 64 24 16 64 24 minecraft:light_gray_stained_glass",
        "fill -16 64 -16 -16 64 24 minecraft:light_gray_stained_glass",
        "fill 16 64 -16 16 64 24 minecraft:light_gray_stained_glass",
        # Lighting grid embedded in floor
        "setblock 0 63 -8 minecraft:sea_lantern",
        "setblock 0 63 8 minecraft:sea_lantern",
        "setblock -8 63 0 minecraft:sea_lantern",
        "setblock 8 63 -4 minecraft:sea_lantern",
        "setblock 8 63 6 minecraft:sea_lantern",
        "setblock -8 63 14 minecraft:sea_lantern",
        "setblock 8 63 14 minecraft:sea_lantern",
    ]


@register_zone(
    zone_id="spawn_hub",
    label="Zone 1 — Spawn & Command Hub",
    origin=[0, 64, 0],
    tests=["info_tab_hud", "akai_status_reload", "home_h_tab_complete", "warp", "back"],
)
def _zone_spawn_hub() -> list[str]:
    return [
        "fill -2 63 -2 2 63 2 minecraft:white_concrete",
        "setblock 0 63 0 minecraft:gold_block",
    ]


def _quick_shulker_kit(player_name: str) -> list[str]:
    return [
        (
            f'give {player_name} minecraft:cyan_shulker_box[minecraft:container=['
            '{slot:0,item:{id:"minecraft:diamond",count:16}},'
            '{slot:1,item:{id:"minecraft:golden_carrot",count:32}}'
            ']] 1'
        ),
        f"give {player_name} minecraft:crafting_table 1",
        f"give {player_name} minecraft:ender_chest 1",
        f"give {player_name} minecraft:emerald 64",
    ]


@register_zone(
    zone_id="quick_shulker_station",
    label="Zone 2 — QuickShulker Station",
    origin=[8, 64, 0],
    metadata={"chest": [8, 64, 0], "barrel": [8, 64, 2], "ender_chest": [8, 64, 4]},
    tests=[
        "shulker_hand_open",
        "shulker_inventory_open",
        "shulker_container_open",
        "shulker_bundle",
        "excluded_furnace",
    ],
    kit_commands=_quick_shulker_kit,
)
def _zone_quick_shulker() -> list[str]:
    return [
        "fill 6 63 -2 12 63 6 minecraft:light_blue_concrete",
        # Test Chest at (8, 64, 0) pre-filled with Shulker Boxes, Ender Chest, Crafting Table, Furnace
        (
            'setblock 8 64 0 minecraft:chest[facing=west]{Items:['
            '{Slot:0b,id:"minecraft:cyan_shulker_box",count:1,components:{"minecraft:container":['
            '{slot:0,item:{id:"minecraft:diamond",count:16}},'
            '{slot:1,item:{id:"minecraft:golden_apple",count:8}},'
            '{slot:2,item:{id:"minecraft:torch",count:64}}'
            ']}},'
            '{Slot:1b,id:"minecraft:red_shulker_box",count:1,components:{"minecraft:container":['
            '{slot:0,item:{id:"minecraft:emerald",count:12}}'
            ']}},'
            '{Slot:2b,id:"minecraft:ender_chest",count:1},'
            '{Slot:3b,id:"minecraft:crafting_table",count:1},'
            '{Slot:4b,id:"minecraft:furnace",count:1}'
            ']} replace'
        ),
        # Test Barrel at (8, 64, 2) pre-filled with Lime Shulker Box + Workstations
        (
            'setblock 8 64 2 minecraft:barrel[facing=west]{Items:['
            '{Slot:0b,id:"minecraft:lime_shulker_box",count:1,components:{"minecraft:container":['
            '{slot:0,item:{id:"minecraft:iron_ingot",count:32}}'
            ']}},'
            '{Slot:1b,id:"minecraft:stonecutter",count:1},'
            '{Slot:2b,id:"minecraft:anvil",count:1}'
            ']} replace'
        ),
        # Placed Ender Chest block at (8, 64, 4)
        "setblock 8 64 4 minecraft:ender_chest[facing=west] replace",
    ]


@register_zone(
    zone_id="quick_villager_pens",
    label="Zone 3 — QuickVillager Pens",
    origin=[-9, 64, 0],
    metadata={
        "librarian": [-9.5, 64, 0.5],
        "farmer": [-9.5, 64, 4.5],
        "minecart": [-6, 64, 2],
        "boat": [-6, 64, 4],
    },
    tests=["villager_pickup_zh_trades", "villager_place_ground", "villager_place_vehicle"],
)
def _zone_quick_villager() -> list[str]:
    return [
        "fill -12 63 -2 -5 63 6 minecraft:lime_terracotta",
        # Pen A fences around (-9.5, 64, 0.5)
        "fill -11 64 -2 -7 64 2 minecraft:oak_fence",
        "fill -10 64 -1 -8 64 1 minecraft:air",
        "setblock -7 64 0 minecraft:oak_fence_gate[facing=east]",
        # Pen B fences around (-9.5, 64, 4.5)
        "fill -11 64 2 -7 64 6 minecraft:oak_fence",
        "fill -10 64 3 -8 64 5 minecraft:air",
        "setblock -7 64 4 minecraft:oak_fence_gate[facing=east]",
        # Remove stale test entities before summoning fresh ones
        "kill @e[type=minecraft:villager]",
        "kill @e[type=minecraft:minecart]",
        "kill @e[type=minecraft:oak_boat]",
        # Pen A: Master Librarian with Mending I enchanted book + Bookshelf + Paper trades
        (
            'summon minecraft:villager -9.5 64 0.5 {'
            'NoAI:1b,PersistenceRequired:1b,'
            'VillagerData:{profession:"minecraft:librarian",type:"minecraft:plains",level:2},'
            'Xp:35,'
            'Offers:{Recipes:['
            '{buy:{id:"minecraft:emerald",count:12},buyB:{id:"minecraft:book",count:1},'
            'sell:{id:"minecraft:enchanted_book",count:1,components:{"minecraft:stored_enchantments":{"minecraft:mending":1}}},'
            'maxUses:12,xp:10},'
            '{buy:{id:"minecraft:emerald",count:9},sell:{id:"minecraft:bookshelf",count:1},maxUses:12,xp:5},'
            '{buy:{id:"minecraft:paper",count:24},sell:{id:"minecraft:emerald",count:1},maxUses:16,xp:2}'
            ']}}'
        ),
        # Pen B: Taiga Farmer with Wheat / Bread / Golden Carrot trades
        (
            'summon minecraft:villager -9.5 64 4.5 {'
            'NoAI:1b,PersistenceRequired:1b,'
            'VillagerData:{profession:"minecraft:farmer",type:"minecraft:taiga",level:3},'
            'Xp:80,'
            'Offers:{Recipes:['
            '{buy:{id:"minecraft:wheat",count:20},sell:{id:"minecraft:emerald",count:1},maxUses:16,xp:2},'
            '{buy:{id:"minecraft:emerald",count:1},sell:{id:"minecraft:bread",count:6},maxUses:16,xp:2},'
            '{buy:{id:"minecraft:emerald",count:3},sell:{id:"minecraft:golden_carrot",count:3},maxUses:12,xp:10}'
            ']}}'
        ),
        # Pen C: Vehicle dock (rail + minecart at (-6, 64, 2) and oak boat at (-6, 64, 4))
        "setblock -6 64 2 minecraft:rail",
        "summon minecraft:minecart -6 64.2 2 {}",
        "summon minecraft:oak_boat -6 64.1 4 {}",
    ]


@register_zone(
    zone_id="servux_syncmatica_arena",
    label="Zone 4 — Servux & Syncmatica Arena",
    origin=[-4, 64, 12],
    metadata={
        "schematic_pad_min": [-4, 64, 12],
        "schematic_pad_max": [0, 64, 16],
        "reference_pavilion_min": [2, 64, 12],
        "reference_chest": [4, 65, 14],
    },
    tests=[
        "servux_hud_metadata",
        "servux_entity_data",
        "servux_structures",
        "servux_litematics",
        "syncmatica_share_upload",
    ],
)
def _zone_servux_syncmatica() -> list[str]:
    return [
        "fill -6 63 11 8 63 19 minecraft:gray_concrete",
        # Yellow placement outline for akai_test_pavilion.litematic (-4..0, 63, 12..16)
        "fill -4 63 12 0 63 16 minecraft:yellow_concrete",
        "fill -3 63 13 -1 63 15 minecraft:light_gray_concrete",
        # Reference Pavilion built next door at (2..6, 64..68, 12..16) matching the schematic
        "fill 2 64 12 6 64 16 minecraft:polished_deepslate",
        "fill 3 64 13 5 64 15 minecraft:oak_planks",
        "fill 2 65 12 2 67 12 minecraft:quartz_pillar",
        "fill 6 65 12 6 67 12 minecraft:quartz_pillar",
        "fill 2 65 16 2 67 16 minecraft:quartz_pillar",
        "fill 6 65 16 6 67 16 minecraft:quartz_pillar",
        "fill 3 66 16 5 66 16 minecraft:glass",
        "fill 2 66 13 2 66 15 minecraft:glass",
        "fill 6 66 13 6 66 15 minecraft:glass",
        "fill 2 68 12 6 68 16 minecraft:polished_deepslate",
        "fill 3 68 13 5 68 15 minecraft:glass",
        "setblock 4 68 14 minecraft:sea_lantern",
        # Reference NBT chest inside pavilion at (4, 65, 14) for servux:entity_data / litematics
        (
            'setblock 4 65 14 minecraft:chest[facing=north]{Items:['
            '{Slot:0b,id:"minecraft:diamond",count:16},'
            '{Slot:1b,id:"minecraft:emerald",count:32},'
            '{Slot:2b,id:"minecraft:netherite_ingot",count:4}'
            ']} replace'
        ),
    ]


MAP_ZONES: dict[str, dict[str, Any]] = {
    z.zone_id: z.to_manifest_dict() for z in ZONE_REGISTRY
}


def resolve_zones(zone_ids: list[str] | None = None) -> list[TestZone]:
    if not zone_ids:
        return list(ZONE_REGISTRY)
    by_id = {z.zone_id: z for z in ZONE_REGISTRY}
    unknown = [zid for zid in zone_ids if zid not in by_id]
    if unknown:
        raise ValueError(f"Unknown test zone(s): {unknown}. Available: {list(by_id.keys())}")
    return [by_id[zid] for zid in zone_ids]


def build_map_setup_commands(zones: list[str] | None = None) -> list[str]:
    """
    Returns ordered server console commands that carve and populate the
    deterministic void test island ("Akai Test Island") from registered TestZones.
    """
    cmds = build_base_island_commands()
    for z in resolve_zones(zones):
        cmds.extend(z.build_commands())
    return cmds


def build_player_kit_commands(
    player_name: str, zones: list[str] | None = None
) -> list[str]:
    """Gives the test player the aggregated starter kit from all selected zones."""
    cmds = [
        f"tp {player_name} 0.5 64 0.5 0 0",
        f"clear {player_name}",
    ]
    for z in resolve_zones(zones):
        if z.kit_commands is not None:
            cmds.extend(z.kit_commands(player_name))
    return cmds


def write_test_map_bundle(
    out_dir: Path, zones: list[str] | None = None
) -> dict[str, Any]:
    out_dir.mkdir(parents=True, exist_ok=True)
    litematic_path = out_dir / "akai_test_pavilion.litematic"
    schematic_meta = generate_litematic(litematic_path)

    selected = resolve_zones(zones)
    setup_cmds = build_map_setup_commands(zones)
    (out_dir / "map_setup_commands.txt").write_text(
        "\n".join(setup_cmds) + "\n", encoding="utf-8"
    )

    manifest = {
        "map_name": "Akai Test Island (Void)",
        "mc_version": MC_VERSION,
        "data_version": MC_DATA_VERSION,
        "world": {
            "level_type": VOID_WORLD_LEVEL_TYPE,
            "generator_settings": VOID_WORLD_GENERATOR_SETTINGS,
        },
        "zones": {z.zone_id: z.to_manifest_dict() for z in selected},
        "schematic": schematic_meta,
        "setup_command_count": len(setup_cmds),
    }
    (out_dir / "map_manifest.json").write_text(
        json.dumps(manifest, indent=2, ensure_ascii=False) + "\n",
        encoding="utf-8",
    )
    return manifest


def run_self_test() -> None:
    with tempfile.TemporaryDirectory(prefix="akai_map_selftest_") as td:
        out = Path(td)
        manifest = write_test_map_bundle(out)
        lit_path = Path(manifest["schematic"]["file_path"])
        assert lit_path.is_file(), "litematic file missing"

        # 1. Round-trip decompress & decode GZIP NBT
        raw = gzip.decompress(lit_path.read_bytes())
        root_name, root = decode_nbt_root(raw)
        assert root_name == ""
        assert root["Version"] == LITEMATIC_VERSION
        assert root["SubVersion"] == LITEMATIC_SUBVERSION
        assert root["MinecraftDataVersion"] == MC_DATA_VERSION

        # 2. Verify metadata and bit-packed voxel round-trip
        meta = root["Metadata"]
        assert meta["Name"] == "Akai Test Pavilion"
        assert meta["RegionCount"] == 1
        assert meta["TotalVolume"] == 125

        region = root["Regions"]["AkaiPavilion"]
        palette = region["BlockStatePalette"]
        longs = region["BlockStates"]
        decoded = unpack_litematica_bit_array(longs, 125, len(palette))
        (sx, sy, sz), expected_palette, expected_indices = build_pavilion_voxels()
        assert (sx, sy, sz) == (5, 5, 5)
        assert len(palette) == len(expected_palette)
        assert decoded == expected_indices, "LitematicaBitArray round-trip mismatch"
        assert meta["TotalBlocks"] == sum(1 for x in expected_indices if x != 0)

        # 3. Verify TileEntity chest inside schematic
        tes = region["TileEntities"]
        assert len(tes) == 1
        assert tes[0]["id"] == "minecraft:chest"
        assert (tes[0]["x"], tes[0]["y"], tes[0]["z"]) == (2, 1, 2)
        assert len(tes[0]["Items"]) == 2

        # 4. Verify Syncmatica hash is valid UUIDv3
        h = uuid.UUID(manifest["schematic"]["syncmatica_hash"])
        assert h.version == 3, f"expected UUIDv3, got v{h.version}"

        # 5. Verify declarative TestZone registry, filtering & commands
        gen = json.loads(VOID_WORLD_GENERATOR_SETTINGS)
        assert gen["biome"] == "minecraft:the_void"
        assert set(MAP_ZONES.keys()) == {
            "spawn_hub",
            "quick_shulker_station",
            "quick_villager_pens",
            "servux_syncmatica_arena",
        }
        cmds = build_map_setup_commands()
        assert any("cyan_shulker_box" in c for c in cmds)
        assert any("minecraft:librarian" in c and "minecraft:mending" in c for c in cmds)
        assert any("minecraft:oak_boat" in c for c in cmds)
        assert any("minecraft:barrel" in c for c in cmds)

        # Verify subset zone filtering works cleanly
        qs_only = build_map_setup_commands(["quick_shulker_station"])
        assert any("cyan_shulker_box" in c for c in qs_only)
        assert not any("minecraft:librarian" in c for c in qs_only)

        print(
            f"[self-test OK] Akai Test Island void map ({len(ZONE_REGISTRY)} registered zones) & "
            f"{lit_path.name} ({manifest['schematic']['size_bytes']} B, {meta['TotalBlocks']} blocks, "
            f"syncmatica hash={h})"
        )


def main() -> int:
    ap = argparse.ArgumentParser(description="Build Akai E2E void test map & .litematic bundle")
    ap.add_argument("--out-dir", type=Path, help="Output directory for map manifest & .litematic")
    ap.add_argument("--zones", help="Comma-separated zone IDs to build (default: all registered zones)")
    ap.add_argument("--list-zones", action="store_true", help="List all registered TestZones")
    ap.add_argument("--self-test", action="store_true", help="Run self-verification tests")
    args = ap.parse_args()

    if args.list_zones:
        for z in ZONE_REGISTRY:
            print(f"{z.zone_id:26s} origin={z.origin}  {z.label}")
        return 0
    if args.self_test:
        run_self_test()
        return 0
    if not args.out_dir:
        ap.error("Specify --out-dir, --list-zones, or --self-test")
    zone_list = [s.strip() for s in args.zones.split(",") if s.strip()] if args.zones else None
    manifest = write_test_map_bundle(args.out_dir, zones=zone_list)
    print(json.dumps(manifest, indent=2, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
