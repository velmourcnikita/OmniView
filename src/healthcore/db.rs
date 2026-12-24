use crate::healthcore::protocol::{
    now, EventRecord, HealthStatus, NodeState, OptimizationCommand, QueuedCommand,
    ONLINE_WINDOW_SECS,
};
use rusqlite::{params, Connection, OptionalExtension};
use std::{
    path::Path,
    sync::{Mutex, MutexGuard},
};

/// SQLite-backed storage shared by HTTP handlers.
pub struct Db {
    conn: Mutex<Connection>,
}

impl Db {
    pub fn open(path: &Path) -> Result<Self, String> {
        let is_memory = path.as_os_str() == ":memory:";
        if !is_memory {
            if let Some(parent) = path.parent() {
                if !parent.as_os_str().is_empty() {
                    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                }
            }
        }
        let conn = Connection::open(path).map_err(|e| e.to_string())?;
        conn.execute_batch(
            "PRAGMA busy_timeout = 5000;
             PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             CREATE TABLE IF NOT EXISTS nodes (
                 id TEXT PRIMARY KEY,
                 hostname TEXT NOT NULL,
                 room TEXT NOT NULL,
                 arch TEXT NOT NULL,
                 os_version TEXT NOT NULL,
                 cpu_usage REAL NOT NULL,
                 cpu_freq_mhz INTEGER NOT NULL DEFAULT 0,
                 uptime_secs INTEGER NOT NULL DEFAULT 0,
                 ram_total_mb INTEGER NOT NULL,
                 ram_used_mb INTEGER NOT NULL,
                 disk_free_gb REAL NOT NULL,
                 health_score INTEGER NOT NULL,
                 status TEXT NOT NULL,
                 last_seen INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS events (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 node_id TEXT NOT NULL,
                 event_type TEXT NOT NULL,
                 message TEXT NOT NULL,
                 created_at INTEGER NOT NULL,
                 amount_mb INTEGER NOT NULL DEFAULT 0
             );
             CREATE TABLE IF NOT EXISTS commands (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 target TEXT NOT NULL,
                 payload TEXT NOT NULL,
                 created_at INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS command_deliveries (
                 command_id INTEGER NOT NULL,
                 node_id TEXT NOT NULL,
                 delivered_at INTEGER NOT NULL,
                 PRIMARY KEY (command_id, node_id)
             );
             CREATE INDEX IF NOT EXISTS idx_nodes_room ON nodes(room);",
        )
        .map_err(|e| e.to_string())?;
        // Safe migrations for SQLite files created by earlier HealthCore versions.
        Self::add_column_if_missing(&conn, "events", "amount_mb", "INTEGER NOT NULL DEFAULT 0")?;
        Self::add_column_if_missing(&conn, "nodes", "cpu_freq_mhz", "INTEGER NOT NULL DEFAULT 0")?;
        Self::add_column_if_missing(&conn, "nodes", "uptime_secs", "INTEGER NOT NULL DEFAULT 0")?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    fn add_column_if_missing(
        conn: &Connection,
        table: &str,
        column: &str,
        declaration: &str,
    ) -> Result<(), String> {
        let pragma = format!("PRAGMA table_info({table})");
        let mut stmt = conn.prepare(&pragma).map_err(|e| e.to_string())?;
        let names = stmt
            .query_map([], |row| row.get::<_, String>(1))
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        drop(stmt);
        if !names.iter().any(|name| name == column) {
            let sql = format!("ALTER TABLE {table} ADD COLUMN {column} {declaration}");
            conn.execute(&sql, []).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    fn lock(&self) -> Result<MutexGuard<'_, Connection>, String> {
        self.conn.lock().map_err(|e| e.to_string())
    }

    pub fn upsert_node(&self, state: &NodeState) -> Result<(), String> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO nodes (
                 id, hostname, room, arch, os_version, cpu_usage,
                 cpu_freq_mhz, uptime_secs,
                 ram_total_mb, ram_used_mb, disk_free_gb, health_score,
                 status, last_seen
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
             ON CONFLICT(id) DO UPDATE SET
                 hostname = excluded.hostname,
                 room = excluded.room,
                 arch = excluded.arch,
                 os_version = excluded.os_version,
                 cpu_usage = excluded.cpu_usage,
                 cpu_freq_mhz = excluded.cpu_freq_mhz,
                 uptime_secs = excluded.uptime_secs,
                 ram_total_mb = excluded.ram_total_mb,
                 ram_used_mb = excluded.ram_used_mb,
                 disk_free_gb = excluded.disk_free_gb,
                 health_score = excluded.health_score,
                 status = excluded.status,
                 last_seen = excluded.last_seen",
            params![
                state.id,
                state.hostname,
                state.room,
                state.arch,
                state.os_version,
                state.cpu_usage as f64,
                state.cpu_freq_mhz as i64,
                state.uptime_secs as i64,
                state.ram_total_mb as i64,
                state.ram_used_mb as i64,
                state.disk_free_gb,
                state.health_score as i64,
                state.status.as_str(),
                state.last_seen,
            ],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn node_status(&self, id: &str) -> Result<Option<HealthStatus>, String> {
        let conn = self.lock()?;
        let mut stmt = conn
            .prepare("SELECT status FROM nodes WHERE id = ?1")
            .map_err(|e| e.to_string())?;
        let status = stmt
            .query_row(params![id], |row| row.get::<_, String>(0))
            .optional()
            .map_err(|e| e.to_string())?;
        Ok(status.map(|s| HealthStatus::parse(&s)))
    }

    pub fn nodes(&self, room: Option<&str>) -> Result<Vec<NodeState>, String> {
        let conn = self.lock()?;
        let mut stmt = match room {
            Some(_room) => conn.prepare(
                "SELECT id, hostname, room, arch, os_version, cpu_usage,
                        cpu_freq_mhz, uptime_secs,
                        ram_total_mb, ram_used_mb, disk_free_gb, health_score,
                        status, last_seen
                 FROM nodes WHERE room = ?1 ORDER BY room, id",
            ),
            None => conn.prepare(
                "SELECT id, hostname, room, arch, os_version, cpu_usage,
                        cpu_freq_mhz, uptime_secs,
                        ram_total_mb, ram_used_mb, disk_free_gb, health_score,
                        status, last_seen
                 FROM nodes ORDER BY room, id",
            ),
        }
        .map_err(|e| e.to_string())?;
        let rows = match room {
            Some(room) => stmt.query(params![room]),
            None => stmt.query([]),
        }
        .map_err(|e| e.to_string())?;
        let nodes = rows
            .mapped(|row| {
                Ok(NodeState {
                    id: row.get(0)?,
                    hostname: row.get(1)?,
                    room: row.get(2)?,
                    arch: row.get(3)?,
                    os_version: row.get(4)?,
                    cpu_usage: row.get::<_, f64>(5)? as f32,
                    cpu_freq_mhz: row.get::<_, i64>(6)? as u64,
                    uptime_secs: row.get::<_, i64>(7)? as u64,
                    ram_total_mb: row.get::<_, i64>(8)? as u64,
                    ram_used_mb: row.get::<_, i64>(9)? as u64,
                    disk_free_gb: row.get(10)?,
                    health_score: row.get::<_, i64>(11)? as u8,
                    status: HealthStatus::parse(&row.get::<_, String>(12)?),
                    last_seen: row.get(13)?,
                })
            })
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        Ok(nodes)
    }

    /// Returns (total nodes, online nodes, average health score).
    pub fn summary(&self) -> Result<(usize, usize, u8), String> {
        let conn = self.lock()?;
        let online_since = now() - ONLINE_WINDOW_SECS;
        let (total, online, average): (i64, Option<i64>, Option<f64>) = conn
            .query_row(
                "SELECT COUNT(*),
                        SUM(CASE WHEN last_seen >= ?1 THEN 1 ELSE 0 END),
                        AVG(health_score)
                 FROM nodes",
                params![online_since],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .map_err(|e| e.to_string())?;
        Ok((
            total as usize,
            online.unwrap_or(0) as usize,
            average.unwrap_or(0.0).round().clamp(0.0, 100.0) as u8,
        ))
    }

    /// Queue a command for a node id, `room:<name>`, or `all`.
    pub fn enqueue_command(
        &self,
        target: &str,
        command: &OptimizationCommand,
    ) -> Result<usize, String> {
        let target = normalize_target(target);
        if target != "all" && !target.starts_with("room:") {
            let exists = self.node_status(&target)?.is_some();
            if !exists {
                return Err(format!("unknown node: {target}"));
            }
        }
        let payload = serde_json::to_string(command).map_err(|e| e.to_string())?;
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO commands (target, payload, created_at) VALUES (?1, ?2, ?3)",
            params![target, payload, now()],
        )
        .map_err(|e| e.to_string())?;
        let matched: i64 = match target.as_str() {
            "all" => conn
                .query_row("SELECT COUNT(*) FROM nodes", [], |row| row.get(0))
                .map_err(|e| e.to_string())?,
            t if t.starts_with("room:") => conn
                .query_row(
                    "SELECT COUNT(*) FROM nodes WHERE room = ?1",
                    params![&t["room:".len()..]],
                    |row| row.get(0),
                )
                .map_err(|e| e.to_string())?,
            _ => 1,
        };
        Ok(matched as usize)
    }

    /// Returns queued commands for a node and marks them delivered.
    pub fn take_commands(&self, node_id: &str, room: &str) -> Result<Vec<QueuedCommand>, String> {
        let room_target = if room.is_empty() {
            String::new()
        } else {
            format!("room:{room}")
        };
        let mut conn = self.lock()?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let rows = {
            let mut stmt = tx
                .prepare(
                    "SELECT c.id, c.payload, c.created_at FROM commands c
                     WHERE (c.target = ?1 OR c.target = ?2 OR c.target = 'all')
                       AND NOT EXISTS (
                           SELECT 1 FROM command_deliveries d
                           WHERE d.command_id = c.id AND d.node_id = ?1
                       )
                     ORDER BY c.id",
                )
                .map_err(|e| e.to_string())?;
            let mapped = stmt
                .query_map(params![node_id, room_target], |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, i64>(2)?,
                    ))
                })
                .map_err(|e| e.to_string())?;
            mapped
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| e.to_string())?
        };
        let mut commands = Vec::with_capacity(rows.len());
        for (id, payload, created_at) in rows {
            let command =
                serde_json::from_str::<OptimizationCommand>(&payload).map_err(|e| e.to_string())?;
            tx.execute(
                "INSERT INTO command_deliveries (command_id, node_id, delivered_at)
                 VALUES (?1, ?2, ?3)",
                params![id, node_id, now()],
            )
            .map_err(|e| e.to_string())?;
            commands.push(QueuedCommand {
                id,
                node_id: node_id.to_string(),
                command,
                created_at,
            });
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(commands)
    }

    pub fn record_event(
        &self,
        node_id: &str,
        event_type: &str,
        message: &str,
    ) -> Result<(), String> {
        self.record_event_amount(node_id, event_type, message, 0)
    }

    /// Records an optimization event together with freed megabytes (if any).
    pub fn record_event_amount(
        &self,
        node_id: &str,
        event_type: &str,
        message: &str,
        amount_mb: i64,
    ) -> Result<(), String> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO events (node_id, event_type, message, created_at, amount_mb)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![node_id, event_type, message, now(), amount_mb.max(0)],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn events(&self, limit: i64) -> Result<Vec<EventRecord>, String> {
        let conn = self.lock()?;
        let mut stmt = conn
            .prepare(
                "SELECT id, node_id, event_type, message, created_at, amount_mb
                 FROM events ORDER BY id DESC LIMIT ?1",
            )
            .map_err(|e| e.to_string())?;
        let events = stmt
            .query_map(params![limit.clamp(1, 500)], |row| {
                Ok(EventRecord {
                    id: row.get(0)?,
                    node_id: row.get(1)?,
                    event_type: row.get(2)?,
                    message: row.get(3)?,
                    created_at: row.get(4)?,
                    amount_mb: row.get(5)?,
                })
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        Ok(events)
    }

    /// Total freed temporary files and RAM in megabytes for the current session.
    pub fn freed_totals(&self) -> Result<(i64, i64), String> {
        let conn = self.lock()?;
        let (temp, ram): (i64, i64) = conn
            .query_row(
                "SELECT
                     COALESCE(SUM(CASE WHEN event_type = 'clean_temp' THEN amount_mb ELSE 0 END), 0),
                     COALESCE(SUM(CASE WHEN event_type = 'optimize_memory' THEN amount_mb ELSE 0 END), 0)
                 FROM events",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .map_err(|e| e.to_string())?;
        Ok((temp, ram))
    }

    /// Human-readable hostname for a node id, used in command log messages.
    pub fn hostname(&self, id: &str) -> Result<Option<String>, String> {
        let conn = self.lock()?;
        let mut stmt = conn
            .prepare("SELECT hostname FROM nodes WHERE id = ?1")
            .map_err(|e| e.to_string())?;
        let name = stmt
            .query_row(params![id], |row| row.get::<_, String>(0))
            .optional()
            .map_err(|e| e.to_string())?;
        Ok(name)
    }
}

pub fn normalize_target(target: &str) -> String {
    let trimmed = target.trim();
    if trimmed == "*" {
        "all".into()
    } else {
        trimmed.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::healthcore::protocol::{HealthStatus, TelemetryPayload};

    fn payload(id: &str, room: &str, cpu: f32) -> TelemetryPayload {
        TelemetryPayload {
            node_id: id.into(),
            hostname: id.to_uppercase(),
            room: room.into(),
            arch: "x86_64".into(),
            os_version: "Windows 10".into(),
            cpu_usage: cpu,
            cpu_freq_mhz: 3200,
            uptime_secs: 129_600,
            ram_total_mb: 8192,
            ram_used_mb: 4096,
            disk_free_gb: 50.0,
        }
    }

    #[test]
    fn upsert_filter_and_summary() {
        let db = Db::open(Path::new(":memory:")).unwrap();
        let state = NodeState::from_telemetry(&payload("pc-1", "101", 10.0), now());
        let other = NodeState::from_telemetry(&payload("pc-2", "202", 95.0), now());
        db.upsert_node(&state).unwrap();
        db.upsert_node(&other).unwrap();

        assert_eq!(db.nodes(None).unwrap().len(), 2);
        assert_eq!(db.nodes(Some("101")).unwrap()[0].id, "pc-1");
        assert_eq!(db.node_status("pc-1").unwrap(), Some(HealthStatus::Ok));
        let (total, online, avg) = db.summary().unwrap();
        assert_eq!(total, 2);
        assert_eq!(online, 2);
        assert!(avg > 0 && avg <= 100);

        let updated = NodeState::from_telemetry(&payload("pc-1", "101", 90.0), now());
        db.upsert_node(&updated).unwrap();
        assert_eq!(db.nodes(Some("101")).unwrap()[0].cpu_usage, 90.0);
        assert_eq!(db.nodes(Some("101")).unwrap()[0].cpu_freq_mhz, 3200);
        assert_eq!(db.nodes(Some("101")).unwrap()[0].uptime_secs, 129_600);
        assert_eq!(db.nodes(None).unwrap().len(), 2);
    }

    #[test]
    fn migrates_legacy_nodes_schema() {
        let path = std::env::temp_dir().join(format!(
            "omniview-healthcore-legacy-{}-{}.db",
            std::process::id(),
            now()
        ));
        let _ = std::fs::remove_file(&path);
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(
                "CREATE TABLE nodes (
                    id TEXT PRIMARY KEY, hostname TEXT NOT NULL, room TEXT NOT NULL,
                    arch TEXT NOT NULL, os_version TEXT NOT NULL, cpu_usage REAL NOT NULL,
                    ram_total_mb INTEGER NOT NULL, ram_used_mb INTEGER NOT NULL,
                    disk_free_gb REAL NOT NULL, health_score INTEGER NOT NULL,
                    status TEXT NOT NULL, last_seen INTEGER NOT NULL
                 );
                 INSERT INTO nodes VALUES ('old', 'OLD-PC', '101', 'x64', 'Windows',
                     10.0, 8192, 2048, 50.0, 90, 'ok', 123);",
            )
            .unwrap();
        }
        let db = Db::open(&path).unwrap();
        let stored = db.nodes(None).unwrap();
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0].cpu_freq_mhz, 0);
        assert_eq!(stored[0].uptime_secs, 0);
        db.upsert_node(&NodeState::from_telemetry(
            &payload("old", "101", 15.0),
            now(),
        ))
        .unwrap();
        let updated = db.nodes(None).unwrap();
        assert_eq!(updated[0].cpu_freq_mhz, 3200);
        assert_eq!(updated[0].uptime_secs, 129_600);
        drop(db);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn command_queue_targets_and_delivery() {
        let db = Db::open(Path::new(":memory:")).unwrap();
        db.upsert_node(&NodeState::from_telemetry(
            &payload("pc-1", "101", 10.0),
            now(),
        ))
        .unwrap();
        db.upsert_node(&NodeState::from_telemetry(
            &payload("pc-2", "101", 10.0),
            now(),
        ))
        .unwrap();
        db.upsert_node(&NodeState::from_telemetry(
            &payload("pc-3", "202", 10.0),
            now(),
        ))
        .unwrap();

        assert_eq!(
            db.enqueue_command("room:101", &OptimizationCommand::CleanTemp)
                .unwrap(),
            2
        );
        assert!(db
            .enqueue_command("pc-unknown", &OptimizationCommand::CleanTemp)
            .is_err());
        assert_eq!(
            db.enqueue_command("*", &OptimizationCommand::OptimizeMemory)
                .unwrap(),
            3
        );
        let batch = db.take_commands("pc-1", "101").unwrap();
        assert_eq!(
            batch.iter().map(|c| &c.command).collect::<Vec<_>>(),
            vec![
                &OptimizationCommand::CleanTemp,
                &OptimizationCommand::OptimizeMemory,
            ]
        );
        assert!(db.take_commands("pc-1", "101").unwrap().is_empty());
        assert_eq!(db.take_commands("pc-2", "101").unwrap().len(), 2);
        assert_eq!(db.take_commands("pc-3", "202").unwrap().len(), 1);
        db.record_event("pc-1", "telemetry", "ok").unwrap();
        db.record_event_amount("pc-1", "clean_temp", "очищено 420 МБ", 420)
            .unwrap();
        db.record_event_amount("pc-2", "optimize_memory", "освобождено 680 МБ", 680)
            .unwrap();
        assert_eq!(db.events(10).unwrap().len(), 3);
        assert_eq!(db.events(10).unwrap()[0].amount_mb, 680);
        assert_eq!(db.freed_totals().unwrap(), (420, 680));
        assert_eq!(db.hostname("pc-1").unwrap().as_deref(), Some("PC-1"));
    }
}
