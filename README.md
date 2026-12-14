# Akai (`akai`)

Pure server-side all-in-one Rust `[native]` mod for Horizon (Minecraft 26.3), built exclusively on `horizon-mod-api` (`api = "0.2"`) with local SQLite (`rusqlite` WAL), hot-reloadable TOML configuration, and built-in `zh_cn` / `en_us` localization.

## Modules

1. **QuickShulker** (`modules::quick_shulker`): Right-click in hand & inventory click opening for 17 shulker boxes, ender chests, and 7 native workstation blocks (including vanilla 12% anvil degradation); virtual chest menu state machine with source-slot locking, anti-nesting, and survival bundling (virtual-GUI portable containers removed).
2. **QuickVillager** (`modules::quick_villager`): Clean-room villager, zombie villager (with curing history), and wandering trader pickup/placement itemization using Mojang profile skin textures, librarian trade lore, boat/minecart vehicle placement, and atomic consume/summon rollback.
3. **Teleport Suite** (`modules::teleport`): `/tpa`, `/tpahere`, `/tpaccept` (`/tpyes`), `/tpdeny` (`/tpno`), `/tpacancel`, `/tptoggle`, `/home` (`/sethome`, `/delhome`, `/homes`), `/warp` (`/setwarp`, `/delwarp`, `/warps`), `/rtp`, and `/back` (`/deathback`), with Euclidean movement/damage warmup cancellation, post-teleport invulnerability cleared on attack, and persistent SQLite WAL storage + `PositionCache` tab completion.
4. **Servux Protocol** (`modules::servux`): Server-side protocol compatibility for `servux:structures`, `servux:entity_data` (with player inventory/ender chest privacy gates), `servux:hud_metadata` (spawn, permission-gated world seed, weather, TPS & 8-category mob cap loggers), `servux:litematics` (bulk chunk entities + creative/permission-gated paste), and `servux:tweaks` using chunked `PacketSplitter`.
5. **Syncmatica Protocol** (`modules::syncmatica`): Full `syncmatica:main` 18-subchannel protocol support (`VersionHandshakeServer`, `FeatureSet` negotiation, 16 KiB stop-and-wait `.litematic` transfers, double-MD5 UUIDv3 verification, per-player quotas, modify locks, atomic `placements.json` + `.bak` persistence).

## Configuration & Storage

- **Config**: `<instance_dir>/config/akai.toml` — automatically generated with defaults on startup and hot-reloaded via `/akai reload` or vanilla `/reload` (`akai:config_reload`). Invalid TOML preserves the active in-memory config.
- **Database**: `<world_dir>/data.db` (configurable in `[general].database_path`) — SQLite WAL mode with `players`, `homes`, `warps`, and `cooldowns` tables (`PRAGMA user_version = 1`).
- **Syncmatica Schematics**: `<instance_dir>/syncmatics/<hash>.litematic` and `<world_dir>/syncmatica/placements.json`.

## Commands & Permissions

- Admin: `/akai status` (`akai.admin`), `/akai reload` (`akai.reload`), `/akai syncmatica list` (`akai.admin`), `/akai syncmatica delete <id>` (`akai.syncmatica.delete.any`)
- TPA: `/tpa`, `/tpahere`, `/tpaccept` (`/tpyes`), `/tpdeny` (`/tpno`), `/tpacancel`, `/tptoggle` (`akai.tpa.*`)
- Homes: `/home [name|tp|set|delete|list]`, `/sethome`, `/delhome`, `/homes` (`akai.home.*`)
- Warps: `/warp [name|tp|set|delete|edit|list]`, `/setwarp`, `/delwarp`, `/warps` (`akai.warp.*`)
- Random TP & Back: `/rtp [world] [player]` (`akai.rtp.*`), `/back` (`akai.back.*`), `/deathback` (`akai.back.death`)

## Packaging `.hmod`

Build a source-only `.hmod` archive containing strictly `horizon-mod.toml`, `Cargo.toml`, `README.md`, and `src/**/*.{rs,toml}`:

```bash
./scripts/pack-hmod.sh dist/akai-0.1.0.hmod
```

## Live-Server E2E Testing (All 5 Modules)

1. **Prepare environment** (idempotent; also configured automatically via `.agents/environment.json` for Antigravity cloud sessions):
   ```bash
   bash scripts/setup-devbox-env.sh
   ```
2. **Run Rust unit & integration tests (58 cases)**:
   ```bash
   cargo +1.99.1 test
   ```
3. **Run full 5-module live `horizon-server` E2E** (Stage 1 smoke/WAL/reload, Servux 5-channel + Syncmatica live TCP protocol 777, Stage 2 dual-bot Teleport + QuickVillager villager/zombie_villager pickup, Stage 3 `--offscreen` QuickShulker anti-dupe/anti-nesting/workstations):
   ```bash
   ulimit -s unlimited
   xvfb-run -a python3 scripts/e2e/akai_live_e2e.py \
     --bin-dir /tmp/horizon-bin/horizon-linux-x86_64 \
     --akai-src . \
     --server-sdk /tmp/horizon-server-sdk \
     --resources /tmp/horizon-src/.local/horizon-client/26.3 \
     --with-offscreen \
     --report e2e-report.json \
     --log-out e2e-server.log
   ```
   (Pass `--native-engine /path/to/horizon-engine` instead of `--server-sdk` to reuse an already-built native engine.)

