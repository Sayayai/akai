use std::fs;
use std::path::Path;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use super::types::{
    AccessMode, BlockCoord, CraftType, Facing, FilterMode, ItemKey, MatchOption,
    NetworkMachineData, NodeType, StoredItemStack, TransferDirection, WorkMode,
};

pub const SCHEMA_VERSION: i32 = 1;

pub fn now_epoch_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

fn effective_timestamp(ts: i64) -> i64 {
    if ts > 0 { ts } else { now_epoch_secs() }
}

fn enum_to_str<T: Serialize>(value: &T) -> Result<String, String> {
    match serde_json::to_value(value).map_err(|e| format!("serialize enum: {e}"))? {
        serde_json::Value::String(s) => Ok(s),
        other => Err(format!("expected string enum representation, got {other}")),
    }
}

fn enum_from_str<T: DeserializeOwned>(s: &str) -> Result<T, String> {
    serde_json::from_value(serde_json::Value::String(s.to_string()))
        .map_err(|e| format!("deserialize enum '{s}': {e}"))
}

fn to_json<T: Serialize>(value: &T, label: &str) -> Result<String, String> {
    serde_json::to_string(value).map_err(|e| format!("serialize {label}: {e}"))
}

fn from_json<T: DeserializeOwned>(raw: &str, label: &str) -> Result<T, String> {
    serde_json::from_str(raw).map_err(|e| format!("deserialize {label}: {e}"))
}

/// Persisted state of a Quantum Storage block (`ne_quantum_storage`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuantumStorageRecord {
    pub coord: BlockCoord,
    pub item_key: Option<ItemKey>,
    pub amount: i64,
    pub limit_amount: i64,
    pub void_excess: bool,
    pub locked: bool,
    pub supports_custom_max: bool,
    pub updated_at: i64,
}

/// Persisted state of a Networks Drawer unit (`ne_drawers`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DrawerRecord {
    pub drawer_id: String,
    pub coord: BlockCoord,
    pub tier: i32,
    pub size_type: i32,
    pub max_each: i64,
    pub void_excess: bool,
    pub locked: bool,
    pub slots: Vec<Option<StoredItemStack>>,
    pub updated_at: i64,
}

/// Persisted state of a CellNet storage cell (`ne_cells`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CellRecord {
    pub cell_uuid: String,
    pub tier: i32,
    pub max_types: i32,
    pub max_total_amount: i64,
    pub void_excess: bool,
    pub owner_uuid: Option<String>,
    pub items: Vec<StoredItemStack>,
    pub updated_at: i64,
}

/// Persisted state of a CellDrive or EnderDrive block (`ne_drives`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DriveRecord {
    pub coord: BlockCoord,
    pub drive_type: String,
    pub owner_uuid: Option<String>,
    pub channel_id: Option<String>,
    pub cell_uuids: Vec<Option<String>>,
    pub whitelist: Vec<ItemKey>,
    pub updated_at: i64,
}

/// Persisted state of a shared EnderDrive channel (`ne_ender_channels`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnderChannelRecord {
    pub channel_id: String,
    pub owner_uuid: Option<String>,
    pub name: String,
    pub cell_uuids: Vec<Option<String>>,
    pub whitelist: Vec<ItemKey>,
    pub updated_at: i64,
}

/// Persisted state of a crafting blueprint (`ne_blueprints`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlueprintRecord {
    pub blueprint_id: String,
    pub craft_type: CraftType,
    pub inputs: Vec<Option<ItemKey>>,
    pub output: Option<StoredItemStack>,
    pub updated_at: i64,
}

/// Entry from the write-ahead audit/journal log (`ne_journal`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct JournalRecord {
    pub id: i64,
    pub op: String,
    pub target_key: String,
    pub payload_json: String,
    pub created_at: i64,
}

/// Row counts and schema metadata across all NetworksExpansion tables.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DatabaseStats {
    pub schema_version: i32,
    pub blocks: i64,
    pub quantum_storage: i64,
    pub drawers: i64,
    pub cells: i64,
    pub drives: i64,
    pub ender_channels: i64,
    pub wireless_links: i64,
    pub chain_bindings: i64,
    pub blueprints: i64,
    pub journal_entries: i64,
}

/// Thread-safe SQLite persistence layer for NetworksExpansion machines, storage, links, and journal.
pub struct NetworksDatabase {
    conn: Mutex<Connection>,
}

impl NetworksDatabase {
    /// Opens (or creates) a SQLite database at `path` with WAL mode enabled.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, String> {
        let path = path.as_ref();
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create db dir {}: {e}", parent.display()))?;
        }
        let conn = Connection::open(path)
            .map_err(|e| format!("failed to open sqlite {}: {e}", path.display()))?;
        Self::configure_and_init(conn, true)
    }

    /// Opens an ephemeral in-memory SQLite database (ideal for unit tests).
    pub fn open_in_memory() -> Result<Self, String> {
        let conn = Connection::open_in_memory()
            .map_err(|e| format!("failed to open in-memory sqlite: {e}"))?;
        Self::configure_and_init(conn, false)
    }

    fn configure_and_init(conn: Connection, wal_mode: bool) -> Result<Self, String> {
        let pragmas = if wal_mode {
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA foreign_keys = ON;
             PRAGMA busy_timeout = 5000;"
        } else {
            "PRAGMA synchronous = NORMAL;
             PRAGMA foreign_keys = ON;
             PRAGMA busy_timeout = 5000;"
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
                "unsupported networks sqlite schema version {user_version} > {SCHEMA_VERSION}"
            ));
        }

        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    fn init_schema_v1(conn: &Connection) -> Result<(), String> {
        conn.execute_batch(
            "BEGIN IMMEDIATE;

             CREATE TABLE IF NOT EXISTS ne_blocks (
                 dim             TEXT    NOT NULL,
                 x               INTEGER NOT NULL,
                 y               INTEGER NOT NULL,
                 z               INTEGER NOT NULL,
                 item_id         TEXT    NOT NULL,
                 node_type       TEXT    NOT NULL,
                 owner_uuid      TEXT,
                 facing          TEXT    NOT NULL,
                 filter_mode     TEXT    NOT NULL,
                 match_option    TEXT    NOT NULL,
                 access_mode     TEXT    NOT NULL,
                 template_json   TEXT    NOT NULL,
                 max_distance    INTEGER NOT NULL,
                 tick_interval   INTEGER NOT NULL,
                 power_stored    INTEGER NOT NULL,
                 power_capacity  INTEGER NOT NULL,
                 power_rate      INTEGER NOT NULL,
                 custom_amount   INTEGER NOT NULL,
                 transport_mode  TEXT    NOT NULL,
                 work_mode       TEXT    NOT NULL,
                 extra_json      TEXT    NOT NULL,
                 updated_at      INTEGER NOT NULL,
                 PRIMARY KEY (dim, x, y, z)
             ) STRICT;
             CREATE INDEX IF NOT EXISTS idx_ne_blocks_node_type
                 ON ne_blocks (node_type);
             CREATE INDEX IF NOT EXISTS idx_ne_blocks_owner
                 ON ne_blocks (owner_uuid);

             CREATE TABLE IF NOT EXISTS ne_quantum_storage (
                 dim                 TEXT    NOT NULL,
                 x                   INTEGER NOT NULL,
                 y                   INTEGER NOT NULL,
                 z                   INTEGER NOT NULL,
                 item_key_json       TEXT,
                 amount              INTEGER NOT NULL DEFAULT 0,
                 limit_amount        INTEGER NOT NULL,
                 void_excess         INTEGER NOT NULL DEFAULT 0,
                 locked              INTEGER NOT NULL DEFAULT 0,
                 supports_custom_max INTEGER NOT NULL DEFAULT 0,
                 updated_at          INTEGER NOT NULL,
                 PRIMARY KEY (dim, x, y, z)
             ) STRICT;

             CREATE TABLE IF NOT EXISTS ne_drawers (
                 drawer_id    TEXT    PRIMARY KEY,
                 dim          TEXT    NOT NULL,
                 x            INTEGER NOT NULL,
                 y            INTEGER NOT NULL,
                 z            INTEGER NOT NULL,
                 tier         INTEGER NOT NULL,
                 size_type    INTEGER NOT NULL,
                 max_each     INTEGER NOT NULL,
                 void_excess  INTEGER NOT NULL DEFAULT 0,
                 locked       INTEGER NOT NULL DEFAULT 0,
                 slots_json   TEXT    NOT NULL,
                 updated_at   INTEGER NOT NULL,
                 UNIQUE (dim, x, y, z)
             ) STRICT;

             CREATE TABLE IF NOT EXISTS ne_cells (
                 cell_uuid        TEXT    PRIMARY KEY,
                 tier             INTEGER NOT NULL,
                 max_types        INTEGER NOT NULL,
                 max_total_amount INTEGER NOT NULL,
                 void_excess      INTEGER NOT NULL DEFAULT 0,
                 owner_uuid       TEXT,
                 items_json       TEXT    NOT NULL,
                 updated_at       INTEGER NOT NULL
             ) STRICT;
             CREATE INDEX IF NOT EXISTS idx_ne_cells_owner
                 ON ne_cells (owner_uuid);

             CREATE TABLE IF NOT EXISTS ne_drives (
                 dim             TEXT    NOT NULL,
                 x               INTEGER NOT NULL,
                 y               INTEGER NOT NULL,
                 z               INTEGER NOT NULL,
                 drive_type      TEXT    NOT NULL,
                 owner_uuid      TEXT,
                 channel_id      TEXT,
                 cell_uuids_json TEXT    NOT NULL,
                 whitelist_json  TEXT    NOT NULL,
                 updated_at      INTEGER NOT NULL,
                 PRIMARY KEY (dim, x, y, z)
             ) STRICT;
             CREATE INDEX IF NOT EXISTS idx_ne_drives_channel
                 ON ne_drives (channel_id);

             CREATE TABLE IF NOT EXISTS ne_ender_channels (
                 channel_id      TEXT    PRIMARY KEY,
                 owner_uuid      TEXT,
                 name            TEXT    NOT NULL,
                 cell_uuids_json TEXT    NOT NULL,
                 whitelist_json  TEXT    NOT NULL,
                 updated_at      INTEGER NOT NULL
             ) STRICT;
             CREATE INDEX IF NOT EXISTS idx_ne_ender_channels_owner
                 ON ne_ender_channels (owner_uuid);

             CREATE TABLE IF NOT EXISTS ne_wireless_links (
                 tx_dim TEXT    NOT NULL,
                 tx_x   INTEGER NOT NULL,
                 tx_y   INTEGER NOT NULL,
                 tx_z   INTEGER NOT NULL,
                 rx_dim TEXT    NOT NULL,
                 rx_x   INTEGER NOT NULL,
                 rx_y   INTEGER NOT NULL,
                 rx_z   INTEGER NOT NULL,
                 PRIMARY KEY (tx_dim, tx_x, tx_y, tx_z)
             ) STRICT;
             CREATE INDEX IF NOT EXISTS idx_ne_wireless_rx
                 ON ne_wireless_links (rx_dim, rx_x, rx_y, rx_z);

             CREATE TABLE IF NOT EXISTS ne_chain_bindings (
                 src_dim      TEXT    NOT NULL,
                 src_x        INTEGER NOT NULL,
                 src_y        INTEGER NOT NULL,
                 src_z        INTEGER NOT NULL,
                 targets_json TEXT    NOT NULL,
                 PRIMARY KEY (src_dim, src_x, src_y, src_z)
             ) STRICT;

             CREATE TABLE IF NOT EXISTS ne_blueprints (
                 blueprint_id TEXT    PRIMARY KEY,
                 craft_type   TEXT    NOT NULL,
                 inputs_json  TEXT    NOT NULL,
                 output_json  TEXT,
                 updated_at   INTEGER NOT NULL
             ) STRICT;

             CREATE TABLE IF NOT EXISTS ne_journal (
                 id           INTEGER PRIMARY KEY AUTOINCREMENT,
                 op           TEXT    NOT NULL,
                 target_key   TEXT    NOT NULL,
                 payload_json TEXT    NOT NULL,
                 created_at   INTEGER NOT NULL
             ) STRICT;
             CREATE INDEX IF NOT EXISTS idx_ne_journal_created_at
                 ON ne_journal (created_at);

             PRAGMA user_version = 1;
             COMMIT;",
        )
        .map_err(|e| format!("failed to initialize networks sqlite schema v1: {e}"))
    }

    pub fn schema_version(&self) -> Result<i32, String> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        conn.query_row("PRAGMA user_version", [], |row| row.get(0))
            .map_err(|e| format!("pragma user_version: {e}"))
    }

    /// Runs a closure inside an atomic SQLite transaction.
    pub fn with_transaction<F, T>(&self, f: F) -> Result<T, String>
    where
        F: FnOnce(&Transaction<'_>) -> Result<T, String>,
    {
        let mut conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let tx = conn
            .transaction()
            .map_err(|e| format!("begin transaction: {e}"))?;
        let result = f(&tx)?;
        tx.commit().map_err(|e| format!("commit transaction: {e}"))?;
        Ok(result)
    }

    // -------------------------------------------------------------------------
    // 1. ne_blocks
    // -------------------------------------------------------------------------

    pub fn upsert_block(&self, data: &NetworkMachineData) -> Result<(), String> {
        let node_type = enum_to_str(&data.node_type)?;
        let facing = enum_to_str(&data.facing)?;
        let filter_mode = enum_to_str(&data.filter_mode)?;
        let match_option = enum_to_str(&data.match_option)?;
        let access_mode = enum_to_str(&data.access_mode)?;
        let template_json = to_json(&data.template_items, "template_items")?;
        let transport_mode = enum_to_str(&data.transport_mode)?;
        let work_mode = enum_to_str(&data.work_mode)?;
        let extra_json = to_json(&data.extra, "extra")?;
        let updated_at = now_epoch_secs();

        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        conn.execute(
            "INSERT INTO ne_blocks (
                 dim, x, y, z, item_id, node_type, owner_uuid, facing,
                 filter_mode, match_option, access_mode, template_json,
                 max_distance, tick_interval, power_stored, power_capacity,
                 power_rate, custom_amount, transport_mode, work_mode,
                 extra_json, updated_at
             )
             VALUES (
                 ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8,
                 ?9, ?10, ?11, ?12,
                 ?13, ?14, ?15, ?16,
                 ?17, ?18, ?19, ?20,
                 ?21, ?22
             )
             ON CONFLICT(dim, x, y, z) DO UPDATE SET
                 item_id        = excluded.item_id,
                 node_type      = excluded.node_type,
                 owner_uuid     = excluded.owner_uuid,
                 facing         = excluded.facing,
                 filter_mode    = excluded.filter_mode,
                 match_option   = excluded.match_option,
                 access_mode    = excluded.access_mode,
                 template_json  = excluded.template_json,
                 max_distance   = excluded.max_distance,
                 tick_interval  = excluded.tick_interval,
                 power_stored   = excluded.power_stored,
                 power_capacity = excluded.power_capacity,
                 power_rate     = excluded.power_rate,
                 custom_amount  = excluded.custom_amount,
                 transport_mode = excluded.transport_mode,
                 work_mode      = excluded.work_mode,
                 extra_json     = excluded.extra_json,
                 updated_at     = excluded.updated_at",
            params![
                data.coord.dim,
                data.coord.x,
                data.coord.y,
                data.coord.z,
                data.item_id,
                node_type,
                data.owner_uuid,
                facing,
                filter_mode,
                match_option,
                access_mode,
                template_json,
                data.max_distance,
                i64::from(data.tick_interval),
                data.power_stored,
                data.power_capacity,
                data.power_rate,
                data.custom_amount,
                transport_mode,
                work_mode,
                extra_json,
                updated_at,
            ],
        )
        .map_err(|e| format!("upsert_block: {e}"))?;
        Ok(())
    }

    pub fn get_block(&self, coord: &BlockCoord) -> Result<Option<NetworkMachineData>, String> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let raw = conn
            .query_row(
                "SELECT dim, x, y, z, item_id, node_type, owner_uuid, facing,
                        filter_mode, match_option, access_mode, template_json,
                        max_distance, tick_interval, power_stored, power_capacity,
                        power_rate, custom_amount, transport_mode, work_mode,
                        extra_json
                 FROM ne_blocks
                 WHERE dim = ?1 AND x = ?2 AND y = ?3 AND z = ?4",
                params![coord.dim, coord.x, coord.y, coord.z],
                Self::extract_block_row,
            )
            .optional()
            .map_err(|e| format!("get_block: {e}"))?;
        raw.map(Self::decode_block_row).transpose()
    }

    pub fn delete_block(&self, coord: &BlockCoord) -> Result<bool, String> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let n = conn
            .execute(
                "DELETE FROM ne_blocks WHERE dim = ?1 AND x = ?2 AND y = ?3 AND z = ?4",
                params![coord.dim, coord.x, coord.y, coord.z],
            )
            .map_err(|e| format!("delete_block: {e}"))?;
        Ok(n > 0)
    }

    pub fn load_all_blocks(&self) -> Result<Vec<NetworkMachineData>, String> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let mut stmt = conn
            .prepare(
                "SELECT dim, x, y, z, item_id, node_type, owner_uuid, facing,
                        filter_mode, match_option, access_mode, template_json,
                        max_distance, tick_interval, power_stored, power_capacity,
                        power_rate, custom_amount, transport_mode, work_mode,
                        extra_json
                 FROM ne_blocks
                 ORDER BY dim, x, y, z",
            )
            .map_err(|e| format!("load_all_blocks prepare: {e}"))?;
        let rows = stmt
            .query_map([], Self::extract_block_row)
            .map_err(|e| format!("load_all_blocks query: {e}"))?;
        let mut out = Vec::new();
        for r in rows {
            let raw = r.map_err(|e| format!("load_all_blocks row: {e}"))?;
            out.push(Self::decode_block_row(raw)?);
        }
        Ok(out)
    }

    fn extract_block_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<RawBlockRow> {
        Ok(RawBlockRow {
            dim: row.get(0)?,
            x: row.get(1)?,
            y: row.get(2)?,
            z: row.get(3)?,
            item_id: row.get(4)?,
            node_type: row.get(5)?,
            owner_uuid: row.get(6)?,
            facing: row.get(7)?,
            filter_mode: row.get(8)?,
            match_option: row.get(9)?,
            access_mode: row.get(10)?,
            template_json: row.get(11)?,
            max_distance: row.get(12)?,
            tick_interval: row.get(13)?,
            power_stored: row.get(14)?,
            power_capacity: row.get(15)?,
            power_rate: row.get(16)?,
            custom_amount: row.get(17)?,
            transport_mode: row.get(18)?,
            work_mode: row.get(19)?,
            extra_json: row.get(20)?,
        })
    }

    fn decode_block_row(raw: RawBlockRow) -> Result<NetworkMachineData, String> {
        let node_type: NodeType = enum_from_str(&raw.node_type)?;
        let facing: Facing = enum_from_str(&raw.facing)?;
        let filter_mode: FilterMode = enum_from_str(&raw.filter_mode)?;
        let match_option: MatchOption = enum_from_str(&raw.match_option)?;
        let access_mode: AccessMode = enum_from_str(&raw.access_mode)?;
        let template_items: Vec<Option<ItemKey>> =
            from_json(&raw.template_json, "template_json")?;
        let transport_mode: TransferDirection = enum_from_str(&raw.transport_mode)?;
        let work_mode: WorkMode = enum_from_str(&raw.work_mode)?;
        let extra: serde_json::Value = from_json(&raw.extra_json, "extra_json")?;
        let tick_interval = u32::try_from(raw.tick_interval.max(0)).unwrap_or(u32::MAX);

        Ok(NetworkMachineData {
            coord: BlockCoord::new(raw.dim, raw.x, raw.y, raw.z),
            item_id: raw.item_id,
            node_type,
            owner_uuid: raw.owner_uuid,
            facing,
            filter_mode,
            match_option,
            access_mode,
            template_items,
            max_distance: raw.max_distance,
            tick_interval,
            tick_counter: 0,
            power_stored: raw.power_stored,
            power_capacity: raw.power_capacity,
            power_rate: raw.power_rate,
            custom_amount: raw.custom_amount,
            transport_mode,
            work_mode,
            extra,
        })
    }

    // -------------------------------------------------------------------------
    // 2. ne_quantum_storage
    // -------------------------------------------------------------------------

    pub fn upsert_quantum(&self, record: &QuantumStorageRecord) -> Result<(), String> {
        let item_key_json = record
            .item_key
            .as_ref()
            .map(|k| to_json(k, "item_key"))
            .transpose()?;
        let updated_at = effective_timestamp(record.updated_at);
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        conn.execute(
            "INSERT INTO ne_quantum_storage (
                 dim, x, y, z, item_key_json, amount, limit_amount,
                 void_excess, locked, supports_custom_max, updated_at
             )
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
             ON CONFLICT(dim, x, y, z) DO UPDATE SET
                 item_key_json       = excluded.item_key_json,
                 amount              = excluded.amount,
                 limit_amount        = excluded.limit_amount,
                 void_excess         = excluded.void_excess,
                 locked              = excluded.locked,
                 supports_custom_max = excluded.supports_custom_max,
                 updated_at          = excluded.updated_at",
            params![
                record.coord.dim,
                record.coord.x,
                record.coord.y,
                record.coord.z,
                item_key_json,
                record.amount,
                record.limit_amount,
                i64::from(record.void_excess),
                i64::from(record.locked),
                i64::from(record.supports_custom_max),
                updated_at,
            ],
        )
        .map_err(|e| format!("upsert_quantum: {e}"))?;
        Ok(())
    }

    pub fn get_quantum(&self, coord: &BlockCoord) -> Result<Option<QuantumStorageRecord>, String> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let raw = conn
            .query_row(
                "SELECT dim, x, y, z, item_key_json, amount, limit_amount,
                        void_excess, locked, supports_custom_max, updated_at
                 FROM ne_quantum_storage
                 WHERE dim = ?1 AND x = ?2 AND y = ?3 AND z = ?4",
                params![coord.dim, coord.x, coord.y, coord.z],
                Self::extract_quantum_row,
            )
            .optional()
            .map_err(|e| format!("get_quantum: {e}"))?;
        raw.map(Self::decode_quantum_row).transpose()
    }

    pub fn delete_quantum(&self, coord: &BlockCoord) -> Result<bool, String> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let n = conn
            .execute(
                "DELETE FROM ne_quantum_storage WHERE dim = ?1 AND x = ?2 AND y = ?3 AND z = ?4",
                params![coord.dim, coord.x, coord.y, coord.z],
            )
            .map_err(|e| format!("delete_quantum: {e}"))?;
        Ok(n > 0)
    }

    pub fn load_all_quantum(&self) -> Result<Vec<QuantumStorageRecord>, String> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let mut stmt = conn
            .prepare(
                "SELECT dim, x, y, z, item_key_json, amount, limit_amount,
                        void_excess, locked, supports_custom_max, updated_at
                 FROM ne_quantum_storage
                 ORDER BY dim, x, y, z",
            )
            .map_err(|e| format!("load_all_quantum prepare: {e}"))?;
        let rows = stmt
            .query_map([], Self::extract_quantum_row)
            .map_err(|e| format!("load_all_quantum query: {e}"))?;
        let mut out = Vec::new();
        for r in rows {
            let raw = r.map_err(|e| format!("load_all_quantum row: {e}"))?;
            out.push(Self::decode_quantum_row(raw)?);
        }
        Ok(out)
    }

    fn extract_quantum_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<RawQuantumRow> {
        Ok(RawQuantumRow {
            dim: row.get(0)?,
            x: row.get(1)?,
            y: row.get(2)?,
            z: row.get(3)?,
            item_key_json: row.get(4)?,
            amount: row.get(5)?,
            limit_amount: row.get(6)?,
            void_excess: row.get::<_, i64>(7)? != 0,
            locked: row.get::<_, i64>(8)? != 0,
            supports_custom_max: row.get::<_, i64>(9)? != 0,
            updated_at: row.get(10)?,
        })
    }

    fn decode_quantum_row(raw: RawQuantumRow) -> Result<QuantumStorageRecord, String> {
        let item_key = raw
            .item_key_json
            .as_deref()
            .map(|s| from_json::<ItemKey>(s, "item_key_json"))
            .transpose()?;
        Ok(QuantumStorageRecord {
            coord: BlockCoord::new(raw.dim, raw.x, raw.y, raw.z),
            item_key,
            amount: raw.amount,
            limit_amount: raw.limit_amount,
            void_excess: raw.void_excess,
            locked: raw.locked,
            supports_custom_max: raw.supports_custom_max,
            updated_at: raw.updated_at,
        })
    }

    // -------------------------------------------------------------------------
    // 3. ne_drawers
    // -------------------------------------------------------------------------

    pub fn upsert_drawer(&self, record: &DrawerRecord) -> Result<(), String> {
        let slots_json = to_json(&record.slots, "slots")?;
        let updated_at = effective_timestamp(record.updated_at);
        self.with_transaction(|tx| {
            // Clear any stale drawer previously occupying the same coordinate with a different ID.
            tx.execute(
                "DELETE FROM ne_drawers
                 WHERE dim = ?1 AND x = ?2 AND y = ?3 AND z = ?4 AND drawer_id != ?5",
                params![
                    record.coord.dim,
                    record.coord.x,
                    record.coord.y,
                    record.coord.z,
                    record.drawer_id,
                ],
            )
            .map_err(|e| format!("upsert_drawer clear coord: {e}"))?;

            tx.execute(
                "INSERT INTO ne_drawers (
                     drawer_id, dim, x, y, z, tier, size_type, max_each,
                     void_excess, locked, slots_json, updated_at
                 )
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
                 ON CONFLICT(drawer_id) DO UPDATE SET
                     dim         = excluded.dim,
                     x           = excluded.x,
                     y           = excluded.y,
                     z           = excluded.z,
                     tier        = excluded.tier,
                     size_type   = excluded.size_type,
                     max_each    = excluded.max_each,
                     void_excess = excluded.void_excess,
                     locked      = excluded.locked,
                     slots_json  = excluded.slots_json,
                     updated_at  = excluded.updated_at",
                params![
                    record.drawer_id,
                    record.coord.dim,
                    record.coord.x,
                    record.coord.y,
                    record.coord.z,
                    record.tier,
                    record.size_type,
                    record.max_each,
                    i64::from(record.void_excess),
                    i64::from(record.locked),
                    slots_json,
                    updated_at,
                ],
            )
            .map_err(|e| format!("upsert_drawer: {e}"))?;
            Ok(())
        })
    }

    pub fn get_drawer(&self, drawer_id: &str) -> Result<Option<DrawerRecord>, String> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let raw = conn
            .query_row(
                "SELECT drawer_id, dim, x, y, z, tier, size_type, max_each,
                        void_excess, locked, slots_json, updated_at
                 FROM ne_drawers
                 WHERE drawer_id = ?1",
                params![drawer_id],
                Self::extract_drawer_row,
            )
            .optional()
            .map_err(|e| format!("get_drawer: {e}"))?;
        raw.map(Self::decode_drawer_row).transpose()
    }

    pub fn get_drawer_at(&self, coord: &BlockCoord) -> Result<Option<DrawerRecord>, String> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let raw = conn
            .query_row(
                "SELECT drawer_id, dim, x, y, z, tier, size_type, max_each,
                        void_excess, locked, slots_json, updated_at
                 FROM ne_drawers
                 WHERE dim = ?1 AND x = ?2 AND y = ?3 AND z = ?4",
                params![coord.dim, coord.x, coord.y, coord.z],
                Self::extract_drawer_row,
            )
            .optional()
            .map_err(|e| format!("get_drawer_at: {e}"))?;
        raw.map(Self::decode_drawer_row).transpose()
    }

    pub fn delete_drawer(&self, drawer_id: &str) -> Result<bool, String> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let n = conn
            .execute(
                "DELETE FROM ne_drawers WHERE drawer_id = ?1",
                params![drawer_id],
            )
            .map_err(|e| format!("delete_drawer: {e}"))?;
        Ok(n > 0)
    }

    pub fn delete_drawer_at(&self, coord: &BlockCoord) -> Result<bool, String> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let n = conn
            .execute(
                "DELETE FROM ne_drawers WHERE dim = ?1 AND x = ?2 AND y = ?3 AND z = ?4",
                params![coord.dim, coord.x, coord.y, coord.z],
            )
            .map_err(|e| format!("delete_drawer_at: {e}"))?;
        Ok(n > 0)
    }

    pub fn load_all_drawers(&self) -> Result<Vec<DrawerRecord>, String> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let mut stmt = conn
            .prepare(
                "SELECT drawer_id, dim, x, y, z, tier, size_type, max_each,
                        void_excess, locked, slots_json, updated_at
                 FROM ne_drawers
                 ORDER BY dim, x, y, z",
            )
            .map_err(|e| format!("load_all_drawers prepare: {e}"))?;
        let rows = stmt
            .query_map([], Self::extract_drawer_row)
            .map_err(|e| format!("load_all_drawers query: {e}"))?;
        let mut out = Vec::new();
        for r in rows {
            let raw = r.map_err(|e| format!("load_all_drawers row: {e}"))?;
            out.push(Self::decode_drawer_row(raw)?);
        }
        Ok(out)
    }

    fn extract_drawer_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<RawDrawerRow> {
        Ok(RawDrawerRow {
            drawer_id: row.get(0)?,
            dim: row.get(1)?,
            x: row.get(2)?,
            y: row.get(3)?,
            z: row.get(4)?,
            tier: row.get(5)?,
            size_type: row.get(6)?,
            max_each: row.get(7)?,
            void_excess: row.get::<_, i64>(8)? != 0,
            locked: row.get::<_, i64>(9)? != 0,
            slots_json: row.get(10)?,
            updated_at: row.get(11)?,
        })
    }

    fn decode_drawer_row(raw: RawDrawerRow) -> Result<DrawerRecord, String> {
        let slots: Vec<Option<StoredItemStack>> = from_json(&raw.slots_json, "slots_json")?;
        Ok(DrawerRecord {
            drawer_id: raw.drawer_id,
            coord: BlockCoord::new(raw.dim, raw.x, raw.y, raw.z),
            tier: raw.tier,
            size_type: raw.size_type,
            max_each: raw.max_each,
            void_excess: raw.void_excess,
            locked: raw.locked,
            slots,
            updated_at: raw.updated_at,
        })
    }

    // -------------------------------------------------------------------------
    // 4. ne_cells
    // -------------------------------------------------------------------------

    pub fn upsert_cell(&self, record: &CellRecord) -> Result<(), String> {
        let items_json = to_json(&record.items, "items")?;
        let updated_at = effective_timestamp(record.updated_at);
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        conn.execute(
            "INSERT INTO ne_cells (
                 cell_uuid, tier, max_types, max_total_amount,
                 void_excess, owner_uuid, items_json, updated_at
             )
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(cell_uuid) DO UPDATE SET
                 tier             = excluded.tier,
                 max_types        = excluded.max_types,
                 max_total_amount = excluded.max_total_amount,
                 void_excess      = excluded.void_excess,
                 owner_uuid       = excluded.owner_uuid,
                 items_json       = excluded.items_json,
                 updated_at       = excluded.updated_at",
            params![
                record.cell_uuid,
                record.tier,
                record.max_types,
                record.max_total_amount,
                i64::from(record.void_excess),
                record.owner_uuid,
                items_json,
                updated_at,
            ],
        )
        .map_err(|e| format!("upsert_cell: {e}"))?;
        Ok(())
    }

    pub fn get_cell(&self, cell_uuid: &str) -> Result<Option<CellRecord>, String> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let raw = conn
            .query_row(
                "SELECT cell_uuid, tier, max_types, max_total_amount,
                        void_excess, owner_uuid, items_json, updated_at
                 FROM ne_cells
                 WHERE cell_uuid = ?1",
                params![cell_uuid],
                Self::extract_cell_row,
            )
            .optional()
            .map_err(|e| format!("get_cell: {e}"))?;
        raw.map(Self::decode_cell_row).transpose()
    }

    pub fn delete_cell(&self, cell_uuid: &str) -> Result<bool, String> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let n = conn
            .execute(
                "DELETE FROM ne_cells WHERE cell_uuid = ?1",
                params![cell_uuid],
            )
            .map_err(|e| format!("delete_cell: {e}"))?;
        Ok(n > 0)
    }

    pub fn load_all_cells(&self) -> Result<Vec<CellRecord>, String> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let mut stmt = conn
            .prepare(
                "SELECT cell_uuid, tier, max_types, max_total_amount,
                        void_excess, owner_uuid, items_json, updated_at
                 FROM ne_cells
                 ORDER BY cell_uuid",
            )
            .map_err(|e| format!("load_all_cells prepare: {e}"))?;
        let rows = stmt
            .query_map([], Self::extract_cell_row)
            .map_err(|e| format!("load_all_cells query: {e}"))?;
        let mut out = Vec::new();
        for r in rows {
            let raw = r.map_err(|e| format!("load_all_cells row: {e}"))?;
            out.push(Self::decode_cell_row(raw)?);
        }
        Ok(out)
    }

    fn extract_cell_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<RawCellRow> {
        Ok(RawCellRow {
            cell_uuid: row.get(0)?,
            tier: row.get(1)?,
            max_types: row.get(2)?,
            max_total_amount: row.get(3)?,
            void_excess: row.get::<_, i64>(4)? != 0,
            owner_uuid: row.get(5)?,
            items_json: row.get(6)?,
            updated_at: row.get(7)?,
        })
    }

    fn decode_cell_row(raw: RawCellRow) -> Result<CellRecord, String> {
        let items: Vec<StoredItemStack> = from_json(&raw.items_json, "items_json")?;
        Ok(CellRecord {
            cell_uuid: raw.cell_uuid,
            tier: raw.tier,
            max_types: raw.max_types,
            max_total_amount: raw.max_total_amount,
            void_excess: raw.void_excess,
            owner_uuid: raw.owner_uuid,
            items,
            updated_at: raw.updated_at,
        })
    }

    // -------------------------------------------------------------------------
    // 5. ne_drives
    // -------------------------------------------------------------------------

    pub fn upsert_drive(&self, record: &DriveRecord) -> Result<(), String> {
        let cell_uuids_json = to_json(&record.cell_uuids, "cell_uuids")?;
        let whitelist_json = to_json(&record.whitelist, "whitelist")?;
        let updated_at = effective_timestamp(record.updated_at);
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        conn.execute(
            "INSERT INTO ne_drives (
                 dim, x, y, z, drive_type, owner_uuid, channel_id,
                 cell_uuids_json, whitelist_json, updated_at
             )
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT(dim, x, y, z) DO UPDATE SET
                 drive_type      = excluded.drive_type,
                 owner_uuid      = excluded.owner_uuid,
                 channel_id      = excluded.channel_id,
                 cell_uuids_json = excluded.cell_uuids_json,
                 whitelist_json  = excluded.whitelist_json,
                 updated_at      = excluded.updated_at",
            params![
                record.coord.dim,
                record.coord.x,
                record.coord.y,
                record.coord.z,
                record.drive_type,
                record.owner_uuid,
                record.channel_id,
                cell_uuids_json,
                whitelist_json,
                updated_at,
            ],
        )
        .map_err(|e| format!("upsert_drive: {e}"))?;
        Ok(())
    }

    pub fn get_drive(&self, coord: &BlockCoord) -> Result<Option<DriveRecord>, String> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let raw = conn
            .query_row(
                "SELECT dim, x, y, z, drive_type, owner_uuid, channel_id,
                        cell_uuids_json, whitelist_json, updated_at
                 FROM ne_drives
                 WHERE dim = ?1 AND x = ?2 AND y = ?3 AND z = ?4",
                params![coord.dim, coord.x, coord.y, coord.z],
                Self::extract_drive_row,
            )
            .optional()
            .map_err(|e| format!("get_drive: {e}"))?;
        raw.map(Self::decode_drive_row).transpose()
    }

    pub fn delete_drive(&self, coord: &BlockCoord) -> Result<bool, String> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let n = conn
            .execute(
                "DELETE FROM ne_drives WHERE dim = ?1 AND x = ?2 AND y = ?3 AND z = ?4",
                params![coord.dim, coord.x, coord.y, coord.z],
            )
            .map_err(|e| format!("delete_drive: {e}"))?;
        Ok(n > 0)
    }

    pub fn load_all_drives(&self) -> Result<Vec<DriveRecord>, String> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let mut stmt = conn
            .prepare(
                "SELECT dim, x, y, z, drive_type, owner_uuid, channel_id,
                        cell_uuids_json, whitelist_json, updated_at
                 FROM ne_drives
                 ORDER BY dim, x, y, z",
            )
            .map_err(|e| format!("load_all_drives prepare: {e}"))?;
        let rows = stmt
            .query_map([], Self::extract_drive_row)
            .map_err(|e| format!("load_all_drives query: {e}"))?;
        let mut out = Vec::new();
        for r in rows {
            let raw = r.map_err(|e| format!("load_all_drives row: {e}"))?;
            out.push(Self::decode_drive_row(raw)?);
        }
        Ok(out)
    }

    fn extract_drive_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<RawDriveRow> {
        Ok(RawDriveRow {
            dim: row.get(0)?,
            x: row.get(1)?,
            y: row.get(2)?,
            z: row.get(3)?,
            drive_type: row.get(4)?,
            owner_uuid: row.get(5)?,
            channel_id: row.get(6)?,
            cell_uuids_json: row.get(7)?,
            whitelist_json: row.get(8)?,
            updated_at: row.get(9)?,
        })
    }

    fn decode_drive_row(raw: RawDriveRow) -> Result<DriveRecord, String> {
        let cell_uuids: Vec<Option<String>> = from_json(&raw.cell_uuids_json, "cell_uuids_json")?;
        let whitelist: Vec<ItemKey> = from_json(&raw.whitelist_json, "whitelist_json")?;
        Ok(DriveRecord {
            coord: BlockCoord::new(raw.dim, raw.x, raw.y, raw.z),
            drive_type: raw.drive_type,
            owner_uuid: raw.owner_uuid,
            channel_id: raw.channel_id,
            cell_uuids,
            whitelist,
            updated_at: raw.updated_at,
        })
    }

    // -------------------------------------------------------------------------
    // 6. ne_ender_channels
    // -------------------------------------------------------------------------

    pub fn upsert_ender_channel(&self, record: &EnderChannelRecord) -> Result<(), String> {
        let cell_uuids_json = to_json(&record.cell_uuids, "cell_uuids")?;
        let whitelist_json = to_json(&record.whitelist, "whitelist")?;
        let updated_at = effective_timestamp(record.updated_at);
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        conn.execute(
            "INSERT INTO ne_ender_channels (
                 channel_id, owner_uuid, name, cell_uuids_json, whitelist_json, updated_at
             )
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(channel_id) DO UPDATE SET
                 owner_uuid      = excluded.owner_uuid,
                 name            = excluded.name,
                 cell_uuids_json = excluded.cell_uuids_json,
                 whitelist_json  = excluded.whitelist_json,
                 updated_at      = excluded.updated_at",
            params![
                record.channel_id,
                record.owner_uuid,
                record.name,
                cell_uuids_json,
                whitelist_json,
                updated_at,
            ],
        )
        .map_err(|e| format!("upsert_ender_channel: {e}"))?;
        Ok(())
    }

    pub fn get_ender_channel(&self, channel_id: &str) -> Result<Option<EnderChannelRecord>, String> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let raw = conn
            .query_row(
                "SELECT channel_id, owner_uuid, name, cell_uuids_json, whitelist_json, updated_at
                 FROM ne_ender_channels
                 WHERE channel_id = ?1",
                params![channel_id],
                Self::extract_ender_channel_row,
            )
            .optional()
            .map_err(|e| format!("get_ender_channel: {e}"))?;
        raw.map(Self::decode_ender_channel_row).transpose()
    }

    pub fn delete_ender_channel(&self, channel_id: &str) -> Result<bool, String> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let n = conn
            .execute(
                "DELETE FROM ne_ender_channels WHERE channel_id = ?1",
                params![channel_id],
            )
            .map_err(|e| format!("delete_ender_channel: {e}"))?;
        Ok(n > 0)
    }

    pub fn load_all_ender_channels(&self) -> Result<Vec<EnderChannelRecord>, String> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let mut stmt = conn
            .prepare(
                "SELECT channel_id, owner_uuid, name, cell_uuids_json, whitelist_json, updated_at
                 FROM ne_ender_channels
                 ORDER BY channel_id",
            )
            .map_err(|e| format!("load_all_ender_channels prepare: {e}"))?;
        let rows = stmt
            .query_map([], Self::extract_ender_channel_row)
            .map_err(|e| format!("load_all_ender_channels query: {e}"))?;
        let mut out = Vec::new();
        for r in rows {
            let raw = r.map_err(|e| format!("load_all_ender_channels row: {e}"))?;
            out.push(Self::decode_ender_channel_row(raw)?);
        }
        Ok(out)
    }

    fn extract_ender_channel_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<RawEnderChannelRow> {
        Ok(RawEnderChannelRow {
            channel_id: row.get(0)?,
            owner_uuid: row.get(1)?,
            name: row.get(2)?,
            cell_uuids_json: row.get(3)?,
            whitelist_json: row.get(4)?,
            updated_at: row.get(5)?,
        })
    }

    fn decode_ender_channel_row(raw: RawEnderChannelRow) -> Result<EnderChannelRecord, String> {
        let cell_uuids: Vec<Option<String>> = from_json(&raw.cell_uuids_json, "cell_uuids_json")?;
        let whitelist: Vec<ItemKey> = from_json(&raw.whitelist_json, "whitelist_json")?;
        Ok(EnderChannelRecord {
            channel_id: raw.channel_id,
            owner_uuid: raw.owner_uuid,
            name: raw.name,
            cell_uuids,
            whitelist,
            updated_at: raw.updated_at,
        })
    }

    // -------------------------------------------------------------------------
    // 7. ne_wireless_links
    // -------------------------------------------------------------------------

    pub fn set_wireless_link(&self, tx: &BlockCoord, rx: &BlockCoord) -> Result<(), String> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        conn.execute(
            "INSERT INTO ne_wireless_links (
                 tx_dim, tx_x, tx_y, tx_z, rx_dim, rx_x, rx_y, rx_z
             )
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(tx_dim, tx_x, tx_y, tx_z) DO UPDATE SET
                 rx_dim = excluded.rx_dim,
                 rx_x   = excluded.rx_x,
                 rx_y   = excluded.rx_y,
                 rx_z   = excluded.rx_z",
            params![
                tx.dim, tx.x, tx.y, tx.z, rx.dim, rx.x, rx.y, rx.z,
            ],
        )
        .map_err(|e| format!("set_wireless_link: {e}"))?;
        Ok(())
    }

    pub fn get_wireless_link(&self, tx: &BlockCoord) -> Result<Option<BlockCoord>, String> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        conn.query_row(
            "SELECT rx_dim, rx_x, rx_y, rx_z
             FROM ne_wireless_links
             WHERE tx_dim = ?1 AND tx_x = ?2 AND tx_y = ?3 AND tx_z = ?4",
            params![tx.dim, tx.x, tx.y, tx.z],
            |row| Ok(BlockCoord::new(row.get::<_, String>(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .optional()
        .map_err(|e| format!("get_wireless_link: {e}"))
    }

    pub fn delete_wireless_link(&self, tx: &BlockCoord) -> Result<bool, String> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let n = conn
            .execute(
                "DELETE FROM ne_wireless_links
                 WHERE tx_dim = ?1 AND tx_x = ?2 AND tx_y = ?3 AND tx_z = ?4",
                params![tx.dim, tx.x, tx.y, tx.z],
            )
            .map_err(|e| format!("delete_wireless_link: {e}"))?;
        Ok(n > 0)
    }

    pub fn load_all_wireless_links(&self) -> Result<Vec<(BlockCoord, BlockCoord)>, String> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let mut stmt = conn
            .prepare(
                "SELECT tx_dim, tx_x, tx_y, tx_z, rx_dim, rx_x, rx_y, rx_z
                 FROM ne_wireless_links
                 ORDER BY tx_dim, tx_x, tx_y, tx_z",
            )
            .map_err(|e| format!("load_all_wireless_links prepare: {e}"))?;
        let rows = stmt
            .query_map([], |row| {
                let tx = BlockCoord::new(row.get::<_, String>(0)?, row.get(1)?, row.get(2)?, row.get(3)?);
                let rx = BlockCoord::new(row.get::<_, String>(4)?, row.get(5)?, row.get(6)?, row.get(7)?);
                Ok((tx, rx))
            })
            .map_err(|e| format!("load_all_wireless_links query: {e}"))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| format!("load_all_wireless_links row: {e}"))?);
        }
        Ok(out)
    }

    // -------------------------------------------------------------------------
    // 8. ne_chain_bindings
    // -------------------------------------------------------------------------

    pub fn set_chain_bindings(&self, src: &BlockCoord, targets: &[BlockCoord]) -> Result<(), String> {
        let targets_json = to_json(&targets, "targets")?;
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        conn.execute(
            "INSERT INTO ne_chain_bindings (src_dim, src_x, src_y, src_z, targets_json)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(src_dim, src_x, src_y, src_z) DO UPDATE SET
                 targets_json = excluded.targets_json",
            params![src.dim, src.x, src.y, src.z, targets_json],
        )
        .map_err(|e| format!("set_chain_bindings: {e}"))?;
        Ok(())
    }

    pub fn get_chain_bindings(&self, src: &BlockCoord) -> Result<Option<Vec<BlockCoord>>, String> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let raw: Option<String> = conn
            .query_row(
                "SELECT targets_json
                 FROM ne_chain_bindings
                 WHERE src_dim = ?1 AND src_x = ?2 AND src_y = ?3 AND src_z = ?4",
                params![src.dim, src.x, src.y, src.z],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| format!("get_chain_bindings: {e}"))?;
        raw.as_deref()
            .map(|s| from_json(s, "targets_json"))
            .transpose()
    }

    pub fn delete_chain_bindings(&self, src: &BlockCoord) -> Result<bool, String> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let n = conn
            .execute(
                "DELETE FROM ne_chain_bindings
                 WHERE src_dim = ?1 AND src_x = ?2 AND src_y = ?3 AND src_z = ?4",
                params![src.dim, src.x, src.y, src.z],
            )
            .map_err(|e| format!("delete_chain_bindings: {e}"))?;
        Ok(n > 0)
    }

    pub fn load_all_chain_bindings(&self) -> Result<Vec<(BlockCoord, Vec<BlockCoord>)>, String> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let mut stmt = conn
            .prepare(
                "SELECT src_dim, src_x, src_y, src_z, targets_json
                 FROM ne_chain_bindings
                 ORDER BY src_dim, src_x, src_y, src_z",
            )
            .map_err(|e| format!("load_all_chain_bindings prepare: {e}"))?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    BlockCoord::new(row.get::<_, String>(0)?, row.get(1)?, row.get(2)?, row.get(3)?),
                    row.get::<_, String>(4)?,
                ))
            })
            .map_err(|e| format!("load_all_chain_bindings query: {e}"))?;
        let mut out = Vec::new();
        for r in rows {
            let (src, targets_json) = r.map_err(|e| format!("load_all_chain_bindings row: {e}"))?;
            let targets: Vec<BlockCoord> = from_json(&targets_json, "targets_json")?;
            out.push((src, targets));
        }
        Ok(out)
    }

    // -------------------------------------------------------------------------
    // 9. ne_blueprints
    // -------------------------------------------------------------------------

    pub fn upsert_blueprint(&self, record: &BlueprintRecord) -> Result<(), String> {
        let craft_type = enum_to_str(&record.craft_type)?;
        let inputs_json = to_json(&record.inputs, "inputs")?;
        let output_json = record
            .output
            .as_ref()
            .map(|o| to_json(o, "output"))
            .transpose()?;
        let updated_at = effective_timestamp(record.updated_at);
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        conn.execute(
            "INSERT INTO ne_blueprints (
                 blueprint_id, craft_type, inputs_json, output_json, updated_at
             )
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(blueprint_id) DO UPDATE SET
                 craft_type  = excluded.craft_type,
                 inputs_json = excluded.inputs_json,
                 output_json = excluded.output_json,
                 updated_at  = excluded.updated_at",
            params![
                record.blueprint_id,
                craft_type,
                inputs_json,
                output_json,
                updated_at,
            ],
        )
        .map_err(|e| format!("upsert_blueprint: {e}"))?;
        Ok(())
    }

    pub fn get_blueprint(&self, blueprint_id: &str) -> Result<Option<BlueprintRecord>, String> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let raw = conn
            .query_row(
                "SELECT blueprint_id, craft_type, inputs_json, output_json, updated_at
                 FROM ne_blueprints
                 WHERE blueprint_id = ?1",
                params![blueprint_id],
                Self::extract_blueprint_row,
            )
            .optional()
            .map_err(|e| format!("get_blueprint: {e}"))?;
        raw.map(Self::decode_blueprint_row).transpose()
    }

    pub fn delete_blueprint(&self, blueprint_id: &str) -> Result<bool, String> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let n = conn
            .execute(
                "DELETE FROM ne_blueprints WHERE blueprint_id = ?1",
                params![blueprint_id],
            )
            .map_err(|e| format!("delete_blueprint: {e}"))?;
        Ok(n > 0)
    }

    pub fn load_all_blueprints(&self) -> Result<Vec<BlueprintRecord>, String> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let mut stmt = conn
            .prepare(
                "SELECT blueprint_id, craft_type, inputs_json, output_json, updated_at
                 FROM ne_blueprints
                 ORDER BY blueprint_id",
            )
            .map_err(|e| format!("load_all_blueprints prepare: {e}"))?;
        let rows = stmt
            .query_map([], Self::extract_blueprint_row)
            .map_err(|e| format!("load_all_blueprints query: {e}"))?;
        let mut out = Vec::new();
        for r in rows {
            let raw = r.map_err(|e| format!("load_all_blueprints row: {e}"))?;
            out.push(Self::decode_blueprint_row(raw)?);
        }
        Ok(out)
    }

    fn extract_blueprint_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<RawBlueprintRow> {
        Ok(RawBlueprintRow {
            blueprint_id: row.get(0)?,
            craft_type: row.get(1)?,
            inputs_json: row.get(2)?,
            output_json: row.get(3)?,
            updated_at: row.get(4)?,
        })
    }

    fn decode_blueprint_row(raw: RawBlueprintRow) -> Result<BlueprintRecord, String> {
        let craft_type: CraftType = enum_from_str(&raw.craft_type)?;
        let inputs: Vec<Option<ItemKey>> = from_json(&raw.inputs_json, "inputs_json")?;
        let output = raw
            .output_json
            .as_deref()
            .map(|s| from_json::<StoredItemStack>(s, "output_json"))
            .transpose()?;
        Ok(BlueprintRecord {
            blueprint_id: raw.blueprint_id,
            craft_type,
            inputs,
            output,
            updated_at: raw.updated_at,
        })
    }

    // -------------------------------------------------------------------------
    // 10. ne_journal, WAL checkpoint, backup & stats
    // -------------------------------------------------------------------------

    pub fn append_journal(
        &self,
        op: &str,
        target_key: &str,
        payload: &serde_json::Value,
    ) -> Result<i64, String> {
        self.append_journal_at(op, target_key, payload, now_epoch_secs())
    }

    pub fn append_journal_at(
        &self,
        op: &str,
        target_key: &str,
        payload: &serde_json::Value,
        created_at: i64,
    ) -> Result<i64, String> {
        let payload_json = to_json(payload, "journal payload")?;
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        conn.execute(
            "INSERT INTO ne_journal (op, target_key, payload_json, created_at)
             VALUES (?1, ?2, ?3, ?4)",
            params![op, target_key, payload_json, created_at],
        )
        .map_err(|e| format!("append_journal: {e}"))?;
        Ok(conn.last_insert_rowid())
    }

    pub fn list_recent_journal(&self, limit: usize) -> Result<Vec<JournalRecord>, String> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let limit_i64 = i64::try_from(limit).unwrap_or(i64::MAX);
        let mut stmt = conn
            .prepare(
                "SELECT id, op, target_key, payload_json, created_at
                 FROM ne_journal
                 ORDER BY id DESC
                 LIMIT ?1",
            )
            .map_err(|e| format!("list_recent_journal prepare: {e}"))?;
        let rows = stmt
            .query_map(params![limit_i64], |row| {
                Ok(JournalRecord {
                    id: row.get(0)?,
                    op: row.get(1)?,
                    target_key: row.get(2)?,
                    payload_json: row.get(3)?,
                    created_at: row.get(4)?,
                })
            })
            .map_err(|e| format!("list_recent_journal query: {e}"))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| format!("list_recent_journal row: {e}"))?);
        }
        Ok(out)
    }

    /// Runs a `PRAGMA wal_checkpoint(TRUNCATE)` on the database connection.
    pub fn checkpoint_wal(&self) -> Result<(), String> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
            .map_err(|e| format!("checkpoint_wal: {e}"))
    }

    /// Prunes journal entries older than `retention_secs` and checkpoints the WAL.
    /// Returns the number of pruned journal entries.
    pub fn checkpoint_and_prune(&self, retention_secs: i64) -> Result<usize, String> {
        let cutoff = now_epoch_secs().saturating_sub(retention_secs.max(0));
        let pruned = self.with_transaction(|tx| {
            tx.execute(
                "DELETE FROM ne_journal WHERE created_at < ?1",
                params![cutoff],
            )
            .map_err(|e| format!("checkpoint_and_prune delete: {e}"))
        })?;
        self.checkpoint_wal()?;
        Ok(pruned)
    }

    /// Atomically writes a consistent standalone SQLite snapshot to `dest_path` via `VACUUM INTO`
    /// into a sibling temp file followed by atomic rename.
    pub fn backup_to(&self, dest_path: impl AsRef<Path>) -> Result<(), String> {
        let dest = dest_path.as_ref();
        if let Some(parent) = dest.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create backup dir {}: {e}", parent.display()))?;
        }
        let tmp_name = format!(
            ".{}.tmp.{}",
            dest.file_name().and_then(|n| n.to_str()).unwrap_or("backup"),
            std::process::id()
        );
        let tmp_path = dest.with_file_name(tmp_name);
        if tmp_path.exists() {
            let _ = fs::remove_file(&tmp_path);
        }
        let tmp_str = tmp_path
            .to_str()
            .ok_or_else(|| format!("backup temp path is not valid UTF-8: {}", tmp_path.display()))?;
        {
            let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
            if let Err(e) = conn.execute("VACUUM INTO ?1", params![tmp_str]) {
                let _ = fs::remove_file(&tmp_path);
                return Err(format!("backup_to: {e}"));
            }
        }
        fs::rename(&tmp_path, dest).map_err(|e| {
            let _ = fs::remove_file(&tmp_path);
            format!("failed to finalize backup {}: {e}", dest.display())
        })?;
        Ok(())
    }

    /// Executes a batched, single-transaction runtime flush using cached prepared statements.
    /// Dramatically faster (10x-40x) and atomic compared to per-row autocommit upserts.
    pub fn flush_runtime_batch(
        &self,
        graph: &super::topology::NetworkGraph,
        storage: &super::storage::StorageRegistry,
        ts: i64,
    ) -> Result<usize, String> {
        let mut conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let tx = conn
            .transaction()
            .map_err(|e| format!("flush_runtime_batch begin tx: {e}"))?;
        let mut written = 0usize;

        // 1. ne_blocks
        {
            let mut stmt = tx
                .prepare_cached(
                    "INSERT INTO ne_blocks (
                        dim, x, y, z, item_id, node_type, owner_uuid, facing,
                        filter_mode, match_option, access_mode, template_json,
                        max_distance, tick_interval, power_stored, power_capacity,
                        power_rate, custom_amount, transport_mode, work_mode,
                        extra_json, updated_at
                    ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22)
                    ON CONFLICT(dim, x, y, z) DO UPDATE SET
                        item_id=excluded.item_id, node_type=excluded.node_type,
                        owner_uuid=excluded.owner_uuid, facing=excluded.facing,
                        filter_mode=excluded.filter_mode, match_option=excluded.match_option,
                        access_mode=excluded.access_mode, template_json=excluded.template_json,
                        max_distance=excluded.max_distance, tick_interval=excluded.tick_interval,
                        power_stored=excluded.power_stored, power_capacity=excluded.power_capacity,
                        power_rate=excluded.power_rate, custom_amount=excluded.custom_amount,
                        transport_mode=excluded.transport_mode, work_mode=excluded.work_mode,
                        extra_json=excluded.extra_json, updated_at=excluded.updated_at",
                )
                .map_err(|e| format!("flush prepare ne_blocks: {e}"))?;
            let mut node_type_cache: super::types::FxHashMap<NodeType, String> =
                super::types::FxHashMap::default();
            for m in graph.machines.values() {
                let node_type_s = node_type_cache.entry(m.node_type).or_insert_with(|| {
                    serde_json::to_string(&m.node_type)
                        .unwrap_or_default()
                        .trim_matches('"')
                        .to_string()
                });
                let facing_s = match m.facing {
                    Facing::North => "north",
                    Facing::South => "south",
                    Facing::East => "east",
                    Facing::West => "west",
                    Facing::Up => "up",
                    Facing::Down => "down",
                };
                let filter_s = match m.filter_mode {
                    FilterMode::Whitelist => "whitelist",
                    FilterMode::Blacklist => "blacklist",
                };
                let match_s = match m.match_option {
                    MatchOption::Exact => "exact",
                    MatchOption::MaterialOnly => "material_only",
                    MatchOption::CustomIdOrMaterial => "custom_id_or_material",
                    MatchOption::IgnoreLore => "ignore_lore",
                };
                let access_s = match m.access_mode {
                    AccessMode::ReadWrite => "read_write",
                    AccessMode::InputOnly => "input_only",
                    AccessMode::OutputOnly => "output_only",
                    AccessMode::Locked => "locked",
                };
                let tm_s = match m.transport_mode {
                    super::types::TransferDirection::Push => "push",
                    super::types::TransferDirection::Grab => "grab",
                    super::types::TransferDirection::Both => "both",
                };
                let wm_s = match m.work_mode {
                    WorkMode::RoundRobin => "round_robin",
                    WorkMode::Priority => "priority",
                    WorkMode::Balanced => "balanced",
                };
                let tpl_s: std::borrow::Cow<'static, str> = if m.template_items.is_empty() {
                    std::borrow::Cow::Borrowed("[]")
                } else {
                    std::borrow::Cow::Owned(
                        serde_json::to_string(&m.template_items).unwrap_or_else(|_| "[]".into()),
                    )
                };
                let extra_s: std::borrow::Cow<'static, str> = if m.extra.as_object().is_some_and(|o| o.is_empty()) {
                    std::borrow::Cow::Borrowed("{}")
                } else {
                    std::borrow::Cow::Owned(
                        serde_json::to_string(&m.extra).unwrap_or_else(|_| "{}".into()),
                    )
                };
                stmt.execute(params![
                    m.coord.dim.as_str(),
                    m.coord.x,
                    m.coord.y,
                    m.coord.z,
                    m.item_id.as_str(),
                    node_type_s.as_str(),
                    m.owner_uuid.as_deref(),
                    facing_s,
                    filter_s,
                    match_s,
                    access_s,
                    tpl_s.as_ref(),
                    m.max_distance,
                    m.tick_interval,
                    m.power_stored,
                    m.power_capacity,
                    m.power_rate,
                    m.custom_amount,
                    tm_s,
                    wm_s,
                    extra_s.as_ref(),
                    ts,
                ])
                .map_err(|e| format!("flush exec ne_blocks: {e}"))?;
                written += 1;
            }
        }

        // 2. ne_wireless_links
        if !graph.wireless_links.is_empty() {
            let mut stmt = tx
                .prepare_cached(
                    "INSERT INTO ne_wireless_links (
                        tx_dim, tx_x, tx_y, tx_z, rx_dim, rx_x, rx_y, rx_z
                    ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)
                    ON CONFLICT(tx_dim, tx_x, tx_y, tx_z) DO UPDATE SET
                        rx_dim=excluded.rx_dim, rx_x=excluded.rx_x,
                        rx_y=excluded.rx_y, rx_z=excluded.rx_z",
                )
                .map_err(|e| format!("flush prepare ne_wireless_links: {e}"))?;
            for (tx_c, rx_c) in &graph.wireless_links {
                stmt.execute(params![
                    tx_c.dim.as_str(), tx_c.x, tx_c.y, tx_c.z,
                    rx_c.dim.as_str(), rx_c.x, rx_c.y, rx_c.z
                ])
                .map_err(|e| format!("flush exec ne_wireless_links: {e}"))?;
                written += 1;
            }
        }

        // 3. ne_quantum_storage
        if !storage.quantum_storages.is_empty() {
            let mut stmt = tx
                .prepare_cached(
                    "INSERT INTO ne_quantum_storage (
                        dim, x, y, z, item_key_json, amount, limit_amount,
                        void_excess, locked, supports_custom_max, updated_at
                    ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)
                    ON CONFLICT(dim, x, y, z) DO UPDATE SET
                        item_key_json=excluded.item_key_json, amount=excluded.amount,
                        limit_amount=excluded.limit_amount, void_excess=excluded.void_excess,
                        locked=excluded.locked, supports_custom_max=excluded.supports_custom_max,
                        updated_at=excluded.updated_at",
                )
                .map_err(|e| format!("flush prepare ne_quantum_storage: {e}"))?;
            for (coord, qs) in &storage.quantum_storages {
                let item_json = qs
                    .item
                    .as_ref()
                    .and_then(|k| serde_json::to_string(k).ok());
                stmt.execute(params![
                    coord.dim.as_str(), coord.x, coord.y, coord.z,
                    item_json, qs.amount, qs.limit,
                    i32::from(qs.void_excess), i32::from(qs.locked),
                    i32::from(qs.supports_custom_max), ts
                ])
                .map_err(|e| format!("flush exec ne_quantum_storage: {e}"))?;
                written += 1;
            }
        }

        // 4. ne_drawers
        if !storage.drawers.is_empty() {
            let mut stmt = tx
                .prepare_cached(
                    "INSERT INTO ne_drawers (
                        drawer_id, dim, x, y, z, tier, size_type, max_each,
                        void_excess, locked, slots_json, updated_at
                    ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)
                    ON CONFLICT(dim, x, y, z) DO UPDATE SET
                        tier=excluded.tier, size_type=excluded.size_type,
                        max_each=excluded.max_each, void_excess=excluded.void_excess,
                        locked=excluded.locked, slots_json=excluded.slots_json,
                        updated_at=excluded.updated_at",
                )
                .map_err(|e| format!("flush prepare ne_drawers: {e}"))?;
            for (coord, drawer) in &storage.drawers {
                let drawer_id = format!("drawer:{}", coord.key_string());
                let slots_opt: Vec<Option<&super::types::StoredItemStack>> =
                    drawer.slots.iter().map(Some).collect();
                let slots_json = serde_json::to_string(&slots_opt).unwrap_or_else(|_| "[]".into());
                stmt.execute(params![
                    drawer_id, coord.dim.as_str(), coord.x, coord.y, coord.z,
                    i32::from(drawer.unit_type.tier()), drawer.unit_type.max_types() as i32,
                    drawer.unit_type.max_each(), i32::from(drawer.void_excess),
                    i32::from(drawer.locked), slots_json, ts
                ])
                .map_err(|e| format!("flush exec ne_drawers: {e}"))?;
                written += 1;
            }
        }

        // 5. ne_cells
        if !storage.cells.is_empty() {
            let mut stmt = tx
                .prepare_cached(
                    "INSERT INTO ne_cells (
                        cell_uuid, tier, max_types, max_total_amount, void_excess,
                        owner_uuid, items_json, updated_at
                    ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)
                    ON CONFLICT(cell_uuid) DO UPDATE SET
                        tier=excluded.tier, max_types=excluded.max_types,
                        max_total_amount=excluded.max_total_amount, void_excess=excluded.void_excess,
                        owner_uuid=COALESCE(excluded.owner_uuid, ne_cells.owner_uuid),
                        items_json=excluded.items_json, updated_at=excluded.updated_at",
                )
                .map_err(|e| format!("flush prepare ne_cells: {e}"))?;
            for (cell_uuid, cell) in &storage.cells {
                let tier_i = match cell.tier {
                    super::storage::CellTier::T1 => 1,
                    super::storage::CellTier::T2 => 2,
                    super::storage::CellTier::T3 => 3,
                    super::storage::CellTier::T4 => 4,
                    super::storage::CellTier::T5 => 5,
                    super::storage::CellTier::T6 => 6,
                    super::storage::CellTier::T7 => 7,
                    super::storage::CellTier::T8 => 8,
                    super::storage::CellTier::T9 => 9,
                    super::storage::CellTier::T10 => 10,
                    super::storage::CellTier::T11 => 11,
                    super::storage::CellTier::T12 => 12,
                    super::storage::CellTier::T13 => 13,
                    super::storage::CellTier::T14 => 14,
                    super::storage::CellTier::T15 => 15,
                    super::storage::CellTier::Unlimited => 16,
                };
                let items_json = serde_json::to_string(&cell.items).unwrap_or_else(|_| "[]".into());
                stmt.execute(params![
                    cell_uuid.as_str(),
                    tier_i,
                    i32::try_from(cell.max_types).unwrap_or(i32::MAX),
                    cell.max_total_amount,
                    i32::from(cell.void_excess),
                    Option::<&str>::None,
                    items_json,
                    ts
                ])
                .map_err(|e| format!("flush exec ne_cells: {e}"))?;
                written += 1;
            }
        }

        // 6 & 7. ne_drives (cell_drives + ender_drives)
        if !storage.cell_drives.is_empty() || !storage.ender_drives.is_empty() {
            let mut stmt = tx
                .prepare_cached(
                    "INSERT INTO ne_drives (
                        dim, x, y, z, drive_type, owner_uuid, channel_id,
                        cell_uuids_json, whitelist_json, updated_at
                    ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)
                    ON CONFLICT(dim, x, y, z) DO UPDATE SET
                        drive_type=excluded.drive_type, owner_uuid=excluded.owner_uuid,
                        channel_id=excluded.channel_id, cell_uuids_json=excluded.cell_uuids_json,
                        whitelist_json=excluded.whitelist_json, updated_at=excluded.updated_at",
                )
                .map_err(|e| format!("flush prepare ne_drives: {e}"))?;
            for (coord, drive) in &storage.cell_drives {
                let uuids_opt: Vec<Option<&str>> = drive.cell_uuids.iter().map(|s| Some(s.as_str())).collect();
                let uuids_json = serde_json::to_string(&uuids_opt).unwrap_or_else(|_| "[]".into());
                let wl: Vec<ItemKey> = drive
                    .whitelist
                    .iter()
                    .map(|u| ItemKey::custom("minecraft:player_head", u.as_str(), None))
                    .collect();
                let wl_json = serde_json::to_string(&wl).unwrap_or_else(|_| "[]".into());
                stmt.execute(params![
                    coord.dim.as_str(), coord.x, coord.y, coord.z,
                    "cell_drive", drive.owner_uuid.as_deref(), Option::<&str>::None,
                    uuids_json, wl_json, ts
                ])
                .map_err(|e| format!("flush exec ne_drives cell: {e}"))?;
                written += 1;
            }
            for (coord, drive) in &storage.ender_drives {
                let wl: Vec<ItemKey> = drive
                    .whitelist
                    .iter()
                    .map(|u| ItemKey::custom("minecraft:player_head", u.as_str(), None))
                    .collect();
                let wl_json = serde_json::to_string(&wl).unwrap_or_else(|_| "[]".into());
                stmt.execute(params![
                    coord.dim.as_str(), coord.x, coord.y, coord.z,
                    "ender_drive", drive.owner_uuid.as_deref(), drive.channel_id.as_deref(),
                    "[]", wl_json, ts
                ])
                .map_err(|e| format!("flush exec ne_drives ender: {e}"))?;
                written += 1;
            }
        }

        // 8. ne_ender_channels
        if !storage.ender_channels.is_empty() {
            let mut stmt = tx
                .prepare_cached(
                    "INSERT INTO ne_ender_channels (
                        channel_id, owner_uuid, name, cell_uuids_json, whitelist_json, updated_at
                    ) VALUES (?1,?2,?3,?4,?5,?6)
                    ON CONFLICT(channel_id) DO UPDATE SET
                        owner_uuid=COALESCE(excluded.owner_uuid, ne_ender_channels.owner_uuid),
                        cell_uuids_json=excluded.cell_uuids_json,
                        updated_at=excluded.updated_at",
                )
                .map_err(|e| format!("flush prepare ne_ender_channels: {e}"))?;
            for (channel_id, ch) in &storage.ender_channels {
                let uuids_opt: Vec<Option<&str>> = ch.cell_uuids.iter().map(|s| Some(s.as_str())).collect();
                let uuids_json = serde_json::to_string(&uuids_opt).unwrap_or_else(|_| "[]".into());
                stmt.execute(params![
                    channel_id.as_str(), Option::<&str>::None, channel_id.as_str(),
                    uuids_json, "[]", ts
                ])
                .map_err(|e| format!("flush exec ne_ender_channels: {e}"))?;
                written += 1;
            }
        }

        tx.commit()
            .map_err(|e| format!("flush_runtime_batch commit: {e}"))?;
        Ok(written)
    }


    /// Incrementally flushes ONLY dirty/deleted machines, quantums, drawers, and cells in a
    /// single SQLite transaction (orders of magnitude faster than full-world flush on mega-bases).
    pub fn flush_dirty_batch(
        &self,
        graph: &super::topology::NetworkGraph,
        storage: &super::storage::StorageRegistry,
        ts: i64,
    ) -> Result<usize, String> {
        if graph.dirty_machines.is_empty()
            && graph.deleted_machines.is_empty()
            && !storage.has_dirty()
        {
            return Ok(0);
        }

        let mut conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let tx = conn
            .transaction()
            .map_err(|e| format!("flush_dirty_batch begin tx: {e}"))?;
        let mut written = 0usize;

        if !graph.deleted_machines.is_empty() {
            let mut del_stmt = tx
                .prepare_cached("DELETE FROM ne_blocks WHERE dim=?1 AND x=?2 AND y=?3 AND z=?4")
                .map_err(|e| format!("flush_dirty prepare del ne_blocks: {e}"))?;
            for coord in &graph.deleted_machines {
                del_stmt
                    .execute(params![coord.dim.as_str(), coord.x, coord.y, coord.z])
                    .map_err(|e| format!("flush_dirty exec del ne_blocks: {e}"))?;
                written += 1;
            }
        }

        if !graph.dirty_machines.is_empty() {
            let mut stmt = tx
                .prepare_cached(
                    "INSERT INTO ne_blocks (
                        dim, x, y, z, item_id, node_type, owner_uuid, facing,
                        filter_mode, match_option, access_mode, template_json,
                        max_distance, tick_interval, power_stored, power_capacity,
                        power_rate, custom_amount, transport_mode, work_mode,
                        extra_json, updated_at
                    ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22)
                    ON CONFLICT(dim, x, y, z) DO UPDATE SET
                        item_id=excluded.item_id, node_type=excluded.node_type,
                        owner_uuid=excluded.owner_uuid, facing=excluded.facing,
                        filter_mode=excluded.filter_mode, match_option=excluded.match_option,
                        access_mode=excluded.access_mode, template_json=excluded.template_json,
                        max_distance=excluded.max_distance, tick_interval=excluded.tick_interval,
                        power_stored=excluded.power_stored, power_capacity=excluded.power_capacity,
                        power_rate=excluded.power_rate, custom_amount=excluded.custom_amount,
                        transport_mode=excluded.transport_mode, work_mode=excluded.work_mode,
                        extra_json=excluded.extra_json, updated_at=excluded.updated_at",
                )
                .map_err(|e| format!("flush_dirty prepare ne_blocks: {e}"))?;
            let mut node_type_cache: super::types::FxHashMap<NodeType, String> =
                super::types::FxHashMap::default();
            for coord in &graph.dirty_machines {
                let Some(m) = graph.machines.get(coord) else {
                    continue;
                };
                let node_type_s = node_type_cache.entry(m.node_type).or_insert_with(|| {
                    serde_json::to_string(&m.node_type)
                        .unwrap_or_default()
                        .trim_matches('"')
                        .to_string()
                });
                let facing_s = match m.facing {
                    Facing::North => "north",
                    Facing::South => "south",
                    Facing::East => "east",
                    Facing::West => "west",
                    Facing::Up => "up",
                    Facing::Down => "down",
                };
                let filter_s = match m.filter_mode {
                    FilterMode::Whitelist => "whitelist",
                    FilterMode::Blacklist => "blacklist",
                };
                let match_s = match m.match_option {
                    MatchOption::Exact => "exact",
                    MatchOption::MaterialOnly => "material_only",
                    MatchOption::CustomIdOrMaterial => "custom_id_or_material",
                    MatchOption::IgnoreLore => "ignore_lore",
                };
                let access_s = match m.access_mode {
                    AccessMode::ReadWrite => "read_write",
                    AccessMode::InputOnly => "input_only",
                    AccessMode::OutputOnly => "output_only",
                    AccessMode::Locked => "locked",
                };
                let tm_s = match m.transport_mode {
                    super::types::TransferDirection::Push => "push",
                    super::types::TransferDirection::Grab => "grab",
                    super::types::TransferDirection::Both => "both",
                };
                let wm_s = match m.work_mode {
                    WorkMode::RoundRobin => "round_robin",
                    WorkMode::Priority => "priority",
                    WorkMode::Balanced => "balanced",
                };
                let tpl_s: std::borrow::Cow<'static, str> = if m.template_items.is_empty() {
                    std::borrow::Cow::Borrowed("[]")
                } else {
                    std::borrow::Cow::Owned(
                        serde_json::to_string(&m.template_items).unwrap_or_else(|_| "[]".into()),
                    )
                };
                let extra_s: std::borrow::Cow<'static, str> =
                    if m.extra.as_object().is_some_and(|o| o.is_empty()) {
                        std::borrow::Cow::Borrowed("{}")
                    } else {
                        std::borrow::Cow::Owned(
                            serde_json::to_string(&m.extra).unwrap_or_else(|_| "{}".into()),
                        )
                    };
                stmt.execute(params![
                    m.coord.dim.as_str(),
                    m.coord.x,
                    m.coord.y,
                    m.coord.z,
                    m.item_id.as_str(),
                    node_type_s.as_str(),
                    m.owner_uuid.as_deref(),
                    facing_s,
                    filter_s,
                    match_s,
                    access_s,
                    tpl_s.as_ref(),
                    m.max_distance,
                    m.tick_interval,
                    m.power_stored,
                    m.power_capacity,
                    m.power_rate,
                    m.custom_amount,
                    tm_s,
                    wm_s,
                    extra_s.as_ref(),
                    ts,
                ])
                .map_err(|e| format!("flush_dirty exec ne_blocks: {e}"))?;
                written += 1;
            }
        }

        if !storage.dirty_quantums.is_empty() {
            let mut stmt = tx
                .prepare_cached(
                    "INSERT INTO ne_quantum_storage (
                        dim, x, y, z, item_key_json, amount, limit_amount,
                        void_excess, locked, supports_custom_max, updated_at
                    ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)
                    ON CONFLICT(dim, x, y, z) DO UPDATE SET
                        item_key_json=excluded.item_key_json, amount=excluded.amount,
                        limit_amount=excluded.limit_amount, void_excess=excluded.void_excess,
                        locked=excluded.locked, supports_custom_max=excluded.supports_custom_max,
                        updated_at=excluded.updated_at",
                )
                .map_err(|e| format!("flush_dirty prepare ne_quantum_storage: {e}"))?;
            for coord in &storage.dirty_quantums {
                let Some(qs) = storage.quantum_storages.get(coord) else {
                    continue;
                };
                let item_json = qs
                    .item
                    .as_ref()
                    .and_then(|k| serde_json::to_string(k).ok());
                stmt.execute(params![
                    coord.dim.as_str(),
                    coord.x,
                    coord.y,
                    coord.z,
                    item_json.as_deref(),
                    qs.amount,
                    qs.limit,
                    i32::from(qs.void_excess),
                    i32::from(qs.locked),
                    i32::from(qs.supports_custom_max),
                    ts,
                ])
                .map_err(|e| format!("flush_dirty exec ne_quantum_storage: {e}"))?;
                written += 1;
            }
        }

        if !storage.dirty_drawers.is_empty() {
            let mut stmt = tx
                .prepare_cached(
                    "INSERT INTO ne_drawers (
                        drawer_id, dim, x, y, z, tier, size_type, max_each,
                        void_excess, locked, slots_json, updated_at
                    ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)
                    ON CONFLICT(dim, x, y, z) DO UPDATE SET
                        tier=excluded.tier, size_type=excluded.size_type,
                        max_each=excluded.max_each, void_excess=excluded.void_excess,
                        locked=excluded.locked, slots_json=excluded.slots_json,
                        updated_at=excluded.updated_at",
                )
                .map_err(|e| format!("flush_dirty prepare ne_drawers: {e}"))?;
            for coord in &storage.dirty_drawers {
                let Some(drawer) = storage.drawers.get(coord) else {
                    continue;
                };
                let drawer_id = format!("drawer:{}", coord.key_string());
                let slots_opt: Vec<Option<&super::types::StoredItemStack>> =
                    drawer.slots.iter().map(Some).collect();
                let slots_json = serde_json::to_string(&slots_opt).unwrap_or_else(|_| "[]".into());
                stmt.execute(params![
                    drawer_id,
                    coord.dim.as_str(),
                    coord.x,
                    coord.y,
                    coord.z,
                    i32::from(drawer.unit_type.tier()),
                    drawer.unit_type.max_types() as i32,
                    drawer.unit_type.max_each(),
                    i32::from(drawer.void_excess),
                    i32::from(drawer.locked),
                    slots_json,
                    ts,
                ])
                .map_err(|e| format!("flush_dirty exec ne_drawers: {e}"))?;
                written += 1;
            }
        }

        if !storage.dirty_cells.is_empty() {
            let mut stmt = tx
                .prepare_cached(
                    "INSERT INTO ne_cells (
                        cell_uuid, tier, max_types, max_total_amount, void_excess,
                        owner_uuid, items_json, updated_at
                    ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)
                    ON CONFLICT(cell_uuid) DO UPDATE SET
                        tier=excluded.tier, max_types=excluded.max_types,
                        max_total_amount=excluded.max_total_amount, void_excess=excluded.void_excess,
                        owner_uuid=COALESCE(excluded.owner_uuid, ne_cells.owner_uuid),
                        items_json=excluded.items_json, updated_at=excluded.updated_at",
                )
                .map_err(|e| format!("flush_dirty prepare ne_cells: {e}"))?;
            for uuid in &storage.dirty_cells {
                let Some(cell) = storage.cells.get(uuid) else {
                    continue;
                };
                let tier_i = match cell.tier {
                    super::storage::CellTier::T1 => 1,
                    super::storage::CellTier::T2 => 2,
                    super::storage::CellTier::T3 => 3,
                    super::storage::CellTier::T4 => 4,
                    super::storage::CellTier::T5 => 5,
                    super::storage::CellTier::T6 => 6,
                    super::storage::CellTier::T7 => 7,
                    super::storage::CellTier::T8 => 8,
                    super::storage::CellTier::T9 => 9,
                    super::storage::CellTier::T10 => 10,
                    super::storage::CellTier::T11 => 11,
                    super::storage::CellTier::T12 => 12,
                    super::storage::CellTier::T13 => 13,
                    super::storage::CellTier::T14 => 14,
                    super::storage::CellTier::T15 => 15,
                    super::storage::CellTier::Unlimited => 16,
                };
                let items_json = serde_json::to_string(&cell.items).unwrap_or_else(|_| "[]".into());
                stmt.execute(params![
                    uuid.as_str(),
                    tier_i,
                    cell.max_types as i32,
                    cell.max_total_amount,
                    i32::from(cell.void_excess),
                    Option::<&str>::None,
                    items_json,
                    ts,
                ])
                .map_err(|e| format!("flush_dirty exec ne_cells: {e}"))?;
                written += 1;
            }
        }

        tx.commit()
            .map_err(|e| format!("flush_dirty_batch commit: {e}"))?;
        Ok(written)
    }

    /// Returns row counts for all tables and the active schema version.
    pub fn stats(&self) -> Result<DatabaseStats, String> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let schema_version: i32 = conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .map_err(|e| format!("stats user_version: {e}"))?;
        let count = |table: &str| -> Result<i64, String> {
            conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
                .map_err(|e| format!("stats {table}: {e}"))
        };
        Ok(DatabaseStats {
            schema_version,
            blocks: count("ne_blocks")?,
            quantum_storage: count("ne_quantum_storage")?,
            drawers: count("ne_drawers")?,
            cells: count("ne_cells")?,
            drives: count("ne_drives")?,
            ender_channels: count("ne_ender_channels")?,
            wireless_links: count("ne_wireless_links")?,
            chain_bindings: count("ne_chain_bindings")?,
            blueprints: count("ne_blueprints")?,
            journal_entries: count("ne_journal")?,
        })
    }
}

struct RawBlockRow {
    dim: String,
    x: i32,
    y: i32,
    z: i32,
    item_id: String,
    node_type: String,
    owner_uuid: Option<String>,
    facing: String,
    filter_mode: String,
    match_option: String,
    access_mode: String,
    template_json: String,
    max_distance: i32,
    tick_interval: i64,
    power_stored: i64,
    power_capacity: i64,
    power_rate: i64,
    custom_amount: i32,
    transport_mode: String,
    work_mode: String,
    extra_json: String,
}

struct RawQuantumRow {
    dim: String,
    x: i32,
    y: i32,
    z: i32,
    item_key_json: Option<String>,
    amount: i64,
    limit_amount: i64,
    void_excess: bool,
    locked: bool,
    supports_custom_max: bool,
    updated_at: i64,
}

struct RawDrawerRow {
    drawer_id: String,
    dim: String,
    x: i32,
    y: i32,
    z: i32,
    tier: i32,
    size_type: i32,
    max_each: i64,
    void_excess: bool,
    locked: bool,
    slots_json: String,
    updated_at: i64,
}

struct RawCellRow {
    cell_uuid: String,
    tier: i32,
    max_types: i32,
    max_total_amount: i64,
    void_excess: bool,
    owner_uuid: Option<String>,
    items_json: String,
    updated_at: i64,
}

struct RawDriveRow {
    dim: String,
    x: i32,
    y: i32,
    z: i32,
    drive_type: String,
    owner_uuid: Option<String>,
    channel_id: Option<String>,
    cell_uuids_json: String,
    whitelist_json: String,
    updated_at: i64,
}

struct RawEnderChannelRow {
    channel_id: String,
    owner_uuid: Option<String>,
    name: String,
    cell_uuids_json: String,
    whitelist_json: String,
    updated_at: i64,
}

struct RawBlueprintRow {
    blueprint_id: String,
    craft_type: String,
    inputs_json: String,
    output_json: Option<String>,
    updated_at: i64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEMP_COUNTER: AtomicU64 = AtomicU64::new(1);

    fn temp_db_path(label: &str) -> PathBuf {
        let n = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        std::env::temp_dir().join(format!("akai_ne_{label}_{pid}_{n}.db"))
    }

    fn cleanup_db_files(path: &Path) {
        let _ = fs::remove_file(path);
        let _ = fs::remove_file(format!("{}-wal", path.display()));
        let _ = fs::remove_file(format!("{}-shm", path.display()));
    }

    #[test]
    fn blocks_crud_round_trip() {
        let db = NetworksDatabase::open_in_memory().expect("open in-memory db");
        assert_eq!(db.schema_version().unwrap(), SCHEMA_VERSION);

        let coord = BlockCoord::new("minecraft:overworld", 10, 64, -20);
        let mut machine = NetworkMachineData::new(
            coord.clone(),
            "NTW_ADVANCED_EXPORT",
            NodeType::AdvancedExport,
        );
        machine.owner_uuid = Some("11111111-2222-3333-4444-555555555555".to_string());
        machine.facing = Facing::East;
        machine.filter_mode = FilterMode::Blacklist;
        machine.match_option = MatchOption::CustomIdOrMaterial;
        machine.access_mode = AccessMode::OutputOnly;
        machine.template_items = vec![
            Some(ItemKey::vanilla("minecraft:diamond")),
            None,
            Some(ItemKey::custom(
                "minecraft:emerald",
                "NTW_CONTROLLER",
                Some("Network Controller".to_string()),
            )),
        ];
        machine.max_distance = 64;
        machine.tick_interval = 4;
        machine.power_stored = 5000;
        machine.power_capacity = 10000;
        machine.power_rate = 250;
        machine.custom_amount = 32;
        machine.transport_mode = TransferDirection::Push;
        machine.work_mode = WorkMode::Priority;
        machine.extra = serde_json::json!({ "greedy": true, "priority": 5 });

        db.upsert_block(&machine).unwrap();

        let loaded = db.get_block(&coord).unwrap().expect("block exists");
        assert_eq!(loaded.coord, coord);
        assert_eq!(loaded.item_id, "NTW_ADVANCED_EXPORT");
        assert_eq!(loaded.node_type, NodeType::AdvancedExport);
        assert_eq!(loaded.owner_uuid, machine.owner_uuid);
        assert_eq!(loaded.facing, Facing::East);
        assert_eq!(loaded.filter_mode, FilterMode::Blacklist);
        assert_eq!(loaded.match_option, MatchOption::CustomIdOrMaterial);
        assert_eq!(loaded.access_mode, AccessMode::OutputOnly);
        assert_eq!(loaded.template_items, machine.template_items);
        assert_eq!(loaded.max_distance, 64);
        assert_eq!(loaded.tick_interval, 4);
        assert_eq!(loaded.power_stored, 5000);
        assert_eq!(loaded.power_capacity, 10000);
        assert_eq!(loaded.power_rate, 250);
        assert_eq!(loaded.custom_amount, 32);
        assert_eq!(loaded.transport_mode, TransferDirection::Push);
        assert_eq!(loaded.work_mode, WorkMode::Priority);
        assert_eq!(loaded.extra, machine.extra);

        // Update in place
        machine.power_stored = 7500;
        machine.facing = Facing::Up;
        db.upsert_block(&machine).unwrap();
        let all = db.load_all_blocks().unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].power_stored, 7500);
        assert_eq!(all[0].facing, Facing::Up);

        assert!(db.delete_block(&coord).unwrap());
        assert!(!db.delete_block(&coord).unwrap());
        assert!(db.load_all_blocks().unwrap().is_empty());
    }

    #[test]
    fn quantum_storage_crud_round_trip() {
        let db = NetworksDatabase::open_in_memory().unwrap();
        let coord = BlockCoord::new("minecraft:overworld", 1, 70, 2);
        let mut rec = QuantumStorageRecord {
            coord: coord.clone(),
            item_key: Some(ItemKey::vanilla("minecraft:iron_ingot")),
            amount: 123_456,
            limit_amount: 1_000_000,
            void_excess: true,
            locked: true,
            supports_custom_max: true,
            updated_at: 1_700_000_000,
        };

        db.upsert_quantum(&rec).unwrap();
        assert_eq!(db.get_quantum(&coord).unwrap().as_ref(), Some(&rec));

        rec.amount = 0;
        rec.item_key = None;
        rec.locked = false;
        db.upsert_quantum(&rec).unwrap();
        let all = db.load_all_quantum().unwrap();
        assert_eq!(all, vec![rec]);

        assert!(db.delete_quantum(&coord).unwrap());
        assert!(db.get_quantum(&coord).unwrap().is_none());
    }

    #[test]
    fn drawers_crud_round_trip() {
        let db = NetworksDatabase::open_in_memory().unwrap();
        let coord = BlockCoord::new("minecraft:the_nether", -5, 40, 88);
        let mut drawer = DrawerRecord {
            drawer_id: "drawer-uuid-0001".to_string(),
            coord: coord.clone(),
            tier: 3,
            size_type: 4,
            max_each: 65_536,
            void_excess: true,
            locked: false,
            slots: vec![
                Some(StoredItemStack::new(ItemKey::vanilla("minecraft:oak_log"), 512)),
                None,
                Some(StoredItemStack::new(ItemKey::vanilla("minecraft:stone"), 4096)),
                None,
            ],
            updated_at: 1_700_000_100,
        };

        db.upsert_drawer(&drawer).unwrap();
        assert_eq!(db.get_drawer_at(&coord).unwrap().as_ref(), Some(&drawer));
        assert_eq!(db.get_drawer("drawer-uuid-0001").unwrap().as_ref(), Some(&drawer));

        // Move drawer to a new coordinate
        let new_coord = BlockCoord::new("minecraft:the_nether", -6, 40, 88);
        drawer.coord = new_coord.clone();
        drawer.locked = true;
        db.upsert_drawer(&drawer).unwrap();
        assert!(db.get_drawer_at(&coord).unwrap().is_none());
        assert_eq!(db.get_drawer_at(&new_coord).unwrap().as_ref(), Some(&drawer));
        assert_eq!(db.load_all_drawers().unwrap().len(), 1);

        assert!(db.delete_drawer_at(&new_coord).unwrap());
        assert!(db.load_all_drawers().unwrap().is_empty());
    }

    #[test]
    fn cells_crud_round_trip() {
        let db = NetworksDatabase::open_in_memory().unwrap();
        let mut cell = CellRecord {
            cell_uuid: "cell-uuid-aaaa".to_string(),
            tier: 4,
            max_types: 63,
            max_total_amount: 1_048_576,
            void_excess: false,
            owner_uuid: Some("owner-1".to_string()),
            items: vec![
                StoredItemStack::new(ItemKey::vanilla("minecraft:redstone"), 1024),
                StoredItemStack::new(ItemKey::vanilla("minecraft:gold_ingot"), 256),
            ],
            updated_at: 1_700_000_200,
        };

        db.upsert_cell(&cell).unwrap();
        assert_eq!(db.get_cell("cell-uuid-aaaa").unwrap().as_ref(), Some(&cell));

        cell.void_excess = true;
        cell.items.push(StoredItemStack::new(
            ItemKey::vanilla("minecraft:lapis_lazuli"),
            500,
        ));
        db.upsert_cell(&cell).unwrap();
        assert_eq!(db.load_all_cells().unwrap(), vec![cell]);

        assert!(db.delete_cell("cell-uuid-aaaa").unwrap());
        assert!(db.get_cell("cell-uuid-aaaa").unwrap().is_none());
    }

    #[test]
    fn drives_and_ender_channels_crud_round_trip() {
        let db = NetworksDatabase::open_in_memory().unwrap();
        let drive_coord = BlockCoord::new("minecraft:overworld", 100, 65, 200);
        let drive = DriveRecord {
            coord: drive_coord.clone(),
            drive_type: "ender_drive".to_string(),
            owner_uuid: Some("player-uuid-1".to_string()),
            channel_id: Some("chan-main".to_string()),
            cell_uuids: vec![Some("cell-1".to_string()), None, Some("cell-2".to_string())],
            whitelist: vec![ItemKey::vanilla("minecraft:diamond")],
            updated_at: 1_700_000_300,
        };

        db.upsert_drive(&drive).unwrap();
        assert_eq!(db.get_drive(&drive_coord).unwrap().as_ref(), Some(&drive));
        assert_eq!(db.load_all_drives().unwrap(), vec![drive]);
        assert!(db.delete_drive(&drive_coord).unwrap());
        assert!(db.load_all_drives().unwrap().is_empty());

        let mut chan = EnderChannelRecord {
            channel_id: "chan-main".to_string(),
            owner_uuid: Some("player-uuid-1".to_string()),
            name: "Main Storage".to_string(),
            cell_uuids: vec![Some("cell-1".to_string()), Some("cell-2".to_string())],
            whitelist: vec![ItemKey::vanilla("minecraft:netherite_ingot")],
            updated_at: 1_700_000_400,
        };

        db.upsert_ender_channel(&chan).unwrap();
        assert_eq!(
            db.get_ender_channel("chan-main").unwrap().as_ref(),
            Some(&chan)
        );

        chan.name = "Vault".to_string();
        db.upsert_ender_channel(&chan).unwrap();
        assert_eq!(db.load_all_ender_channels().unwrap(), vec![chan]);
        assert!(db.delete_ender_channel("chan-main").unwrap());
        assert!(db.get_ender_channel("chan-main").unwrap().is_none());
    }

    #[test]
    fn wireless_links_and_chain_bindings_crud_round_trip() {
        let db = NetworksDatabase::open_in_memory().unwrap();
        let tx = BlockCoord::new("minecraft:overworld", 0, 64, 0);
        let rx1 = BlockCoord::new("minecraft:the_end", 50, 80, -10);
        let rx2 = BlockCoord::new("minecraft:overworld", 200, 70, 300);

        db.set_wireless_link(&tx, &rx1).unwrap();
        assert_eq!(db.get_wireless_link(&tx).unwrap().as_ref(), Some(&rx1));

        db.set_wireless_link(&tx, &rx2).unwrap();
        assert_eq!(
            db.load_all_wireless_links().unwrap(),
            vec![(tx.clone(), rx2.clone())]
        );
        assert!(db.delete_wireless_link(&tx).unwrap());
        assert!(db.load_all_wireless_links().unwrap().is_empty());

        let targets = vec![rx1.clone(), rx2.clone()];
        db.set_chain_bindings(&tx, &targets).unwrap();
        assert_eq!(db.get_chain_bindings(&tx).unwrap(), Some(targets.clone()));
        assert_eq!(
            db.load_all_chain_bindings().unwrap(),
            vec![(tx.clone(), targets)]
        );
        assert!(db.delete_chain_bindings(&tx).unwrap());
        assert!(db.load_all_chain_bindings().unwrap().is_empty());
    }

    #[test]
    fn blueprints_crud_round_trip() {
        let db = NetworksDatabase::open_in_memory().unwrap();
        let mut bp = BlueprintRecord {
            blueprint_id: "bp-quantum-1".to_string(),
            craft_type: CraftType::QuantumWorkbench,
            inputs: vec![
                Some(ItemKey::vanilla("minecraft:iron_block")),
                Some(ItemKey::vanilla("minecraft:redstone_block")),
                None,
            ],
            output: Some(StoredItemStack::new(
                ItemKey::custom("minecraft:chest", "NTW_QUANTUM_STORAGE_1", None),
                1,
            )),
            updated_at: 1_700_000_500,
        };

        db.upsert_blueprint(&bp).unwrap();
        assert_eq!(db.get_blueprint("bp-quantum-1").unwrap().as_ref(), Some(&bp));

        bp.craft_type = CraftType::ExpansionWorkbench;
        db.upsert_blueprint(&bp).unwrap();
        assert_eq!(db.load_all_blueprints().unwrap(), vec![bp]);
        assert!(db.delete_blueprint("bp-quantum-1").unwrap());
        assert!(db.get_blueprint("bp-quantum-1").unwrap().is_none());
    }

    #[test]
    fn journal_wal_checkpoint_prune_backup_and_stats() {
        let db_path = temp_db_path("main");
        let backup_path = temp_db_path("backup");
        cleanup_db_files(&db_path);
        cleanup_db_files(&backup_path);

        let db = NetworksDatabase::open(&db_path).expect("open file db");
        assert_eq!(db.schema_version().unwrap(), SCHEMA_VERSION);

        let block = NetworkMachineData::new(
            BlockCoord::new("minecraft:overworld", 42, 64, -7),
            "NTW_CONTROLLER",
            NodeType::Controller,
        );
        db.upsert_block(&block).unwrap();

        let now = now_epoch_secs();
        let old_id = db
            .append_journal_at(
                "PUT",
                "cell-1",
                &serde_json::json!({ "amount": 100 }),
                now - 3600,
            )
            .unwrap();
        let recent_id = db
            .append_journal("PUT", "cell-1", &serde_json::json!({ "amount": 200 }))
            .unwrap();
        assert!(recent_id > old_id);

        let stats_before = db.stats().unwrap();
        assert_eq!(stats_before.schema_version, SCHEMA_VERSION);
        assert_eq!(stats_before.blocks, 1);
        assert_eq!(stats_before.journal_entries, 2);

        // Prune entries older than 600s and checkpoint WAL
        let pruned = db.checkpoint_and_prune(600).unwrap();
        assert_eq!(pruned, 1);
        let remaining = db.list_recent_journal(10).unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].id, recent_id);

        // Explicit WAL checkpoint
        db.checkpoint_wal().unwrap();

        // Backup to a separate file and verify snapshot contents
        db.backup_to(&backup_path).expect("backup_to");
        assert!(backup_path.exists());

        let restored = NetworksDatabase::open(&backup_path).expect("open backup");
        let restored_stats = restored.stats().unwrap();
        assert_eq!(restored_stats.blocks, 1);
        assert_eq!(restored_stats.journal_entries, 1);
        let restored_blocks = restored.load_all_blocks().unwrap();
        assert_eq!(restored_blocks.len(), 1);
        assert_eq!(restored_blocks[0].item_id, "NTW_CONTROLLER");
        assert_eq!(restored_blocks[0].node_type, NodeType::Controller);

        drop(restored);
        drop(db);
        cleanup_db_files(&db_path);
        cleanup_db_files(&backup_path);
    }
}
