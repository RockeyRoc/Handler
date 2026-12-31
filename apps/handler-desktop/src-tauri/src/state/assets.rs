use std::fs;
use std::path::{Path, PathBuf};

use base64::engine::general_purpose::STANDARD as B64_STANDARD;
use base64::Engine;
use handler_brain::{
    summarize_telemetry_for_skillopt, KbApplyResult, KbEvolutionOp, KbEvolutionWriter,
    KbSampleKind, SkillOptTelemetrySummary, StageKbProposalRequest,
};
use handler_core::{
    parse_burp_xml, parse_har_json, parse_httpx_jsonl, parse_scope_txt, sha256_hex,
    AssetAnchorRecord, AssetGraphSummary, AssetNodeRecord, AssetNormalizer, AssetTestStatus,
    AssetType, ChatAttachmentItem, ProjectMode, ScopeGuard, TrafficEvidenceRecord, VulnSeverity,
    Workspace,
};
use handler_store::{GraphStore, KbEvolutionProposalRecord};
use serde::{Deserialize, Serialize};

use crate::doc_reader;
use crate::state::{CrossAssetEdgeDto, DesktopState};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssetGraphViewDto {
    pub project_id: String,
    pub project_mode: String,
    pub summary: AssetGraphSummary,
    pub nodes: Vec<AssetNodeRecord>,
    pub anchors: Vec<AssetAnchorRecord>,
    pub traffic: Vec<TrafficEvidenceRecord>,
    #[serde(default)]
    pub cross_asset_edges: Vec<CrossAssetEdgeDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpsertAssetNodeRequest {
    pub asset_type: String,
    pub display_name: String,
    #[serde(default)]
    pub secondary: Option<String>,
    #[serde(default)]
    pub parent_id: Option<String>,
    #[serde(default)]
    pub metadata_json: Option<String>,
    #[serde(default)]
    pub test_status: Option<String>,
    #[serde(default)]
    pub manual_override: bool,
    #[serde(default)]
    pub business_tier: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ManualUpdateAssetNodeRequest {
    pub asset_id: String,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub metadata_json: Option<String>,
    #[serde(default)]
    pub test_status: Option<String>,
    #[serde(default = "default_true_flag")]
    pub manual_override: bool,
    #[serde(default)]
    pub business_tier: Option<String>,
    #[serde(default)]
    pub suspected_honeypot: Option<bool>,
}

fn default_true_flag() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssetImportResultDto {
    pub nodes_upserted: usize,
    pub traffic_inserted: usize,
    pub summary: AssetGraphSummary,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrafficPairDto {
    pub id: String,
    pub method: String,
    pub url: String,
    pub status_code: Option<i64>,
    pub sha256: String,
    pub source: String,
    pub request_raw: String,
    pub response_raw: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StageKbEvolutionInput {
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub run_id: Option<String>,
    #[serde(default)]
    pub project_mode: Option<String>,
    pub sample_kind: String,
    pub operation: String,
    pub file_name: String,
    pub title: String,
    pub raw_content: String,
    #[serde(default)]
    pub patch_target: Option<String>,
    #[serde(default)]
    pub surprise_score: Option<f64>,
    #[serde(default)]
    pub evidence_sha256: Option<String>,
    #[serde(default)]
    pub workspace_path: Option<String>,
}

impl DesktopState {
    /// Returns the full Master Asset Graph payload for a project workspace in a SINGLE SQLite pass
    /// (zero duplicate table scans, zero duplicate `metadata_json` parsing, read-only WAL handle).
    pub fn asset_graph_get(&self, workspace_path: &Path) -> anyhow::Result<AssetGraphViewDto> {
        let ws = Workspace::open(workspace_path)?;
        let store = GraphStore::open_readonly(&ws.graph_db_path())?;
        let pid = ws.config().project_slug.clone();
        let nodes = store.list_asset_nodes(&pid)?;
        let anchors = store.list_asset_anchors(&pid, None)?;
        let summary = GraphStore::summarize_asset_graph_from_slice(&nodes, &anchors);
        let traffic = store.list_traffic_evidence(None, 200)?;
        let cross_asset_edges = derive_cross_asset_edges(&nodes, &anchors);
        Ok(AssetGraphViewDto {
            project_id: pid,
            project_mode: ws.config().project_mode.as_str().to_string(),
            summary,
            nodes,
            anchors,
            traffic,
            cross_asset_edges,
        })
    }

    /// Aggregates asset graph nodes, anchors, traffic evidence, and summary across ALL
    /// registered workspaces (used by Pentest `全部企业` global view).
    pub fn asset_graph_get_all(&self, mode_filter: Option<&str>) -> anyhow::Result<AssetGraphViewDto> {
        let workspaces = self.list_workspaces().unwrap_or_default();
        let want_pentest = matches!(
            mode_filter.unwrap_or("pentest").to_ascii_lowercase().as_str(),
            "pentest" | "src" | "audit"
        );
        let mut all_nodes = Vec::new();
        let mut seen_node_ids = std::collections::HashSet::new();
        let mut all_anchors = Vec::new();
        let mut seen_anchor_ids = std::collections::HashSet::new();
        let mut all_traffic = Vec::new();

        for ws_dto in workspaces {
            let mode_low = ws_dto.project_mode.to_ascii_lowercase();
            if want_pentest && mode_low == "ctf" {
                continue;
            }
            let ws_path = PathBuf::from(&ws_dto.path);
            let Ok(ws) = Workspace::open(&ws_path) else {
                continue;
            };
            let db_path = ws.graph_db_path();
            if !db_path.is_file() {
                continue;
            }
            let Ok(store) = GraphStore::open_readonly(&db_path) else {
                continue;
            };
            let pid = ws.config().project_slug.clone();
            if let Ok(nodes) = store.list_asset_nodes(&pid) {
                for n in nodes {
                    if seen_node_ids.insert(n.id.clone()) {
                        all_nodes.push(n);
                    }
                }
            }
            if let Ok(anchors) = store.list_asset_anchors(&pid, None) {
                for a in anchors {
                    if seen_anchor_ids.insert(a.id.clone()) {
                        all_anchors.push(a);
                    }
                }
            }
            if let Ok(tr) = store.list_traffic_evidence(None, 80) {
                all_traffic.extend(tr);
            }
        }

        all_traffic.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        all_traffic.truncate(250);
        let summary = GraphStore::summarize_asset_graph_from_slice(&all_nodes, &all_anchors);
        let cross_asset_edges = derive_cross_asset_edges(&all_nodes, &all_anchors);
        Ok(AssetGraphViewDto {
            project_id: "*".to_string(),
            project_mode: "pentest".to_string(),
            summary,
            nodes: all_nodes,
            anchors: all_anchors,
            traffic: all_traffic,
            cross_asset_edges,
        })
    }

    pub fn asset_graph_summary(&self, workspace_path: &Path) -> anyhow::Result<AssetGraphSummary> {
        let ws = Workspace::open(workspace_path)?;
        let store = GraphStore::open_readonly(&ws.graph_db_path())?;
        Ok(store.summarize_asset_graph(&ws.config().project_slug)?)
    }

    /// Manually or programmatically upserts an asset node, enforcing `AssetNormalizer`
    /// deduplication and `scope.md` out-of-scope tagging, then syncing `assets/inventory.json`
    /// and `memory/global_assets.md`.
    pub fn asset_node_upsert(
        &self,
        workspace_path: &Path,
        req: UpsertAssetNodeRequest,
    ) -> anyhow::Result<AssetNodeRecord> {
        let ws = Workspace::open(workspace_path)?;
        let store = GraphStore::open(&ws.graph_db_path())?;
        let pid = ws.config().project_slug.clone();
        let asset_type = AssetType::parse(&req.asset_type).unwrap_or(AssetType::Site);
        let canonical = AssetNormalizer::canonical_key(
            asset_type,
            &req.display_name,
            req.secondary.as_deref(),
        )
        .unwrap_or_else(|| {
            format!(
                "{}|{}",
                asset_type.as_str(),
                req.display_name.trim().to_ascii_lowercase()
            )
        });

        let mut rec = AssetNodeRecord::new(&pid, asset_type, canonical, req.display_name.trim());
        rec.parent_id = req.parent_id;
        rec.metadata_json = req.metadata_json.unwrap_or_else(|| "{}".to_string());
        rec.manual_override = req.manual_override;
        if let Some(ref tier_raw) = req.business_tier {
            rec.business_tier = handler_core::BusinessTier::parse(tier_raw);
        }

        // Check `scope.md` guard to auto-tag out-of-scope nodes unless manually overridden
        if let Some(ref status_raw) = req.test_status {
            rec.test_status = AssetTestStatus::parse(status_raw);
        } else if ws.config().project_mode == ProjectMode::Src {
            if let Ok(scope_raw) = fs::read_to_string(ws.scope_md_path()) {
                let guard = ScopeGuard::from_markdown(&scope_raw);
                if !guard
                    .check_target(ProjectMode::Src, &req.display_name)
                    .is_allowed()
                {
                    rec.test_status = AssetTestStatus::OutOfScope;
                }
            }
        }

        let saved = store.upsert_asset_node(&rec)?;
        self.refresh_asset_mirrors(&ws, &store);
        Ok(saved)
    }

    pub fn asset_node_update_manual(
        &self,
        workspace_path: &Path,
        req: ManualUpdateAssetNodeRequest,
    ) -> anyhow::Result<AssetNodeRecord> {
        let ws = Workspace::open(workspace_path)?;
        let store = GraphStore::open(&ws.graph_db_path())?;
        let status = req.test_status.as_deref().map(AssetTestStatus::parse);
        let mut updated = store.update_asset_node_manual(
            &req.asset_id,
            req.display_name.as_deref(),
            req.metadata_json.as_deref(),
            status,
            req.manual_override,
        )?;
        if let Some(ref tier_raw) = req.business_tier {
            if let Some(tier) = handler_core::BusinessTier::parse(tier_raw) {
                updated = store.update_asset_business_tier(&req.asset_id, Some(tier), req.manual_override)?;
            }
        }
        if let Some(hp) = req.suspected_honeypot {
            updated = store.set_asset_suspected_honeypot(&req.asset_id, hp, None)?;
        }
        self.refresh_asset_mirrors(&ws, &store);
        Ok(updated)
    }

    pub fn asset_node_delete(
        &self,
        workspace_path: &Path,
        asset_id: &str,
    ) -> anyhow::Result<bool> {
        let ws = Workspace::open(workspace_path)?;
        let store = GraphStore::open(&ws.graph_db_path())?;
        store.delete_asset_node(asset_id)?;
        self.refresh_asset_mirrors(&ws, &store);
        Ok(true)
    }

    pub fn asset_anchor_override_severity(
        &self,
        workspace_path: &Path,
        anchor_id: &str,
        severity: &str,
    ) -> anyhow::Result<bool> {
        let ws = Workspace::open(workspace_path)?;
        let store = GraphStore::open(&ws.graph_db_path())?;
        let sev = VulnSeverity::parse(severity)
            .ok_or_else(|| anyhow::anyhow!("invalid severity: {severity}"))?;
        store.override_anchor_severity(anchor_id, sev)?;
        self.refresh_asset_mirrors(&ws, &store);
        Ok(true)
    }

    /// Human confirmation or rejection of a `vuln_verify` anchor (`Human Confirmed` / `驳回忽略`).
    pub fn asset_anchor_human_verify(
        &self,
        workspace_path: &Path,
        anchor_id: &str,
        decision: &str,
    ) -> anyhow::Result<bool> {
        let ws = Workspace::open(workspace_path)?;
        let store = GraphStore::open(&ws.graph_db_path())?;
        let confirmed = matches!(
            decision.trim().to_ascii_lowercase().as_str(),
            "confirm" | "confirmed" | "human_confirmed" | "approve"
        );
        store.verify_asset_anchor_human(anchor_id, confirmed)?;
        self.refresh_asset_mirrors(&ws, &store);
        Ok(true)
    }

    /// Batch-imports `scope.txt`, `httpx` JSONL, Burp XML, or HAR captures into the Master Asset Graph.
    pub fn asset_import_batch(
        &self,
        workspace_path: &Path,
        format: &str,
        content: &str,
    ) -> anyhow::Result<AssetImportResultDto> {
        let ws = Workspace::open(workspace_path)?;
        let store = GraphStore::open(&ws.graph_db_path())?;
        let batch = match format.trim().to_ascii_lowercase().as_str() {
            "httpx" | "httpx_jsonl" | "jsonl" => parse_httpx_jsonl(content),
            "burp" | "burp_xml" | "xml" => parse_burp_xml(content),
            "har" | "har_json" => parse_har_json(content),
            _ => parse_scope_txt(content),
        };
        let pid = ws.config().project_slug.clone();
        let traffic_dir = ws.traffic_dir();
        let (nodes_upserted, traffic_inserted) =
            store.import_asset_batch(&pid, &batch, Some(&traffic_dir))?;
        let summary = store.summarize_asset_graph(&pid)?;
        self.refresh_asset_mirrors(&ws, &store);
        Ok(AssetImportResultDto {
            nodes_upserted,
            traffic_inserted,
            summary,
        })
    }

    /// Reads the raw HTTP request and response files for a `traffic_evidence` record.
    pub fn traffic_read_pair(
        &self,
        workspace_path: &Path,
        traffic_id: &str,
    ) -> anyhow::Result<TrafficPairDto> {
        let ws = Workspace::open(workspace_path)?;
        let store = GraphStore::open(&ws.graph_db_path())?;
        let all = store.list_traffic_evidence(None, 500)?;
        let rec = all
            .into_iter()
            .find(|t| t.id == traffic_id)
            .ok_or_else(|| anyhow::anyhow!("traffic record not found: {traffic_id}"))?;
        let req_raw = fs::read_to_string(ws.root().join(&rec.req_path)).unwrap_or_default();
        let resp_raw = fs::read_to_string(ws.root().join(&rec.resp_path)).unwrap_or_default();
        Ok(TrafficPairDto {
            id: rec.id,
            method: rec.method,
            url: rec.url,
            status_code: rec.status_code,
            sha256: rec.sha256,
            source: rec.source,
            request_raw: req_raw,
            response_raw: resp_raw,
        })
    }

    /// Persists `assets/inventory.json` and syncs `memory/global_assets.md` + `SharedMemoryEngine`
    /// in a single read pass (no double SQLite scan).
    /// v0.7.1: `ProjectMode::Ctf` disables `global_assets.md` writes to prevent dynamic target IP cross-contamination.
    pub fn refresh_asset_mirrors(&self, ws: &Workspace, store: &GraphStore) {
        if ws.config().is_standalone || ws.config().project_mode == handler_core::ProjectMode::Ctf {
            return;
        }
        let pid = &ws.config().project_slug;
        if let (Ok(nodes), Ok(anchors)) = (
            store.list_asset_nodes(pid),
            store.list_asset_anchors(pid, None),
        ) {
            let summary = GraphStore::summarize_asset_graph_from_slice(&nodes, &anchors);
            let inv = serde_json::json!({
                "project_id": pid,
                "project_mode": ws.config().project_mode.as_str(),
                "summary": summary,
                "nodes": nodes,
                "anchors": anchors,
            });
            if let Some(parent) = ws.inventory_json_path().parent() {
                let _ = fs::create_dir_all(parent);
            }
            let _ = fs::write(
                ws.inventory_json_path(),
                serde_json::to_string(&inv).unwrap_or_default(),
            );
            let _ = self.shared_memory.sync_global_asset_memory(
                pid,
                ws.root(),
                &summary,
                &nodes,
                &anchors,
            );
            self.emit_app_event(
                "handler://asset-graph-updated",
                &serde_json::json!({
                    "workspace_path": ws.root().display().to_string(),
                    "project_id": pid,
                    "summary": summary,
                }),
            );
        }
    }

    /// Coalesced async mirror refresher (800ms debounce per workspace) for hot agent loops so
    /// callers NEVER rewrite `inventory.json` or open `orchestration.db` while holding `store.lock().await`.
    pub fn schedule_refresh_asset_mirrors(&self, workspace_path: PathBuf) {
        let should_spawn = {
            let mut dirty = super::lock_or_recover(&self.mirror_dirty);
            dirty.insert(workspace_path.clone())
        };
        if !should_spawn {
            return;
        }
        let st = self.clone_lightweight_for_swarm();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(800)).await;
            {
                let mut dirty = super::lock_or_recover(&st.mirror_dirty);
                dirty.remove(&workspace_path);
            }
            if st.shutdown_started.load(std::sync::atomic::Ordering::Relaxed) {
                return;
            }
            let _ = tokio::task::spawn_blocking(move || {
                if let Ok(ws) = Workspace::open(&workspace_path) {
                    if let Ok(store) = GraphStore::open_readonly(&ws.graph_db_path()) {
                        st.refresh_asset_mirrors(&ws, &store);
                    }
                }
            })
            .await;
        });
    }

    /// Uploads a Composer attachment via base64 (from `+` picker or `Ctrl+V` paste) into
    /// `<workspace>/uploads/` with SHA-256 deduplication and `doc_reader.rs` preview extraction.
    pub fn upload_composer_attachment(
        &self,
        workspace_path: Option<&Path>,
        file_name: &str,
        content_base64: &str,
    ) -> anyhow::Result<ChatAttachmentItem> {
        let raw_bytes = B64_STANDARD.decode(content_base64.trim())?;
        self.persist_composer_attachment_bytes(workspace_path, file_name, &raw_bytes)
    }

    /// Appends a base64 chunk to a temporary staging file for zero-OOM large HTML5 drag-drop uploads.
    pub fn upload_attachment_chunk(
        &self,
        upload_id: &str,
        chunk_index: u32,
        content_base64: &str,
    ) -> anyhow::Result<u64> {
        let safe_id: String = upload_id
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
            .take(64)
            .collect();
        if safe_id.is_empty() {
            anyhow::bail!("invalid upload_id");
        }
        let tmp_dir = handler_core::handler_home_dir().join("uploads_chunks");
        fs::create_dir_all(&tmp_dir)?;
        let part_path = tmp_dir.join(format!("{safe_id}.part"));
        let bytes = B64_STANDARD.decode(content_base64.trim())?;
        use std::io::Write;
        let mut file = if chunk_index == 0 {
            fs::File::create(&part_path)?
        } else {
            fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&part_path)?
        };
        file.write_all(&bytes)?;
        file.flush()?;
        Ok(file.metadata().map(|m| m.len()).unwrap_or(bytes.len() as u64))
    }

    /// Finalizes a chunked upload by streaming it into `<workspace>/uploads/` (or CTF `attachments/`)
    /// with SHA-256 deduplication and removes the temporary `.part` file.
    pub fn finalize_chunked_attachment(
        &self,
        upload_id: &str,
        workspace_path: Option<&Path>,
        file_name: &str,
    ) -> anyhow::Result<ChatAttachmentItem> {
        let safe_id: String = upload_id
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
            .take(64)
            .collect();
        if safe_id.is_empty() {
            anyhow::bail!("invalid upload_id");
        }
        let part_path = handler_core::handler_home_dir()
            .join("uploads_chunks")
            .join(format!("{safe_id}.part"));
        if !part_path.is_file() {
            anyhow::bail!("chunked upload staging file not found");
        }
        let res = self.persist_composer_attachment_from_path(workspace_path, file_name, &part_path);
        let _ = fs::remove_file(&part_path);
        res
    }

    /// Stages local files (and recursively up to 50 files inside dropped folders) dropped via
    /// Tauri native drag-drop or selected via the native OS file picker (zero JS memory copy,
    /// streaming copy for large files!) into `<workspace>/uploads/` (or `attachments/` in CTF mode).
    pub fn stage_local_attachment_paths(
        &self,
        workspace_path: Option<&Path>,
        source_paths: Vec<String>,
    ) -> anyhow::Result<Vec<ChatAttachmentItem>> {
        let mut expanded_files: Vec<PathBuf> = Vec::new();
        for src_str in source_paths {
            let src = PathBuf::from(src_str.trim());
            if src.is_file() {
                expanded_files.push(src);
            } else if src.is_dir() {
                collect_dropped_dir_files(&src, &mut expanded_files, 50);
            }
            if expanded_files.len() >= 50 {
                break;
            }
        }
        let mut out = Vec::new();
        for src in expanded_files {
            let name = src
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("attachment.bin");
            if handler_core::is_ntfs_ads_name(name) {
                continue;
            }
            let item = self.persist_composer_attachment_from_path(workspace_path, name, &src)?;
            out.push(item);
        }
        Ok(out)
    }

    /// Zero-copy staging of native local files directly into `<workspace>/uploads/` (or `<dir>/<subdir>` for external folders),
    /// returning `WorkspaceFileDto` entries for the Project/RightDrawer file trees.
    pub fn stage_workspace_files_from_paths(
        &self,
        workspace_path: &Path,
        source_paths: Vec<String>,
    ) -> anyhow::Result<Vec<crate::state::WorkspaceFileDto>> {
        if Workspace::open(workspace_path).is_ok() {
            let staged = self.stage_local_attachment_paths(Some(workspace_path), source_paths)?;
            return Ok(staged
                .into_iter()
                .map(|item| crate::state::WorkspaceFileDto {
                    name: item.name,
                    relative_path: item.path,
                    is_dir: false,
                    size_bytes: item.size_bytes,
                })
                .collect());
        }
        // Fallback for external linked folders (non-Handler workspace root): copy directly into folder.
        fs::create_dir_all(workspace_path)?;
        let mut out = Vec::new();
        for raw in source_paths {
            let src = PathBuf::from(raw.trim());
            if !src.is_file() {
                continue;
            }
            let Some(fname) = src.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let dst = workspace_path.join(fname);
            fs::copy(&src, &dst)?;
            let sz = fs::metadata(&dst).map(|m| m.len()).unwrap_or(0);
            out.push(crate::state::WorkspaceFileDto {
                name: fname.to_string(),
                relative_path: fname.to_string(),
                is_dir: false,
                size_bytes: sz,
            });
        }
        Ok(out)
    }

    /// Recursively uploads a local folder into `<root_dir>/<subdir>/<folder_name>/...`
    /// preserving full nested directory hierarchy (works for BOTH Handler workspaces and external linked folders).
    pub fn stage_workspace_folder_from_path(
        &self,
        root_dir: &Path,
        subdir: Option<&str>,
        source_dir: &Path,
    ) -> anyhow::Result<Vec<crate::state::WorkspaceFileDto>> {
        if !source_dir.is_dir() {
            anyhow::bail!("所选路径不是有效文件夹: {}", source_dir.display());
        }
        let folder_name = source_dir
            .file_name()
            .and_then(|n| n.to_str())
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != "." && *s != "..")
            .unwrap_or("uploaded_folder");
        let clean_sub = subdir
            .map(|s| s.trim().trim_matches(|c| c == '/' || c == '\\'))
            .unwrap_or("");
        let target_base = if clean_sub.is_empty() {
            root_dir.join(folder_name)
        } else {
            root_dir.join(clean_sub).join(folder_name)
        };
        fs::create_dir_all(&target_base)?;

        let mut uploaded = Vec::new();
        let mut stack = vec![(source_dir.to_path_buf(), target_base.clone())];
        let max_files = 500usize;
        while let Some((src_d, dst_d)) = stack.pop() {
            let Ok(rd) = fs::read_dir(&src_d) else {
                continue;
            };
            for ent in rd.flatten() {
                if uploaded.len() >= max_files {
                    break;
                }
                let sp = ent.path();
                let name = ent.file_name().to_string_lossy().to_string();
                if matches!(name.as_str(), ".git" | "node_modules" | "target" | "__pycache__") {
                    continue;
                }
                let dp = dst_d.join(&name);
                if sp.is_dir() {
                    let _ = fs::create_dir_all(&dp);
                    stack.push((sp, dp));
                } else if sp.is_file() {
                    if let Some(parent) = dp.parent() {
                        let _ = fs::create_dir_all(parent);
                    }
                    if fs::copy(&sp, &dp).is_ok() {
                        let sz = fs::metadata(&dp).map(|m| m.len()).unwrap_or(0);
                        let rel = dp
                            .strip_prefix(root_dir)
                            .unwrap_or(&dp)
                            .to_string_lossy()
                            .replace('\\', "/");
                        uploaded.push(crate::state::WorkspaceFileDto {
                            name,
                            relative_path: rel,
                            is_dir: false,
                            size_bytes: sz,
                        });
                    }
                }
            }
        }
        Ok(uploaded)
    }

    fn persist_composer_attachment_from_path(
        &self,
        workspace_path: Option<&Path>,
        file_name: &str,
        src_path: &Path,
    ) -> anyhow::Result<ChatAttachmentItem> {
        let meta = fs::metadata(src_path)?;
        // For files <= 8 MiB, reuse the fast in-memory byte path; for large files (PCAP/firmware/ZIP/PDF),
        // stream-hash + fs::copy directly on disk with zero giant Vec<u8> allocation!
        if meta.len() <= 8 * 1024 * 1024 {
            let raw_bytes = fs::read(src_path)?;
            return self.persist_composer_attachment_bytes(workspace_path, file_name, &raw_bytes);
        }

        let sanitized = Path::new(file_name)
            .file_name()
            .and_then(|n| n.to_str())
            .map(str::trim)
            .filter(|n| !n.is_empty() && *n != "." && *n != "..")
            .ok_or_else(|| anyhow::anyhow!("invalid attachment file name"))?;

        let (sha, size_bytes) = handler_core::sha256_file_hex(src_path)?;
        let short_sha = &sha[..8];

        let (uploads_dir, dir_name, bridge_slug) = if let Some(ws_path) =
            workspace_path.filter(|p| !p.as_os_str().is_empty())
        {
            let ws = Workspace::open(ws_path)?;
            (
                ws.uploads_dir(),
                ws.uploads_dir_name().to_string(),
                Some(ws.config().project_slug.clone()),
            )
        } else {
            (
                handler_core::handler_home_dir().join("uploads_staging"),
                "uploads".to_string(),
                None,
            )
        };
        fs::create_dir_all(&uploads_dir)?;

        let mut chosen_name: Option<String> = None;
        if let Ok(rd) = fs::read_dir(&uploads_dir) {
            for ent in rd.flatten() {
                let p = ent.path();
                if p.is_file() {
                    if let Ok(em) = ent.metadata() {
                        if em.len() == size_bytes {
                            if let Ok((existing_sha, _)) = handler_core::sha256_file_hex(&p) {
                                if existing_sha == sha {
                                    if let Some(n) = p.file_name().and_then(|s| s.to_str()) {
                                        chosen_name = Some(n.to_string());
                                        break;
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        let final_name = if let Some(existing_name) = chosen_name {
            existing_name
        } else {
            let candidate = uploads_dir.join(sanitized);
            let name_to_write = if candidate.exists() {
                let stem = Path::new(sanitized)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("file");
                let ext = Path::new(sanitized)
                    .extension()
                    .and_then(|s| s.to_str())
                    .unwrap_or("");
                if ext.is_empty() {
                    format!("{stem}_{short_sha}")
                } else {
                    format!("{stem}_{short_sha}.{ext}")
                }
            } else {
                sanitized.to_string()
            };
            fs::copy(src_path, uploads_dir.join(&name_to_write))?;
            name_to_write
        };

        let target_path = uploads_dir.join(&final_name);

        if let Some(slug) = bridge_slug.as_deref().filter(|s| !s.trim().is_empty()) {
            if let Ok(bridge_dir) = handler_mcp::resolve_safe_docker_workdir(
                &self.docker_engine.work_root(),
                slug,
            ) {
                let _ = fs::copy(&target_path, bridge_dir.join(&final_name));
            }
        }

        let wsl_distro = {
            let cfg = crate::state::lock_or_recover(&self.config);
            cfg.shell.wsl_distro.clone()
        };
        let file_type = classify_attachment_type(&final_name);
        let (pages, char_count, preview, status) =
            if doc_reader::is_rich_document_path(&target_path) {
                match doc_reader::try_extract_rich_document(&target_path, &wsl_distro) {
                    Some(doc) => {
                        let chars = doc.text.chars().count();
                        let est_pages = ((chars / 1800) + 1).max(1) as u32;
                        let snippet: String = doc
                            .text
                            .split_whitespace()
                            .collect::<Vec<_>>()
                            .join(" ")
                            .chars()
                            .take(180)
                            .collect();
                        (Some(est_pages), Some(chars), Some(snippet), "ready".to_string())
                    }
                    None => (None, None, None, "ready".to_string()),
                }
            } else {
                (None, None, None, "ready".to_string())
            };

        let rel_path = if workspace_path.filter(|p| !p.as_os_str().is_empty()).is_some() {
            format!("{dir_name}/{final_name}")
        } else {
            target_path.display().to_string()
        };

        Ok(ChatAttachmentItem {
            path: rel_path,
            name: final_name,
            sha256: sha,
            file_type,
            size_bytes,
            pages,
            char_count,
            preview,
            status,
        })
    }

    fn persist_composer_attachment_bytes(
        &self,
        workspace_path: Option<&Path>,
        file_name: &str,
        raw_bytes: &[u8],
    ) -> anyhow::Result<ChatAttachmentItem> {
        let sanitized = Path::new(file_name)
            .file_name()
            .and_then(|n| n.to_str())
            .map(str::trim)
            .filter(|n| !n.is_empty() && *n != "." && *n != "..")
            .ok_or_else(|| anyhow::anyhow!("invalid attachment file name"))?;

        let sha = sha256_hex(raw_bytes);
        let short_sha = &sha[..8];

        let (uploads_dir, dir_name, bridge_slug) = if let Some(ws_path) =
            workspace_path.filter(|p| !p.as_os_str().is_empty())
        {
            let ws = Workspace::open(ws_path)?;
            (
                ws.uploads_dir(),
                ws.uploads_dir_name().to_string(),
                Some(ws.config().project_slug.clone()),
            )
        } else {
            let staging = handler_core::handler_home_dir().join("uploads_staging");
            (staging, "uploads".to_string(), None)
        };
        fs::create_dir_all(&uploads_dir)?;

        // SHA-256 deduplication: reuse existing file in uploads/ if identical hash already stored
        let mut chosen_name: Option<String> = None;
        if let Ok(rd) = fs::read_dir(&uploads_dir) {
            for ent in rd.flatten() {
                let p = ent.path();
                if p.is_file() {
                    if let Ok((existing_sha, _)) = handler_core::sha256_file_hex(&p) {
                        if existing_sha == sha {
                            if let Some(n) = p.file_name().and_then(|s| s.to_str()) {
                                chosen_name = Some(n.to_string());
                                break;
                            }
                        }
                    }
                }
            }
        }

        let final_name = if let Some(existing_name) = chosen_name {
            existing_name
        } else {
            let candidate = uploads_dir.join(sanitized);
            let name_to_write = if candidate.exists() {
                let stem = Path::new(sanitized)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("file");
                let ext = Path::new(sanitized)
                    .extension()
                    .and_then(|s| s.to_str())
                    .unwrap_or("");
                if ext.is_empty() {
                    format!("{stem}_{short_sha}")
                } else {
                    format!("{stem}_{short_sha}.{ext}")
                }
            } else {
                sanitized.to_string()
            };
            fs::write(uploads_dir.join(&name_to_write), raw_bytes)?;
            name_to_write
        };

        let target_path = uploads_dir.join(&final_name);

        // Mirror to Docker bridge work root when bound to a workspace
        if let Some(slug) = bridge_slug.as_deref().filter(|s| !s.trim().is_empty()) {
            if let Ok(bridge_dir) = handler_mcp::resolve_safe_docker_workdir(
                &self.docker_engine.work_root(),
                slug,
            ) {
                let _ = fs::write(bridge_dir.join(&final_name), raw_bytes);
            }
        }

        // Extract preview metadata via `doc_reader.rs`
        let wsl_distro = {
            let cfg = crate::state::lock_or_recover(&self.config);
            cfg.shell.wsl_distro.clone()
        };
        let file_type = classify_attachment_type(&final_name);
        let (pages, char_count, preview, status) =
            if doc_reader::is_rich_document_path(&target_path) {
                match doc_reader::try_extract_rich_document(&target_path, &wsl_distro) {
                    Some(doc) => {
                        let chars = doc.text.chars().count();
                        let est_pages = ((chars / 1800) + 1).max(1) as u32;
                        let snippet: String = doc
                            .text
                            .split_whitespace()
                            .collect::<Vec<_>>()
                            .join(" ")
                            .chars()
                            .take(180)
                            .collect();
                        (Some(est_pages), Some(chars), Some(snippet), "ready".to_string())
                    }
                    None => (None, None, None, "parse_failed".to_string()),
                }
            } else if is_text_like_ext(&final_name) {
                let text = String::from_utf8_lossy(raw_bytes);
                let chars = text.chars().count();
                let snippet: String = text
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .chars()
                    .take(180)
                    .collect();
                (None, Some(chars), Some(snippet), "ready".to_string())
            } else {
                (None, None, None, "ready".to_string())
            };

        let rel_path = if workspace_path.filter(|p| !p.as_os_str().is_empty()).is_some() {
            format!("{dir_name}/{final_name}")
        } else {
            target_path.display().to_string()
        };

        Ok(ChatAttachmentItem {
            path: rel_path,
            name: final_name,
            sha256: sha,
            file_type,
            size_bytes: raw_bytes.len() as u64,
            pages,
            char_count,
            preview,
            status,
        })
    }

    // ---- v0.6.7 KB Self-Evolution Proposals & Telemetry ----

    pub fn kb_evolution_list_proposals(
        &self,
        status_filter: Option<&str>,
        limit: usize,
    ) -> anyhow::Result<Vec<KbEvolutionProposalRecord>> {
        let store = GraphStore::open(&self.orchestration_db_path())?;
        Ok(store.list_kb_evolution_proposals(status_filter, limit)?)
    }

    pub fn kb_evolution_stage_proposal(
        &self,
        input: StageKbEvolutionInput,
    ) -> anyhow::Result<KbEvolutionProposalRecord> {
        let store = GraphStore::open(&self.orchestration_db_path())?;
        let kb_root = self.kb_engine.kb_root();
        let customer_domains = input
            .workspace_path
            .as_deref()
            .and_then(|p| Workspace::open(Path::new(p)).ok())
            .and_then(|ws| fs::read_to_string(ws.scope_md_path()).ok())
            .map(|raw| ScopeGuard::from_markdown(&raw).sensitive_customer_domains())
            .unwrap_or_default();

        let sample_kind = match input.sample_kind.trim().to_ascii_lowercase().as_str() {
            "waf" | "waf_or_auth_bypass" | "bypass" => KbSampleKind::WafOrAuthBypass,
            "poc" | "exp" | "confirmed_poc_template" => KbSampleKind::ConfirmedPocTemplate,
            "ctf" | "ctf_writeup" => KbSampleKind::CtfWriteup,
            "ai" | "ai_security_audit" => KbSampleKind::AiSecurityAudit,
            "pwn" | "glibc" | "pwn_glibc_offset" => KbSampleKind::PwnGlibcOffset,
            _ => KbSampleKind::SrcBusinessLogic,
        };
        let operation = match input.operation.trim().to_ascii_lowercase().as_str() {
            "append" | "append_section" => KbEvolutionOp::AppendSection,
            "patch" | "patch_section" => KbEvolutionOp::PatchSection,
            _ => KbEvolutionOp::Create,
        };
        let project_mode = input
            .project_mode
            .as_deref()
            .map(ProjectMode::parse)
            .unwrap_or(ProjectMode::Src);

        let proposal = KbEvolutionWriter::stage_proposal(
            &store,
            &kb_root,
            &StageKbProposalRequest {
                project_id: input.project_id,
                run_id: input.run_id,
                project_mode,
                sample_kind,
                operation,
                file_name: input.file_name,
                title: input.title,
                raw_content: input.raw_content,
                patch_target: input.patch_target,
                surprise_score: input.surprise_score.unwrap_or(0.75),
                evidence_sha256: input.evidence_sha256,
                customer_domains,
            },
        )?;
        Ok(proposal)
    }

    pub fn kb_evolution_approve(
        &self,
        proposal_id: &str,
        edited_content: Option<&str>,
        workspace_path: Option<&Path>,
    ) -> anyhow::Result<KbApplyResult> {
        let store = GraphStore::open(&self.orchestration_db_path())?;
        let kb_root = self.kb_engine.kb_root();
        let customer_domains = workspace_path
            .and_then(|p| Workspace::open(p).ok())
            .and_then(|ws| fs::read_to_string(ws.scope_md_path()).ok())
            .map(|raw| ScopeGuard::from_markdown(&raw).sensitive_customer_domains())
            .unwrap_or_default();

        let res = KbEvolutionWriter::approve_and_apply(
            &store,
            &kb_root,
            proposal_id,
            edited_content,
            &customer_domains,
        )?;
        // Refresh the live `kb_engine` index so `kb_search` hits immediately
        let _ = self.kb_engine.rebuild_index(false);
        Ok(res)
    }

    pub fn kb_evolution_reject(&self, proposal_id: &str, reason: &str) -> anyhow::Result<bool> {
        let store = GraphStore::open(&self.orchestration_db_path())?;
        KbEvolutionWriter::reject_proposal(&store, proposal_id, reason)?;
        Ok(true)
    }

    pub fn kb_evolution_rollback(&self, proposal_id: &str) -> anyhow::Result<bool> {
        let store = GraphStore::open(&self.orchestration_db_path())?;
        let kb_root = self.kb_engine.kb_root();
        KbEvolutionWriter::rollback_proposal(&store, &kb_root, proposal_id)?;
        let _ = self.kb_engine.rebuild_index(false);
        Ok(true)
    }

    pub fn evolution_get_skillopt_telemetry(
        &self,
        limit: usize,
    ) -> anyhow::Result<Vec<SkillOptTelemetrySummary>> {
        let store = GraphStore::open(&self.orchestration_db_path())?;
        Ok(summarize_telemetry_for_skillopt(&store, limit)?)
    }
}

fn classify_attachment_type(name: &str) -> String {
    let ext = Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "pdf" => "pdf",
        "doc" | "docx" | "rtf" | "odt" => "docx",
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "svg" => "image",
        "har" | "xml" | "pcap" | "pcapng" => "capture",
        "zip" | "tar" | "gz" | "7z" | "rar" => "archive",
        "rs" | "ts" | "tsx" | "js" | "jsx" | "py" | "go" | "java" | "c" | "cpp" | "h" | "php"
        | "rb" | "sol" | "sh" | "ps1" | "sql" | "yaml" | "yml" | "toml" | "json" => "code",
        "md" | "txt" | "csv" | "log" => "text",
        _ => "file",
    }
    .to_string()
}

fn is_text_like_ext(name: &str) -> bool {
    matches!(
        classify_attachment_type(name).as_str(),
        "code" | "text" | "capture"
    )
}

/// Derives cross-asset reference/leak/redirect edges for Connected Papers network visualization
/// from node metadata (`cross_refs` / `references` / `redirect_to`) and co-discovered anchors.
fn derive_cross_asset_edges(
    nodes: &[AssetNodeRecord],
    anchors: &[AssetAnchorRecord],
) -> Vec<CrossAssetEdgeDto> {
    use std::collections::{HashMap, HashSet};

    let mut edges = Vec::new();
    let mut seen: HashSet<(String, String, String)> = HashSet::new();

    let by_key: HashMap<String, &AssetNodeRecord> = nodes
        .iter()
        .flat_map(|n| {
            vec![
                (n.id.to_ascii_lowercase(), n),
                (n.canonical_key.to_ascii_lowercase(), n),
                (n.display_name.to_ascii_lowercase(), n),
            ]
        })
        .collect();

    // 1. Explicit metadata references (e.g. JS-extracted endpoints, redirects, cross-domain leaks)
    for node in nodes {
        let Ok(meta) = serde_json::from_str::<serde_json::Value>(&node.metadata_json) else {
            continue;
        };
        for (field, rel) in [
            ("cross_refs", "js_ref"),
            ("js_refs", "js_ref"),
            ("redirects_to", "redirect"),
            ("leaks_to", "leak"),
            ("dependencies", "dependency"),
        ] {
            if let Some(arr) = meta.get(field).and_then(|v| v.as_array()) {
                for item in arr {
                    let Some(raw) = item.as_str() else { continue };
                    if let Some(target) = by_key.get(&raw.trim().to_ascii_lowercase()) {
                        if target.id != node.id
                            && node.parent_id.as_deref() != Some(target.id.as_str())
                            && target.parent_id.as_deref() != Some(node.id.as_str())
                            && seen.insert((node.id.clone(), target.id.clone(), rel.to_string()))
                        {
                            edges.push(CrossAssetEdgeDto {
                                id: format!("xref_{}_{}_{}", node.id, target.id, rel),
                                from_asset_id: node.id.clone(),
                                to_asset_id: target.id.clone(),
                                relation: rel.to_string(),
                                label: Some(rel.to_string()),
                                evidence_path: None,
                            });
                        }
                    }
                }
            }
        }
    }

    // 2. Shared-run attack-chain edges between distinct parent-unrelated vulnerability/tested assets
    let mut by_run: HashMap<&str, Vec<&AssetAnchorRecord>> = HashMap::new();
    for a in anchors {
        if matches!(
            a.relation,
            handler_core::AssetAnchorRelation::VulnConfirmed
                | handler_core::AssetAnchorRelation::VulnVerify
        ) {
            by_run.entry(a.run_id.as_str()).or_default().push(a);
        }
    }
    let parent_map: HashMap<&str, Option<&str>> = nodes
        .iter()
        .map(|n| (n.id.as_str(), n.parent_id.as_deref()))
        .collect();
    for (_run_id, list) in by_run {
        for pair in list.windows(2) {
            let a = pair[0];
            let b = pair[1];
            if a.asset_id == b.asset_id {
                continue;
            }
            if parent_map.get(a.asset_id.as_str()).copied().flatten() == Some(b.asset_id.as_str())
                || parent_map.get(b.asset_id.as_str()).copied().flatten() == Some(a.asset_id.as_str())
            {
                continue;
            }
            if seen.insert((a.asset_id.clone(), b.asset_id.clone(), "leak".to_string())) {
                edges.push(CrossAssetEdgeDto {
                    id: format!("xref_chain_{}_{}", a.asset_id, b.asset_id),
                    from_asset_id: a.asset_id.clone(),
                    to_asset_id: b.asset_id.clone(),
                    relation: "leak".to_string(),
                    label: a.vuln_title.clone().or_else(|| Some("attack_chain".to_string())),
                    evidence_path: None,
                });
            }
        }
    }

    edges
}

fn collect_dropped_dir_files(dir: &Path, out: &mut Vec<PathBuf>, limit: usize) {
    if out.len() >= limit {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for ent in rd.flatten() {
        if out.len() >= limit {
            break;
        }
        let p = ent.path();
        let name = ent.file_name().to_string_lossy().to_string();
        if name.starts_with('.')
            || matches!(name.as_str(), "node_modules" | "target" | "__pycache__")
        {
            continue;
        }
        if p.is_file() {
            out.push(p);
        } else if p.is_dir() {
            collect_dropped_dir_files(&p, out, limit);
        }
    }
}
