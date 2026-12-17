use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::Path;
use std::sync::{Mutex, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, params};

use crate::util::crypto::format_uuid;

const SCHEMA_VERSION: i32 = 1;

#[derive(Clone, Debug, PartialEq)]
pub struct SavedPosition {
    pub world: String,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub yaw: f32,
    pub pitch: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct HomeRecord {
    pub id: i64,
    pub owner_uuid: String,
    pub name: String,
    pub pos: SavedPosition,
    pub created_at: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WarpRecord {
    pub id: i64,
    pub name: String,
    pub creator_uuid: String,
    pub creator_name: String,
    pub pos: SavedPosition,
    pub description: String,
    pub created_at: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayerRecord {
    pub uuid: String,
    pub last_name: String,
    pub updated_at: i64,
    pub ignoring_tpa: bool,
}

pub enum UpsertHomeResult {
    Created,
    Updated,
    LimitReached { max: usize },
    AlreadyExists,
}

pub enum UpsertWarpResult {
    Created,
    Updated,
    LimitReached { max: usize },
    AlreadyExists,
    NotOwner,
}

pub enum DeleteWarpResult {
    Deleted,
    NotFound,
    NotOwner,
}

pub fn now_epoch_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

pub fn now_epoch_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// Thread-safe single-file SQLite persistence (`data.db`) covering `players`, `homes`, `warps`, `cooldowns`.
pub struct Database {
    conn: Mutex<Connection>,
}

impl Database {
    pub fn open(path: &Path, wal_mode: bool) -> Result<Self, String> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create db dir {}: {e}", parent.display()))?;
        }
        let conn = Connection::open(path)
            .map_err(|e| format!("failed to open sqlite {}: {e}", path.display()))?;

        let pragmas = if wal_mode {
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA foreign_keys = ON;
             PRAGMA busy_timeout = 5000;
             PRAGMA temp_store = MEMORY;"
        } else {
            "PRAGMA journal_mode = DELETE;
             PRAGMA synchronous = NORMAL;
             PRAGMA foreign_keys = ON;
             PRAGMA busy_timeout = 5000;
             PRAGMA temp_store = MEMORY;"
        };
        conn.execute_batch(pragmas)
            .map_err(|e| format!("failed to configure sqlite pragmas: {e}"))?;

        let user_version: i32 = conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .map_err(|e| format!("failed to read sqlite user_version: {e}"))?;

        if user_version == 0 {
            Self::init_schema_v1(&conn)?;
        } else if user_version > SCHEMA_VERSION {
            return Err(format!(
                "unsupported sqlite schema version {user_version} > {SCHEMA_VERSION}"
            ));
        }

        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    fn init_schema_v1(conn: &Connection) -> Result<(), String> {
        conn.execute_batch(
            "BEGIN IMMEDIATE;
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
             COMMIT;",
        )
        .map_err(|e| format!("failed to initialize sqlite schema v1: {e}"))
    }

    pub fn schema_version(&self) -> Result<i32, String> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        conn.query_row("PRAGMA user_version", [], |row| row.get(0))
            .map_err(|e| format!("pragma user_version: {e}"))
    }

    pub fn checkpoint_wal(&self) {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
    }

    pub fn upsert_player(&self, uuid: u128, name: &str) -> Result<(), String> {
        let uuid_str = format_uuid(uuid);
        let now = now_epoch_secs();
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        conn.execute(
            "INSERT INTO players (uuid, last_name, updated_at)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(uuid) DO UPDATE SET
                 last_name  = excluded.last_name,
                 updated_at = excluded.updated_at",
            params![uuid_str, name, now],
        )
        .map_err(|e| format!("upsert_player: {e}"))?;
        Ok(())
    }

    pub fn find_player_by_name(&self, name: &str) -> Result<Option<PlayerRecord>, String> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        conn.query_row(
            "SELECT uuid, last_name, updated_at, ignoring_tpa
             FROM players
             WHERE last_name = ?1 COLLATE NOCASE
             ORDER BY updated_at DESC
             LIMIT 1",
            params![name],
            |row| {
                Ok(PlayerRecord {
                    uuid: row.get(0)?,
                    last_name: row.get(1)?,
                    updated_at: row.get(2)?,
                    ignoring_tpa: row.get::<_, i64>(3)? != 0,
                })
            },
        )
        .optional()
        .map_err(|e| format!("find_player_by_name: {e}"))
    }

    pub fn set_ignoring_tpa(&self, uuid: u128, ignoring: bool) -> Result<(), String> {
        let uuid_str = format_uuid(uuid);
        let now = now_epoch_secs();
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        conn.execute(
            "INSERT INTO players (uuid, last_name, ignoring_tpa, updated_at)
             VALUES (?1, '', ?2, ?3)
             ON CONFLICT(uuid) DO UPDATE SET
               ignoring_tpa = excluded.ignoring_tpa,
               updated_at = excluded.updated_at",
            params![uuid_str, i64::from(ignoring), now],
        )
        .map_err(|e| format!("set_ignoring_tpa: {e}"))?;
        Ok(())
    }

    pub fn is_ignoring_tpa(&self, uuid: u128) -> Result<bool, String> {
        let uuid_str = format_uuid(uuid);
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let val: Option<i64> = conn
            .query_row(
                "SELECT ignoring_tpa FROM players WHERE uuid = ?1",
                params![uuid_str],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| format!("is_ignoring_tpa: {e}"))?;
        Ok(val.unwrap_or(0) != 0)
    }

    pub fn set_last_position(&self, uuid: u128, pos: &SavedPosition) -> Result<(), String> {
        let uuid_str = format_uuid(uuid);
        let now = now_epoch_secs();
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        conn.execute(
            "INSERT INTO players (uuid, last_name, last_world, last_x, last_y, last_z, last_yaw, last_pitch, updated_at)
             VALUES (?7, '', ?1, ?2, ?3, ?4, ?5, ?6, ?8)
             ON CONFLICT(uuid) DO UPDATE SET
               last_world = excluded.last_world,
               last_x = excluded.last_x,
               last_y = excluded.last_y,
               last_z = excluded.last_z,
               last_yaw = excluded.last_yaw,
               last_pitch = excluded.last_pitch,
               updated_at = excluded.updated_at",
            params![
                pos.world,
                pos.x,
                pos.y,
                pos.z,
                f64::from(pos.yaw),
                f64::from(pos.pitch),
                uuid_str,
                now
            ],
        )
        .map_err(|e| format!("set_last_position: {e}"))?;
        Ok(())
    }

    pub fn get_last_position(&self, uuid: u128) -> Result<Option<SavedPosition>, String> {
        let uuid_str = format_uuid(uuid);
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        conn.query_row(
            "SELECT last_world, last_x, last_y, last_z, last_yaw, last_pitch
             FROM players WHERE uuid = ?1",
            params![uuid_str],
            |row| {
                let world: Option<String> = row.get(0)?;
                let x: Option<f64> = row.get(1)?;
                let y: Option<f64> = row.get(2)?;
                let z: Option<f64> = row.get(3)?;
                let yaw: Option<f64> = row.get(4)?;
                let pitch: Option<f64> = row.get(5)?;
                Ok(match (world, x, y, z, yaw, pitch) {
                    (Some(world), Some(x), Some(y), Some(z), Some(yaw), Some(pitch)) => {
                        Some(SavedPosition {
                            world,
                            x,
                            y,
                            z,
                            yaw: yaw as f32,
                            pitch: pitch as f32,
                        })
                    }
                    _ => None,
                })
            },
        )
        .optional()
        .map(Option::flatten)
        .map_err(|e| format!("get_last_position: {e}"))
    }

    pub fn list_homes(&self, owner_uuid: u128) -> Result<Vec<HomeRecord>, String> {
        let uuid_str = format_uuid(owner_uuid);
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let mut stmt = conn
            .prepare(
                "SELECT id, owner_uuid, name, world, x, y, z, yaw, pitch, created_at
                 FROM homes
                 WHERE owner_uuid = ?1
                 ORDER BY name COLLATE NOCASE ASC",
            )
            .map_err(|e| format!("list_homes prepare: {e}"))?;
        let rows = stmt
            .query_map(params![uuid_str], |row| {
                Ok(HomeRecord {
                    id: row.get(0)?,
                    owner_uuid: row.get(1)?,
                    name: row.get(2)?,
                    pos: SavedPosition {
                        world: row.get(3)?,
                        x: row.get(4)?,
                        y: row.get(5)?,
                        z: row.get(6)?,
                        yaw: row.get::<_, f64>(7)? as f32,
                        pitch: row.get::<_, f64>(8)? as f32,
                    },
                    created_at: row.get(9)?,
                })
            })
            .map_err(|e| format!("list_homes query: {e}"))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| format!("list_homes row: {e}"))?);
        }
        Ok(out)
    }

    pub fn get_home(
        &self,
        owner_uuid: u128,
        name: &str,
        case_insensitive: bool,
    ) -> Result<Option<HomeRecord>, String> {
        let uuid_str = format_uuid(owner_uuid);
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let sql = if case_insensitive {
            "SELECT id, owner_uuid, name, world, x, y, z, yaw, pitch, created_at
             FROM homes WHERE owner_uuid = ?1 AND name = ?2 COLLATE NOCASE LIMIT 1"
        } else {
            "SELECT id, owner_uuid, name, world, x, y, z, yaw, pitch, created_at
             FROM homes WHERE owner_uuid = ?1 AND name = ?2 COLLATE BINARY LIMIT 1"
        };
        conn.query_row(sql, params![uuid_str, name], |row| {
            Ok(HomeRecord {
                id: row.get(0)?,
                owner_uuid: row.get(1)?,
                name: row.get(2)?,
                pos: SavedPosition {
                    world: row.get(3)?,
                    x: row.get(4)?,
                    y: row.get(5)?,
                    z: row.get(6)?,
                    yaw: row.get::<_, f64>(7)? as f32,
                    pitch: row.get::<_, f64>(8)? as f32,
                },
                created_at: row.get(9)?,
            })
        })
        .optional()
        .map_err(|e| format!("get_home: {e}"))
    }

    pub fn upsert_home(
        &self,
        owner_uuid: u128,
        name: &str,
        pos: &SavedPosition,
        max_homes: Option<usize>,
        overwrite: bool,
        case_insensitive: bool,
    ) -> Result<UpsertHomeResult, String> {
        let uuid_str = format_uuid(owner_uuid);
        let now = now_epoch_secs();
        let mut conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let tx = conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(|e| format!("upsert_home tx: {e}"))?;

        let existing_id: Option<i64> = if case_insensitive {
            tx.query_row(
                "SELECT id FROM homes WHERE owner_uuid = ?1 AND name = ?2 COLLATE NOCASE LIMIT 1",
                params![uuid_str, name],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| format!("upsert_home lookup: {e}"))?
        } else {
            tx.query_row(
                "SELECT id FROM homes WHERE owner_uuid = ?1 AND name = ?2 COLLATE BINARY LIMIT 1",
                params![uuid_str, name],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| format!("upsert_home lookup: {e}"))?
        };

        if let Some(id) = existing_id {
            if !overwrite {
                return Ok(UpsertHomeResult::AlreadyExists);
            }
            tx.execute(
                "UPDATE homes SET name = ?1, world = ?2, x = ?3, y = ?4, z = ?5, yaw = ?6, pitch = ?7, created_at = ?8
                 WHERE id = ?9",
                params![
                    name,
                    pos.world,
                    pos.x,
                    pos.y,
                    pos.z,
                    f64::from(pos.yaw),
                    f64::from(pos.pitch),
                    now,
                    id
                ],
            )
            .map_err(|e| format!("upsert_home update: {e}"))?;
            tx.commit().map_err(|e| format!("upsert_home commit: {e}"))?;
            return Ok(UpsertHomeResult::Updated);
        }

        if let Some(max) = max_homes {
            let count: i64 = tx
                .query_row(
                    "SELECT COUNT(*) FROM homes WHERE owner_uuid = ?1",
                    params![uuid_str],
                    |r| r.get(0),
                )
                .map_err(|e| format!("upsert_home count: {e}"))?;
            if count as usize >= max {
                return Ok(UpsertHomeResult::LimitReached { max });
            }
        }

        tx.execute(
            "INSERT INTO homes (owner_uuid, name, world, x, y, z, yaw, pitch, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                uuid_str,
                name,
                pos.world,
                pos.x,
                pos.y,
                pos.z,
                f64::from(pos.yaw),
                f64::from(pos.pitch),
                now
            ],
        )
        .map_err(|e| format!("upsert_home insert: {e}"))?;
        tx.commit().map_err(|e| format!("upsert_home commit: {e}"))?;
        Ok(UpsertHomeResult::Created)
    }

    pub fn delete_home(
        &self,
        owner_uuid: u128,
        name: &str,
        case_insensitive: bool,
    ) -> Result<bool, String> {
        let uuid_str = format_uuid(owner_uuid);
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let sql = if case_insensitive {
            "DELETE FROM homes WHERE owner_uuid = ?1 AND name = ?2 COLLATE NOCASE"
        } else {
            "DELETE FROM homes WHERE owner_uuid = ?1 AND name = ?2 COLLATE BINARY"
        };
        let n = conn
            .execute(sql, params![uuid_str, name])
            .map_err(|e| format!("delete_home: {e}"))?;
        Ok(n > 0)
    }

    pub fn delete_all_homes(&self, owner_uuid: u128) -> Result<usize, String> {
        let uuid_str = format_uuid(owner_uuid);
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        conn.execute("DELETE FROM homes WHERE owner_uuid = ?1", params![uuid_str])
            .map_err(|e| format!("delete_all_homes: {e}"))
    }

    pub fn list_warps(&self) -> Result<Vec<WarpRecord>, String> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let mut stmt = conn
            .prepare(
                "SELECT w.id, w.name, w.creator_uuid, COALESCE(p.last_name, w.creator_uuid) AS creator_name,
                        w.world, w.x, w.y, w.z, w.yaw, w.pitch, w.description, w.created_at
                 FROM warps w
                 LEFT JOIN players p ON w.creator_uuid = p.uuid
                 ORDER BY w.name COLLATE NOCASE ASC",
            )
            .map_err(|e| format!("list_warps prepare: {e}"))?;
        let rows = stmt
            .query_map([], |row| {
                Ok(WarpRecord {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    creator_uuid: row.get(2)?,
                    creator_name: row.get(3)?,
                    pos: SavedPosition {
                        world: row.get(4)?,
                        x: row.get(5)?,
                        y: row.get(6)?,
                        z: row.get(7)?,
                        yaw: row.get::<_, f64>(8)? as f32,
                        pitch: row.get::<_, f64>(9)? as f32,
                    },
                    description: row.get(10)?,
                    created_at: row.get(11)?,
                })
            })
            .map_err(|e| format!("list_warps query: {e}"))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| format!("list_warps row: {e}"))?);
        }
        Ok(out)
    }

    pub fn get_warp(&self, name: &str, case_insensitive: bool) -> Result<Option<WarpRecord>, String> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let sql = if case_insensitive {
            "SELECT w.id, w.name, w.creator_uuid, COALESCE(p.last_name, w.creator_uuid) AS creator_name,
                    w.world, w.x, w.y, w.z, w.yaw, w.pitch, w.description, w.created_at
             FROM warps w
             LEFT JOIN players p ON w.creator_uuid = p.uuid
             WHERE w.name = ?1 COLLATE NOCASE LIMIT 1"
        } else {
            "SELECT w.id, w.name, w.creator_uuid, COALESCE(p.last_name, w.creator_uuid) AS creator_name,
                    w.world, w.x, w.y, w.z, w.yaw, w.pitch, w.description, w.created_at
             FROM warps w
             LEFT JOIN players p ON w.creator_uuid = p.uuid
             WHERE w.name = ?1 COLLATE BINARY LIMIT 1"
        };
        conn.query_row(sql, params![name], |row| {
            Ok(WarpRecord {
                id: row.get(0)?,
                name: row.get(1)?,
                creator_uuid: row.get(2)?,
                creator_name: row.get(3)?,
                pos: SavedPosition {
                    world: row.get(4)?,
                    x: row.get(5)?,
                    y: row.get(6)?,
                    z: row.get(7)?,
                    yaw: row.get::<_, f64>(8)? as f32,
                    pitch: row.get::<_, f64>(9)? as f32,
                },
                description: row.get(10)?,
                created_at: row.get(11)?,
            })
        })
        .optional()
        .map_err(|e| format!("get_warp: {e}"))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn upsert_warp(
        &self,
        creator_uuid: u128,
        name: &str,
        pos: &SavedPosition,
        description: Option<&str>,
        max_per_player: Option<usize>,
        overwrite: bool,
        can_edit_any: bool,
        case_insensitive: bool,
    ) -> Result<UpsertWarpResult, String> {
        let uuid_str = format_uuid(creator_uuid);
        let now = now_epoch_secs();
        let mut conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let tx = conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(|e| format!("upsert_warp tx: {e}"))?;

        let existing: Option<(i64, String)> = if case_insensitive {
            tx.query_row(
                "SELECT id, creator_uuid FROM warps WHERE name = ?1 COLLATE NOCASE LIMIT 1",
                params![name],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|e| format!("upsert_warp lookup: {e}"))?
        } else {
            tx.query_row(
                "SELECT id, creator_uuid FROM warps WHERE name = ?1 COLLATE BINARY LIMIT 1",
                params![name],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|e| format!("upsert_warp lookup: {e}"))?
        };

        if let Some((id, existing_owner)) = existing {
            if !can_edit_any && existing_owner != uuid_str {
                return Ok(UpsertWarpResult::NotOwner);
            }
            if !overwrite {
                return Ok(UpsertWarpResult::AlreadyExists);
            }
            match description {
                Some(desc) => {
                    tx.execute(
                        "UPDATE warps SET name = ?1, world = ?2, x = ?3, y = ?4, z = ?5, yaw = ?6, pitch = ?7, description = ?8
                         WHERE id = ?9",
                        params![
                            name,
                            pos.world,
                            pos.x,
                            pos.y,
                            pos.z,
                            f64::from(pos.yaw),
                            f64::from(pos.pitch),
                            desc,
                            id
                        ],
                    )
                }
                None => {
                    tx.execute(
                        "UPDATE warps SET name = ?1, world = ?2, x = ?3, y = ?4, z = ?5, yaw = ?6, pitch = ?7
                         WHERE id = ?8",
                        params![
                            name,
                            pos.world,
                            pos.x,
                            pos.y,
                            pos.z,
                            f64::from(pos.yaw),
                            f64::from(pos.pitch),
                            id
                        ],
                    )
                }
            }
            .map_err(|e| format!("upsert_warp update: {e}"))?;
            tx.commit().map_err(|e| format!("upsert_warp commit: {e}"))?;
            return Ok(UpsertWarpResult::Updated);
        }

        if let Some(max) = max_per_player {
            let count: i64 = tx
                .query_row(
                    "SELECT COUNT(*) FROM warps WHERE creator_uuid = ?1",
                    params![uuid_str],
                    |r| r.get(0),
                )
                .map_err(|e| format!("upsert_warp count: {e}"))?;
            if count as usize >= max {
                return Ok(UpsertWarpResult::LimitReached { max });
            }
        }

        tx.execute(
            "INSERT INTO warps (name, creator_uuid, world, x, y, z, yaw, pitch, description, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                name,
                uuid_str,
                pos.world,
                pos.x,
                pos.y,
                pos.z,
                f64::from(pos.yaw),
                f64::from(pos.pitch),
                description.unwrap_or(""),
                now
            ],
        )
        .map_err(|e| format!("upsert_warp insert: {e}"))?;
        tx.commit().map_err(|e| format!("upsert_warp commit: {e}"))?;
        Ok(UpsertWarpResult::Created)
    }

    pub fn update_warp_description(
        &self,
        caller_uuid: u128,
        name: &str,
        description: &str,
        can_edit_any: bool,
        case_insensitive: bool,
    ) -> Result<DeleteWarpResult, String> {
        let uuid_str = format_uuid(caller_uuid);
        let mut conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let tx = conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(|e| format!("update_warp_description tx: {e}"))?;
        let existing: Option<(i64, String)> = if case_insensitive {
            tx.query_row(
                "SELECT id, creator_uuid FROM warps WHERE name = ?1 COLLATE NOCASE LIMIT 1",
                params![name],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|e| format!("update_warp_description lookup: {e}"))?
        } else {
            tx.query_row(
                "SELECT id, creator_uuid FROM warps WHERE name = ?1 COLLATE BINARY LIMIT 1",
                params![name],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|e| format!("update_warp_description lookup: {e}"))?
        };
        let Some((id, owner)) = existing else {
            return Ok(DeleteWarpResult::NotFound);
        };
        if !can_edit_any && owner != uuid_str {
            return Ok(DeleteWarpResult::NotOwner);
        }
        tx.execute(
            "UPDATE warps SET description = ?1 WHERE id = ?2",
            params![description, id],
        )
        .map_err(|e| format!("update_warp_description update: {e}"))?;
        tx.commit()
            .map_err(|e| format!("update_warp_description commit: {e}"))?;
        Ok(DeleteWarpResult::Deleted)
    }

    pub fn delete_warp(
        &self,
        caller_uuid: u128,
        name: &str,
        can_delete_any: bool,
        case_insensitive: bool,
    ) -> Result<DeleteWarpResult, String> {
        let uuid_str = format_uuid(caller_uuid);
        let mut conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let tx = conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(|e| format!("delete_warp tx: {e}"))?;
        let existing: Option<(i64, String)> = if case_insensitive {
            tx.query_row(
                "SELECT id, creator_uuid FROM warps WHERE name = ?1 COLLATE NOCASE LIMIT 1",
                params![name],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|e| format!("delete_warp lookup: {e}"))?
        } else {
            tx.query_row(
                "SELECT id, creator_uuid FROM warps WHERE name = ?1 COLLATE BINARY LIMIT 1",
                params![name],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|e| format!("delete_warp lookup: {e}"))?
        };
        let Some((id, owner)) = existing else {
            return Ok(DeleteWarpResult::NotFound);
        };
        if !can_delete_any && owner != uuid_str {
            return Ok(DeleteWarpResult::NotOwner);
        }
        tx.execute("DELETE FROM warps WHERE id = ?1", params![id])
            .map_err(|e| format!("delete_warp delete: {e}"))?;
        tx.commit().map_err(|e| format!("delete_warp commit: {e}"))?;
        Ok(DeleteWarpResult::Deleted)
    }

    pub fn delete_all_warps(&self) -> Result<usize, String> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        conn.execute("DELETE FROM warps", [])
            .map_err(|e| format!("delete_all_warps: {e}"))
    }

    pub fn get_cooldown_remaining_ms(
        &self,
        player_uuid: u128,
        action_type: &str,
    ) -> Result<i64, String> {
        let uuid_str = format_uuid(player_uuid);
        let now = now_epoch_millis();
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let expires: Option<i64> = conn
            .query_row(
                "SELECT expires_at FROM cooldowns
                 WHERE player_uuid = ?1 AND action_type = ?2 AND expires_at > ?3",
                params![uuid_str, action_type, now],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| format!("get_cooldown_remaining_ms: {e}"))?;
        Ok(expires.map_or(0, |e| (e - now).max(0)))
    }

    pub fn set_cooldown(
        &self,
        player_uuid: u128,
        action_type: &str,
        duration_secs: u64,
    ) -> Result<(), String> {
        if duration_secs == 0 {
            return Ok(());
        }
        let uuid_str = format_uuid(player_uuid);
        let expires_at = now_epoch_millis().saturating_add(i64::try_from(duration_secs).unwrap_or(i64::MAX).saturating_mul(1000));
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        conn.execute(
            "INSERT INTO cooldowns (player_uuid, action_type, expires_at)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(player_uuid, action_type) DO UPDATE SET
                 expires_at = excluded.expires_at",
            params![uuid_str, action_type, expires_at],
        )
        .map_err(|e| format!("set_cooldown: {e}"))?;
        Ok(())
    }

    pub fn purge_expired_cooldowns(&self) -> Result<usize, String> {
        let now = now_epoch_millis();
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        conn.execute("DELETE FROM cooldowns WHERE expires_at <= ?1", params![now])
            .map_err(|e| format!("purge_expired_cooldowns: {e}"))
    }
}

/// Zero-SQL in-memory cache of warp metadata and online players' home names for fast tab completion.
#[derive(Default)]
pub struct PositionCache {
    warps: RwLock<BTreeMap<String, String>>, // lowercase or canonical name -> creator_uuid string
    homes: RwLock<HashMap<u128, Vec<String>>>,
}

impl PositionCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reload_warps(&self, db: &Database) {
        if let Ok(warps) = db.list_warps() {
            let mut map = BTreeMap::new();
            for w in warps {
                map.insert(w.name, w.creator_uuid);
            }
            *self.warps.write().unwrap_or_else(|e| e.into_inner()) = map;
        }
    }

    pub fn refresh_player_homes(&self, db: &Database, uuid: u128) {
        if let Ok(homes) = db.list_homes(uuid) {
            let names: Vec<String> = homes.into_iter().map(|h| h.name).collect();
            self.homes
                .write()
                .unwrap_or_else(|e| e.into_inner())
                .insert(uuid, names);
        }
    }

    pub fn drop_player_homes(&self, uuid: u128) {
        self.homes
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&uuid);
    }

    pub fn home_names(&self, uuid: u128) -> Vec<String> {
        self.homes
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(&uuid)
            .cloned()
            .unwrap_or_default()
    }

    pub fn warp_count(&self) -> usize {
        self.warps
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .len()
    }

    pub fn all_warp_names(&self) -> Vec<String> {
        self.warps
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .keys()
            .cloned()
            .collect()
    }

    pub fn owned_warp_names(&self, uuid: u128) -> Vec<String> {
        let uuid_str = format_uuid(uuid);
        self.warps
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|(_, owner)| *owner == &uuid_str)
            .map(|(name, _)| name.clone())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::crypto::random_uuid;

    fn temp_db() -> std::path::PathBuf {
        std::env::temp_dir().join(format!("akai_db_{:032x}.db", random_uuid()))
    }

    #[test]
    fn sqlite_schema_homes_warps_cooldowns_round_trip() {
        let path = temp_db();
        let db = Database::open(&path, true).expect("open sqlite");
        assert_eq!(db.schema_version().unwrap(), 1);

        let alice = 0x1111_2222_3333_4444_5555_6666_7777_8888_u128;
        let bob = 0xaaaa_bbbb_cccc_dddd_eeee_ffff_0000_1111_u128;
        db.upsert_player(alice, "Alice").unwrap();
        db.upsert_player(bob, "Bob").unwrap();

        assert_eq!(
            db.find_player_by_name("alice").unwrap().unwrap().last_name,
            "Alice"
        );

        let pos1 = SavedPosition {
            world: "minecraft:overworld".to_string(),
            x: 10.5,
            y: 64.0,
            z: -20.5,
            yaw: 90.0,
            pitch: 0.0,
        };

        // Underscore exact match check (guard against LIKE '_' wildcard bug!)
        assert!(matches!(
            db.upsert_home(alice, "my_base", &pos1, Some(2), true, true)
                .unwrap(),
            UpsertHomeResult::Created
        ));
        assert!(db.get_home(alice, "myXbase", true).unwrap().is_none());
        assert!(db.get_home(alice, "MY_BASE", true).unwrap().is_some());

        assert!(matches!(
            db.upsert_home(alice, "nether", &pos1, Some(2), true, true)
                .unwrap(),
            UpsertHomeResult::Created
        ));
        assert!(matches!(
            db.upsert_home(alice, "third", &pos1, Some(2), true, true)
                .unwrap(),
            UpsertHomeResult::LimitReached { max: 2 }
        ));
        // Overwriting existing does not hit limit.
        assert!(matches!(
            db.upsert_home(alice, "my_base", &pos1, Some(2), true, true)
                .unwrap(),
            UpsertHomeResult::Updated
        ));

        // Public warps: Bob cannot delete Alice's warp unless can_delete_any = true.
        assert!(matches!(
            db.upsert_warp(alice, "spawn_plaza", &pos1, Some("Main hub"), Some(3), true, false, true)
                .unwrap(),
            UpsertWarpResult::Created
        ));
        assert!(matches!(
            db.delete_warp(bob, "spawn_plaza", false, true).unwrap(),
            DeleteWarpResult::NotOwner
        ));
        let listed = db.list_warps().unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].creator_name, "Alice");
        assert_eq!(listed[0].description, "Main hub");

        assert!(matches!(
            db.update_warp_description(alice, "SPAWN_PLAZA", "Updated desc", false, true)
                .unwrap(),
            DeleteWarpResult::Deleted
        ));
        assert_eq!(
            db.get_warp("spawn_plaza", true)
                .unwrap()
                .unwrap()
                .description,
            "Updated desc"
        );
        assert!(matches!(
            db.delete_warp(bob, "spawn_plaza", true, true).unwrap(),
            DeleteWarpResult::Deleted
        ));

        // Cooldowns upsert + remaining
        db.set_cooldown(alice, "rtp", 30).unwrap();
        let rem = db.get_cooldown_remaining_ms(alice, "rtp").unwrap();
        assert!(rem > 20_000 && rem <= 30_000);

        let _ = fs::remove_file(&path);
        let _ = fs::remove_file(path.with_extension("db-wal"));
        let _ = fs::remove_file(path.with_extension("db-shm"));
    }
}
