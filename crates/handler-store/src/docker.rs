use chrono::Utc;
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::error::StoreResult;
use crate::store::GraphStore;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DockerToolSlotRecord {
    pub slot_id: String,
    pub display_name: String,
    pub category: String,
    pub image_ref: String,
    pub description: String,
    pub default_shell: String,
    pub default_network: String,
    pub is_builtin: bool,
    pub enabled: bool,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DockerSessionRecord {
    pub session_id: String,
    pub container_id: String,
    pub slot_id: String,
    pub image_ref: String,
    pub workspace_rel: String,
    pub network_mode: String,
    pub status: String,
    pub started_at: i64,
    pub last_exec_at: Option<i64>,
}

pub fn default_docker_tool_slots() -> Vec<DockerToolSlotRecord> {
    let now = Utc::now().timestamp();
    vec![
        DockerToolSlotRecord {
            slot_id: "pwn".to_string(),
            display_name: "Pwn / Reverse".to_string(),
            category: "binary-re".to_string(),
            image_ref: "skysider/pwndocker:latest".to_string(),
            description: "gdb + pwndbg + pwntools + ropper + one_gadget + glibc multi-version".to_string(),
            default_shell: "bash".to_string(),
            default_network: "none".to_string(),
            is_builtin: true,
            enabled: true,
            updated_at: now,
        },
        DockerToolSlotRecord {
            slot_id: "forensics".to_string(),
            display_name: "Forensics / Misc".to_string(),
            category: "forensics-ir".to_string(),
            image_ref: "kalilinux/kali-rolling:latest".to_string(),
            description: "binwalk + volatility3 + tshark + foremost + exiftool + steghide".to_string(),
            default_shell: "bash".to_string(),
            default_network: "none".to_string(),
            is_builtin: true,
            enabled: true,
            updated_at: now,
        },
        DockerToolSlotRecord {
            slot_id: "iot".to_string(),
            display_name: "IoT / Firmware".to_string(),
            category: "mobile-iot".to_string(),
            image_ref: "ubuntu:22.04".to_string(),
            description: "qemu-user-static + squashfs-tools + jefferson + sasquatch".to_string(),
            default_shell: "bash".to_string(),
            default_network: "none".to_string(),
            is_builtin: true,
            enabled: true,
            updated_at: now,
        },
        DockerToolSlotRecord {
            slot_id: "sage".to_string(),
            display_name: "Crypto / Math".to_string(),
            category: "crypto-web3".to_string(),
            image_ref: "sagemath/sagemath:latest".to_string(),
            description: "SageMath + PyCryptodome + fpylll + z3-solver + gmpy2".to_string(),
            default_shell: "bash".to_string(),
            default_network: "none".to_string(),
            is_builtin: true,
            enabled: true,
            updated_at: now,
        },
        DockerToolSlotRecord {
            slot_id: "java8".to_string(),
            display_name: "Java 8 / Legacy Deser".to_string(),
            category: "web-api".to_string(),
            image_ref: "eclipse-temurin:8-jdk".to_string(),
            description: "JDK 8 (Object-based BAVE/CommonsCollections/Shiro/Ysoserial gadget synthesis)".to_string(),
            default_shell: "bash".to_string(),
            default_network: "none".to_string(),
            is_builtin: true,
            enabled: true,
            updated_at: now,
        },
        DockerToolSlotRecord {
            slot_id: "java".to_string(),
            display_name: "Java 17 / Decompile".to_string(),
            category: "web-api".to_string(),
            image_ref: "eclipse-temurin:17-jdk".to_string(),
            description: "JDK 17 + javap + ysoserial + marshalsec + jadx-cli + CFR".to_string(),
            default_shell: "bash".to_string(),
            default_network: "none".to_string(),
            is_builtin: true,
            enabled: true,
            updated_at: now,
        },
        DockerToolSlotRecord {
            slot_id: "python".to_string(),
            display_name: "Python 3 Sandbox".to_string(),
            category: "web-api".to_string(),
            image_ref: "python:3.12-slim-bookworm".to_string(),
            description: "Isolated Python 3.12 runtime for reproducible PoC/crypto/script verification".to_string(),
            default_shell: "bash".to_string(),
            default_network: "none".to_string(),
            is_builtin: true,
            enabled: true,
            updated_at: now,
        },
        DockerToolSlotRecord {
            slot_id: "deno".to_string(),
            display_name: "Web / JS Sandbox".to_string(),
            category: "web-api".to_string(),
            image_ref: "denoland/deno:latest".to_string(),
            description: "Deno + Node.js AST deobfuscation + quickjs isolated JS evaluation".to_string(),
            default_shell: "sh".to_string(),
            default_network: "none".to_string(),
            is_builtin: true,
            enabled: true,
            updated_at: now,
        },
    ]
}

impl GraphStore {
    pub fn ensure_default_docker_slots(&self) -> StoreResult<()> {
        let defaults = default_docker_tool_slots();
        for slot in defaults {
            self.conn().execute(
                "INSERT OR IGNORE INTO docker_tool_slots
                 (slot_id, display_name, category, image_ref, description, default_shell, default_network, is_builtin, enabled, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    slot.slot_id,
                    slot.display_name,
                    slot.category,
                    slot.image_ref,
                    slot.description,
                    slot.default_shell,
                    slot.default_network,
                    if slot.is_builtin { 1 } else { 0 },
                    if slot.enabled { 1 } else { 0 },
                    slot.updated_at,
                ],
            )?;
        }
        Ok(())
    }

    pub fn list_docker_tool_slots(&self) -> StoreResult<Vec<DockerToolSlotRecord>> {
        self.ensure_default_docker_slots()?;
        let mut stmt = self.conn().prepare(
            "SELECT slot_id, display_name, category, image_ref, description, default_shell, default_network, is_builtin, enabled, updated_at
             FROM docker_tool_slots
             ORDER BY is_builtin DESC, slot_id ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(DockerToolSlotRecord {
                slot_id: r.get(0)?,
                display_name: r.get(1)?,
                category: r.get(2)?,
                image_ref: r.get(3)?,
                description: r.get(4)?,
                default_shell: r.get(5)?,
                default_network: r.get(6)?,
                is_builtin: r.get::<_, i64>(7)? != 0,
                enabled: r.get::<_, i64>(8)? != 0,
                updated_at: r.get(9)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn upsert_docker_tool_slot(&self, slot: &DockerToolSlotRecord) -> StoreResult<()> {
        let now = Utc::now().timestamp();
        self.conn().execute(
            "INSERT INTO docker_tool_slots
             (slot_id, display_name, category, image_ref, description, default_shell, default_network, is_builtin, enabled, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT(slot_id) DO UPDATE SET
               display_name = excluded.display_name,
               category = excluded.category,
               image_ref = excluded.image_ref,
               description = excluded.description,
               default_shell = excluded.default_shell,
               default_network = excluded.default_network,
               enabled = excluded.enabled,
               updated_at = excluded.updated_at",
            params![
                slot.slot_id,
                slot.display_name,
                slot.category,
                slot.image_ref,
                slot.description,
                slot.default_shell,
                slot.default_network,
                if slot.is_builtin { 1 } else { 0 },
                if slot.enabled { 1 } else { 0 },
                now,
            ],
        )?;
        Ok(())
    }

    pub fn get_docker_tool_slot(&self, slot_id: &str) -> StoreResult<Option<DockerToolSlotRecord>> {
        self.ensure_default_docker_slots()?;
        self.conn()
            .query_row(
                "SELECT slot_id, display_name, category, image_ref, description, default_shell, default_network, is_builtin, enabled, updated_at
                 FROM docker_tool_slots WHERE slot_id = ?1",
                params![slot_id],
                |r| {
                    Ok(DockerToolSlotRecord {
                        slot_id: r.get(0)?,
                        display_name: r.get(1)?,
                        category: r.get(2)?,
                        image_ref: r.get(3)?,
                        description: r.get(4)?,
                        default_shell: r.get(5)?,
                        default_network: r.get(6)?,
                        is_builtin: r.get::<_, i64>(7)? != 0,
                        enabled: r.get::<_, i64>(8)? != 0,
                        updated_at: r.get(9)?,
                    })
                },
            )
            .optional()
            .map_err(Into::into)
    }

    pub fn upsert_docker_session(&self, session: &DockerSessionRecord) -> StoreResult<()> {
        self.conn().execute(
            "INSERT INTO docker_sessions
             (session_id, container_id, slot_id, image_ref, workspace_rel, network_mode, status, started_at, last_exec_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(session_id) DO UPDATE SET
               container_id = excluded.container_id,
               status = excluded.status,
               last_exec_at = excluded.last_exec_at",
            params![
                session.session_id,
                session.container_id,
                session.slot_id,
                session.image_ref,
                session.workspace_rel,
                session.network_mode,
                session.status,
                session.started_at,
                session.last_exec_at,
            ],
        )?;
        Ok(())
    }

    pub fn get_docker_session(&self, session_id: &str) -> StoreResult<Option<DockerSessionRecord>> {
        self.conn()
            .query_row(
                "SELECT session_id, container_id, slot_id, image_ref, workspace_rel, network_mode, status, started_at, last_exec_at
                 FROM docker_sessions WHERE session_id = ?1",
                params![session_id],
                |r| {
                    Ok(DockerSessionRecord {
                        session_id: r.get(0)?,
                        container_id: r.get(1)?,
                        slot_id: r.get(2)?,
                        image_ref: r.get(3)?,
                        workspace_rel: r.get(4)?,
                        network_mode: r.get(5)?,
                        status: r.get(6)?,
                        started_at: r.get(7)?,
                        last_exec_at: r.get(8)?,
                    })
                },
            )
            .optional()
            .map_err(Into::into)
    }

    pub fn list_docker_sessions(&self, active_only: bool) -> StoreResult<Vec<DockerSessionRecord>> {
        let sql = if active_only {
            "SELECT session_id, container_id, slot_id, image_ref, workspace_rel, network_mode, status, started_at, last_exec_at
             FROM docker_sessions WHERE status = 'running' ORDER BY started_at DESC"
        } else {
            "SELECT session_id, container_id, slot_id, image_ref, workspace_rel, network_mode, status, started_at, last_exec_at
             FROM docker_sessions ORDER BY started_at DESC LIMIT 64"
        };
        let mut stmt = self.conn().prepare(sql)?;
        let rows = stmt.query_map([], |r| {
            Ok(DockerSessionRecord {
                session_id: r.get(0)?,
                container_id: r.get(1)?,
                slot_id: r.get(2)?,
                image_ref: r.get(3)?,
                workspace_rel: r.get(4)?,
                network_mode: r.get(5)?,
                status: r.get(6)?,
                started_at: r.get(7)?,
                last_exec_at: r.get(8)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn mark_docker_session_stopped(&self, session_id: &str) -> StoreResult<()> {
        let now = Utc::now().timestamp();
        self.conn().execute(
            "UPDATE docker_sessions SET status = 'stopped', last_exec_at = ?2 WHERE session_id = ?1",
            params![session_id, now],
        )?;
        Ok(())
    }

    pub fn touch_docker_session(&self, session_id: &str) -> StoreResult<()> {
        let now = Utc::now().timestamp();
        self.conn().execute(
            "UPDATE docker_sessions SET last_exec_at = ?2 WHERE session_id = ?1",
            params![session_id, now],
        )?;
        Ok(())
    }

    pub fn get_cve_cache(&self, cache_key: &str, allow_stale: bool) -> StoreResult<Option<(String, bool)>> {
        let now = Utc::now().timestamp();
        let row: Option<(String, i64, i64)> = self
            .conn()
            .query_row(
                "SELECT payload_json, fetched_at, ttl_secs FROM cve_cache WHERE cache_key = ?1",
                params![cache_key],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        Ok(row.and_then(|(payload, fetched_at, ttl_secs)| {
            let expired = now.saturating_sub(fetched_at) > ttl_secs;
            if !expired || allow_stale {
                Some((payload, expired))
            } else {
                None
            }
        }))
    }

    pub fn put_cve_cache(&self, cache_key: &str, payload_json: &str, ttl_secs: i64) -> StoreResult<()> {
        let now = Utc::now().timestamp();
        self.conn().execute(
            "INSERT INTO cve_cache (cache_key, payload_json, fetched_at, ttl_secs)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(cache_key) DO UPDATE SET
               payload_json = excluded.payload_json,
               fetched_at = excluded.fetched_at,
               ttl_secs = excluded.ttl_secs",
            params![cache_key, payload_json, now, ttl_secs.max(60)],
        )?;
        Ok(())
    }
}
