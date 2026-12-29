//! Two-Level Browser State Persistence (Project Profile × Thread Session Snapshot, v0.8.0).
//!
//! 1. **Project-level (`.handler/browser_profile/profile_state.json`)**:
//!    Persists login cookies, `localStorage`, `IndexedDB` metadata, trusted certs, proxy rules,
//!    and bookmarks shared across threads of an SRC/Pentest project (isolated from host Edge &
//!    other projects).
//! 2. **Thread-level (`challenges/<cat>/<run_id>/browser_state.json` or `runs/<run_id>/browser_state.json`)**:
//!    Persists open tabs, active tab index, scroll & form context, `sessionStorage`, linked `:6521`
//!    capture timeline IDs, and — in CTF mode — a strictly isolated per-challenge `ctf_cookie_jar`
//!    so two CTF challenges NEVER leak cookies across threads.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use chrono::Utc;
use serde::{Deserialize, Serialize};

use crate::assets::ProjectMode;
use crate::error::{CoreError, CoreResult};
use crate::workspace::Workspace;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowserCookieEntry {
    pub domain: String,
    pub path: String,
    pub name: String,
    pub value: String,
    #[serde(default)]
    pub http_only: bool,
    #[serde(default)]
    pub secure: bool,
    #[serde(default)]
    pub expires_at: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectBrowserProfile {
    pub project_id: String,
    #[serde(default)]
    pub cookies: Vec<BrowserCookieEntry>,
    /// `origin -> (key -> value)`
    #[serde(default)]
    pub local_storage: BTreeMap<String, BTreeMap<String, String>>,
    #[serde(default)]
    pub indexed_db_origins: Vec<String>,
    #[serde(default)]
    pub trusted_cert_fingerprints: Vec<String>,
    #[serde(default)]
    pub proxy_mode: String,
    #[serde(default)]
    pub bookmarks: Vec<String>,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowserTabSnapshot {
    pub tab_id: String,
    pub url: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub scroll_y: i64,
    #[serde(default)]
    pub form_inputs: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadBrowserSnapshot {
    pub run_id: String,
    pub project_mode: ProjectMode,
    #[serde(default)]
    pub tabs: Vec<BrowserTabSnapshot>,
    #[serde(default)]
    pub active_tab_index: usize,
    /// `origin -> (key -> value)`
    #[serde(default)]
    pub session_storage: BTreeMap<String, BTreeMap<String, String>>,
    /// `:6521` proxy capture timeline IDs bound to this conversation thread.
    #[serde(default)]
    pub proxy_capture_ids: Vec<String>,
    /// Strictly isolated per-challenge Cookie Jar used when `project_mode == ProjectMode::Ctf`.
    #[serde(default)]
    pub ctf_cookie_jar: Vec<BrowserCookieEntry>,
    pub saved_at: String,
}

/// Manages the two-level browser persistence lifecycle on disk inside a `Workspace`.
pub struct BrowserStateManager;

impl BrowserStateManager {
    /// Returns `.handler/browser_profile/profile_state.json`.
    pub fn project_profile_path(ws: &Workspace) -> PathBuf {
        ws.handler_dir()
            .join("browser_profile")
            .join("profile_state.json")
    }

    /// Returns the thread-scoped snapshot path:
    /// - CTF mode: `challenges/<category>/<run_id>/browser_state.json`
    /// - Non-CTF mode: `runs/<run_id>/browser_state.json`
    pub fn thread_snapshot_path(ws: &Workspace, run_id: &str) -> PathBuf {
        if ws.is_ctf_project() {
            if let Ok(work_dir) = ws.ensure_task_work_dir(run_id) {
                if let Some(challenge_dir) = work_dir.parent() {
                    return challenge_dir.join("browser_state.json");
                }
            }
            ws.root()
                .join("challenges")
                .join("misc")
                .join(run_id)
                .join("browser_state.json")
        } else {
            ws.root()
                .join("runs")
                .join(run_id)
                .join("browser_state.json")
        }
    }

    pub fn save_project_profile(
        ws: &Workspace,
        profile: &mut ProjectBrowserProfile,
    ) -> CoreResult<PathBuf> {
        let path = Self::project_profile_path(ws);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|source| CoreError::Io {
                path: parent.to_path_buf(),
                source,
            })?;
        }
        profile.updated_at = Utc::now().to_rfc3339();
        let json = serde_json::to_string_pretty(profile)
            .map_err(|e| CoreError::InvalidConfig(format!("serialize browser profile: {e}")))?;
        fs::write(&path, json).map_err(|source| CoreError::Io {
            path: path.clone(),
            source,
        })?;
        Ok(path)
    }

    pub fn load_project_profile(ws: &Workspace) -> CoreResult<ProjectBrowserProfile> {
        let path = Self::project_profile_path(ws);
        if !path.is_file() {
            return Ok(ProjectBrowserProfile {
                project_id: ws.config().project_slug.clone(),
                updated_at: Utc::now().to_rfc3339(),
                ..Default::default()
            });
        }
        let raw = fs::read_to_string(&path).map_err(|source| CoreError::Io {
            path: path.clone(),
            source,
        })?;
        serde_json::from_str(&raw)
            .map_err(|e| CoreError::InvalidConfig(format!("parse browser profile: {e}")))
    }

    pub fn save_thread_snapshot(
        ws: &Workspace,
        snapshot: &mut ThreadBrowserSnapshot,
    ) -> CoreResult<PathBuf> {
        let path = Self::thread_snapshot_path(ws, &snapshot.run_id);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|source| CoreError::Io {
                path: parent.to_path_buf(),
                source,
            })?;
        }
        snapshot.project_mode = ws.config().project_mode;
        snapshot.saved_at = Utc::now().to_rfc3339();
        let json = serde_json::to_string_pretty(snapshot)
            .map_err(|e| CoreError::InvalidConfig(format!("serialize browser snapshot: {e}")))?;
        fs::write(&path, json).map_err(|source| CoreError::Io {
            path: path.clone(),
            source,
        })?;
        Ok(path)
    }

    pub fn restore_thread_snapshot(
        ws: &Workspace,
        run_id: &str,
    ) -> CoreResult<Option<ThreadBrowserSnapshot>> {
        let path = Self::thread_snapshot_path(ws, run_id);
        if !path.is_file() {
            return Ok(None);
        }
        let raw = fs::read_to_string(&path).map_err(|source| CoreError::Io {
            path: path.clone(),
            source,
        })?;
        serde_json::from_str(&raw)
            .map(Some)
            .map_err(|e| CoreError::InvalidConfig(format!("parse browser snapshot: {e}")))
    }

    /// Resolves the effective Cookie Jar for a thread:
    /// - In `ProjectMode::Ctf`: returns **ONLY** that thread's isolated `ctf_cookie_jar`
    ///   (strict zero-leakage guarantee across challenges and project profile).
    /// - In non-CTF projects (SRC/Pentest/Audit): returns the project-level login cookies
    ///   so multiple threads within the same SRC engagement reuse login sessions cleanly.
    pub fn effective_cookies_for_thread(
        ws: &Workspace,
        run_id: &str,
    ) -> CoreResult<Vec<BrowserCookieEntry>> {
        if ws.is_ctf_project() {
            let snap = Self::restore_thread_snapshot(ws, run_id)?;
            Ok(snap.map(|s| s.ctf_cookie_jar).unwrap_or_default())
        } else {
            let prof = Self::load_project_profile(ws)?;
            Ok(prof.cookies)
        }
    }
}
