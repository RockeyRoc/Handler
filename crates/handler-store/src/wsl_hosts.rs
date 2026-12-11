use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::error::StoreResult;
use crate::store::GraphStore;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WslHostRecord {
    pub id: String,
    pub distro_name: String,
    pub default_user: Option<String>,
    pub default_workdir: Option<String>,
    pub connect_on_launch: bool,
    pub enabled: bool,
    pub last_seen_at: Option<i64>,
}

impl GraphStore {
    pub fn upsert_wsl_host(&self, record: &WslHostRecord) -> StoreResult<()> {
        self.conn().execute(
            "INSERT INTO wsl_hosts (id, distro_name, default_user, default_workdir, connect_on_launch, enabled, last_seen_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(distro_name) DO UPDATE SET
                id = excluded.id,
                default_user = excluded.default_user,
                default_workdir = excluded.default_workdir,
                connect_on_launch = excluded.connect_on_launch,
                enabled = excluded.enabled,
                last_seen_at = COALESCE(excluded.last_seen_at, wsl_hosts.last_seen_at)",
            params![
                record.id,
                record.distro_name,
                record.default_user,
                record.default_workdir,
                if record.connect_on_launch { 1i64 } else { 0i64 },
                if record.enabled { 1i64 } else { 0i64 },
                record.last_seen_at,
            ],
        )?;
        Ok(())
    }

    pub fn list_wsl_hosts(&self) -> StoreResult<Vec<WslHostRecord>> {
        let mut stmt = self.conn().prepare(
            "SELECT id, distro_name, default_user, default_workdir, connect_on_launch, enabled, last_seen_at
             FROM wsl_hosts ORDER BY distro_name ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(WslHostRecord {
                id: row.get(0)?,
                distro_name: row.get(1)?,
                default_user: row.get(2)?,
                default_workdir: row.get(3)?,
                connect_on_launch: row.get::<_, i64>(4)? != 0,
                enabled: row.get::<_, i64>(5)? != 0,
                last_seen_at: row.get(6)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn get_wsl_host(&self, id: &str) -> StoreResult<Option<WslHostRecord>> {
        self.conn()
            .query_row(
                "SELECT id, distro_name, default_user, default_workdir, connect_on_launch, enabled, last_seen_at
                 FROM wsl_hosts WHERE id = ?1 OR distro_name = ?1",
                params![id],
                |row| {
                    Ok(WslHostRecord {
                        id: row.get(0)?,
                        distro_name: row.get(1)?,
                        default_user: row.get(2)?,
                        default_workdir: row.get(3)?,
                        connect_on_launch: row.get::<_, i64>(4)? != 0,
                        enabled: row.get::<_, i64>(5)? != 0,
                        last_seen_at: row.get(6)?,
                    })
                },
            )
            .optional()
            .map_err(Into::into)
    }

    pub fn delete_wsl_host(&self, id_or_distro: &str) -> StoreResult<()> {
        self.conn().execute(
            "DELETE FROM wsl_hosts WHERE id = ?1 OR distro_name = ?1",
            params![id_or_distro],
        )?;
        Ok(())
    }
}
