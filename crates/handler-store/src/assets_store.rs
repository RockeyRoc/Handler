use std::collections::HashMap;
use std::fs;
use std::path::Path;

use chrono::Utc;
use handler_core::{
    AssetAnchorRecord, AssetAnchorRelation, AssetGraphSummary, AssetNodeRecord, AssetTestStatus,
    AssetType, BusinessTier, FindingTrustState, HttpSnapshot, ImportedAssetBatch, ReproStep,
    TrafficEvidenceRecord, VulnSeverity,
};
use rusqlite::{params, OptionalExtension, Row};
use serde::{Deserialize, Serialize};

use crate::error::{StoreError, StoreResult};
use crate::store::GraphStore;

/// Persisted KB evolution proposal awaiting human review or auto-append (`kb_evolution_proposals`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KbEvolutionProposalRecord {
    pub id: String,
    pub project_id: Option<String>,
    pub run_id: Option<String>,
    pub operation: String,       // create | append_section | patch_section
    pub target_dir: String,      // e.g. 漏洞绕过速查表 | exp 模板库 | CTF 往年题复现库 | ai知识库 | glibc内核版本对应表 | SRC 实战案例与指纹库
    pub target_rel_path: String, // relative path inside KB root
    pub title: String,
    pub surprise_score: f64,
    pub evidence_sha256: Option<String>,
    pub sanitization_passed: bool,
    pub sanitization_warnings_json: String,
    pub unified_diff: String,
    pub proposed_content: String,
    pub status: String, // pending | approved | rejected | rolled_back
    pub rejection_reason: Option<String>,
    pub history_backup_path: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

/// Four-dimensional SRC Coverage Frontier cell (`surface × risk_area × vector × actor`, ARTEX-inspired).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SrcCoverageCellRecord {
    pub id: String,
    pub project_id: String,
    pub run_id: Option<String>,
    pub surface_key: String,
    pub risk_area: String,
    pub vector: String,
    pub actor: String,
    /// `queued | testing | verified_vuln | clean | blocked_waf | degraded_err | ignored`
    pub status: String,
    pub priority_score: f64,
    pub evidence_ref: Option<String>,
    pub notes: String,
    pub created_at: String,
    pub updated_at: String,
}

/// Aggregated coverage metrics for the SRC project frontier.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SrcCoverageSummary {
    pub total_cells: usize,
    pub queued: usize,
    pub testing: usize,
    pub verified_vuln: usize,
    pub clean: usize,
    pub blocked_waf: usize,
    pub degraded_err: usize,
    pub ignored: usize,
    pub distinct_surfaces: usize,
}

/// Standardized per-run telemetry consumed by `skillopt` (`evolution_telemetry`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EvolutionTelemetryRecord {
    pub id: String,
    pub project_id: Option<String>,
    pub run_id: String,
    pub project_mode: String,
    pub active_skills_json: String,
    pub kb_hit_count: i64,
    pub jev_confirmed_count: i64,
    pub jev_rejected_count: i64,
    pub waf_block_count: i64,
    pub bypass_after_block_count: i64,
    pub token_usage: i64,
    pub elapsed_ms: i64,
    pub created_at: String,
}

impl GraphStore {
    /// Upserts an asset node into the project Master Asset Graph (`asset_nodes`).
    /// If an existing node has `manual_override = 1` and incoming `node.manual_override == false`,
    /// the human-edited fields (`display_name`, `metadata_json`, `test_status`) are preserved untouched.
    pub fn upsert_asset_node(&self, node: &AssetNodeRecord) -> StoreResult<AssetNodeRecord> {
        if let Some(existing) =
            self.get_asset_node_by_canonical(&node.project_id, &node.canonical_key)?
        {
            if existing.manual_override && !node.manual_override {
                return Ok(existing);
            }
            let now = Utc::now().to_rfc3339();
            let merged_meta = merge_metadata_json(&existing.metadata_json, &node.metadata_json);
            let next_status = if existing.test_status == AssetTestStatus::Tested
                && node.test_status == AssetTestStatus::Untested
            {
                existing.test_status
            } else {
                node.test_status
            };
            let next_parent = node.parent_id.clone().or_else(|| existing.parent_id.clone());
            let next_tier = node.business_tier.or(existing.business_tier);
            let next_honeypot = existing.suspected_honeypot || node.suspected_honeypot;
            let next_hp_reason = node
                .honeypot_reason
                .clone()
                .or_else(|| existing.honeypot_reason.clone());
            self.conn().execute(
                "UPDATE asset_nodes
                 SET parent_id = ?1,
                     display_name = ?2,
                     metadata_json = ?3,
                     test_status = ?4,
                     manual_override = ?5,
                     business_tier = ?6,
                     suspected_honeypot = ?7,
                     honeypot_reason = ?8,
                     updated_at = ?9
                 WHERE id = ?10",
                params![
                    next_parent,
                    node.display_name,
                    merged_meta,
                    next_status.as_str(),
                    if existing.manual_override || node.manual_override { 1i64 } else { 0i64 },
                    next_tier.map(|t| t.as_str()),
                    if next_honeypot { 1i64 } else { 0i64 },
                    next_hp_reason,
                    now,
                    existing.id,
                ],
            )?;
            return self
                .get_asset_node(&existing.id)?
                .ok_or_else(|| StoreError::NodeNotFound(existing.id));
        }

        self.conn().execute(
            "INSERT INTO asset_nodes
             (id, project_id, asset_type, parent_id, canonical_key, display_name, metadata_json, test_status, manual_override, business_tier, suspected_honeypot, honeypot_reason, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
            params![
                node.id,
                node.project_id,
                node.asset_type.as_str(),
                node.parent_id,
                node.canonical_key,
                node.display_name,
                node.metadata_json,
                node.test_status.as_str(),
                if node.manual_override { 1i64 } else { 0i64 },
                node.business_tier.map(|t| t.as_str()),
                if node.suspected_honeypot { 1i64 } else { 0i64 },
                node.honeypot_reason,
                node.created_at,
                node.updated_at,
            ],
        )?;
        Ok(node.clone())
    }

    /// Toggles `manual_override` (human lock/unlock) on an asset node (`v0.6.8`).
    pub fn set_asset_manual_override(
        &self,
        id: &str,
        manual_override: bool,
    ) -> StoreResult<AssetNodeRecord> {
        let now = Utc::now().to_rfc3339();
        let changed = self.conn().execute(
            "UPDATE asset_nodes SET manual_override = ?1, updated_at = ?2 WHERE id = ?3",
            params![if manual_override { 1i64 } else { 0i64 }, now, id],
        )?;
        if changed == 0 {
            return Err(StoreError::NodeNotFound(id.to_string()));
        }
        self.get_asset_node(id)?
            .ok_or_else(|| StoreError::NodeNotFound(id.to_string()))
    }

    /// Updates SRC business tier (`L0`..`L3`) on an asset node, optionally locking `manual_override`.
    pub fn update_asset_business_tier(
        &self,
        id: &str,
        tier: Option<BusinessTier>,
        manual_override: bool,
    ) -> StoreResult<AssetNodeRecord> {
        let existing = self
            .get_asset_node(id)?
            .ok_or_else(|| StoreError::NodeNotFound(id.to_string()))?;
        if existing.manual_override && !manual_override {
            return Ok(existing);
        }
        let now = Utc::now().to_rfc3339();
        self.conn().execute(
            "UPDATE asset_nodes
             SET business_tier = ?1,
                 manual_override = ?2,
                 updated_at = ?3
             WHERE id = ?4",
            params![
                tier.map(|t| t.as_str()),
                if manual_override || existing.manual_override { 1i64 } else { 0i64 },
                now,
                id,
            ],
        )?;
        self.get_asset_node(id)?
            .ok_or_else(|| StoreError::NodeNotFound(id.to_string()))
    }

    /// Marks or clears `suspected_honeypot` + reason on an asset node (`v0.6.8` L3 integration).
    pub fn set_asset_suspected_honeypot(
        &self,
        id: &str,
        suspected: bool,
        reason: Option<&str>,
    ) -> StoreResult<AssetNodeRecord> {
        let now = Utc::now().to_rfc3339();
        let changed = self.conn().execute(
            "UPDATE asset_nodes
             SET suspected_honeypot = ?1,
                 honeypot_reason = ?2,
                 updated_at = ?3
             WHERE id = ?4",
            params![if suspected { 1i64 } else { 0i64 }, reason, now, id],
        )?;
        if changed == 0 {
            return Err(StoreError::NodeNotFound(id.to_string()));
        }
        self.get_asset_node(id)?
            .ok_or_else(|| StoreError::NodeNotFound(id.to_string()))
    }

    /// Applies an explicit manual edit to an asset node and marks `manual_override = 1`
    /// so automated re-scans never overwrite human edits.
    pub fn update_asset_node_manual(
        &self,
        id: &str,
        display_name: Option<&str>,
        metadata_json: Option<&str>,
        test_status: Option<AssetTestStatus>,
        manual_override: bool,
    ) -> StoreResult<AssetNodeRecord> {
        let existing = self
            .get_asset_node(id)?
            .ok_or_else(|| StoreError::NodeNotFound(id.to_string()))?;
        let now = Utc::now().to_rfc3339();
        let next_name = display_name.unwrap_or(&existing.display_name);
        let next_meta = metadata_json.unwrap_or(&existing.metadata_json);
        let next_status = test_status.unwrap_or(existing.test_status);
        self.conn().execute(
            "UPDATE asset_nodes
             SET display_name = ?1,
                 metadata_json = ?2,
                 test_status = ?3,
                 manual_override = ?4,
                 updated_at = ?5
             WHERE id = ?6",
            params![
                next_name,
                next_meta,
                next_status.as_str(),
                if manual_override { 1i64 } else { 0i64 },
                now,
                id,
            ],
        )?;
        self.get_asset_node(id)?
            .ok_or_else(|| StoreError::NodeNotFound(id.to_string()))
    }

    pub fn delete_asset_node(&self, id: &str) -> StoreResult<()> {
        self.conn()
            .execute("DELETE FROM asset_nodes WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn get_asset_node(&self, id: &str) -> StoreResult<Option<AssetNodeRecord>> {
        self.conn()
            .query_row(
                "SELECT id, project_id, asset_type, parent_id, canonical_key, display_name, metadata_json, test_status, manual_override, business_tier, suspected_honeypot, honeypot_reason, created_at, updated_at
                 FROM asset_nodes WHERE id = ?1",
                params![id],
                row_to_asset_node,
            )
            .optional()
            .map_err(Into::into)
    }

    pub fn get_asset_node_by_canonical(
        &self,
        project_id: &str,
        canonical_key: &str,
    ) -> StoreResult<Option<AssetNodeRecord>> {
        self.conn()
            .query_row(
                "SELECT id, project_id, asset_type, parent_id, canonical_key, display_name, metadata_json, test_status, manual_override, business_tier, suspected_honeypot, honeypot_reason, created_at, updated_at
                 FROM asset_nodes WHERE project_id = ?1 AND canonical_key = ?2",
                params![project_id, canonical_key],
                row_to_asset_node,
            )
            .optional()
            .map_err(Into::into)
    }

    pub fn list_asset_nodes(&self, project_id: &str) -> StoreResult<Vec<AssetNodeRecord>> {
        let mut stmt = self.conn().prepare(
            "SELECT id, project_id, asset_type, parent_id, canonical_key, display_name, metadata_json, test_status, manual_override, business_tier, suspected_honeypot, honeypot_reason, created_at, updated_at
             FROM asset_nodes
             WHERE project_id = ?1
             ORDER BY created_at ASC, canonical_key ASC",
        )?;
        let rows = stmt.query_map(params![project_id], row_to_asset_node)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Inserts an anchor linking a Master Asset Graph node to a per-run exploration graph node.
    pub fn insert_asset_anchor(&self, anchor: &AssetAnchorRecord) -> StoreResult<()> {
        let repro_json = serde_json::to_string(&anchor.repro_steps)?;
        let snaps_json = serde_json::to_string(&anchor.http_snapshots)?;
        self.conn().execute(
            "INSERT INTO asset_anchors
             (id, asset_id, run_id, graph_node_id, relation, severity, vuln_title, evidence_sha256, manual_override, policy_clause_matched, repro_steps_json, http_snapshots_json, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                anchor.id,
                anchor.asset_id,
                anchor.run_id,
                anchor.graph_node_id,
                anchor.relation.as_str(),
                anchor.severity.map(|s| s.as_str()),
                anchor.vuln_title,
                anchor.evidence_sha256,
                if anchor.manual_override { 1i64 } else { 0i64 },
                anchor.policy_clause_matched,
                repro_json,
                snaps_json,
                anchor.created_at,
            ],
        )?;
        Ok(())
    }

    /// JEV-gated vulnerability promotion into the Master Asset Graph:
    /// `FindingTrustState::Raw` and `Stale` are strictly blocked (`Ok(None)`), ensuring unverified
    /// leads never pollute the project asset graph or severity counters.
    pub fn promote_jev_finding_to_asset(
        &self,
        asset_id: &str,
        run_id: &str,
        graph_node_id: &str,
        trust_state: FindingTrustState,
        severity: VulnSeverity,
        vuln_title: &str,
        evidence_sha256: Option<&str>,
    ) -> StoreResult<Option<AssetAnchorRecord>> {
        self.promote_jev_finding_to_asset_v2(
            asset_id,
            run_id,
            graph_node_id,
            trust_state,
            severity,
            vuln_title,
            evidence_sha256,
            None,
            Vec::new(),
            Vec::new(),
        )
    }

    /// Extended v0.6.8 JEV-gated promotion storing verbatim `policy_clause_matched`,
    /// structured `repro_steps`, and `http_snapshots`.
    #[allow(clippy::too_many_arguments)]
    pub fn promote_jev_finding_to_asset_v2(
        &self,
        asset_id: &str,
        run_id: &str,
        graph_node_id: &str,
        trust_state: FindingTrustState,
        severity: VulnSeverity,
        vuln_title: &str,
        evidence_sha256: Option<&str>,
        policy_clause_matched: Option<&str>,
        repro_steps: Vec<ReproStep>,
        http_snapshots: Vec<HttpSnapshot>,
    ) -> StoreResult<Option<AssetAnchorRecord>> {
        let relation = match trust_state {
            FindingTrustState::Confirmed => AssetAnchorRelation::VulnConfirmed,
            FindingTrustState::Verify => AssetAnchorRelation::VulnVerify,
            FindingTrustState::Raw | FindingTrustState::Stale => return Ok(None),
        };
        let mut anchor = AssetAnchorRecord::new(asset_id, run_id, graph_node_id, relation);
        anchor.severity = Some(severity);
        anchor.vuln_title = Some(vuln_title.to_string());
        anchor.evidence_sha256 = evidence_sha256.map(|s| s.to_string());
        anchor.policy_clause_matched = policy_clause_matched.map(|s| s.to_string());
        anchor.repro_steps = repro_steps;
        anchor.http_snapshots = http_snapshots;
        self.insert_asset_anchor(&anchor)?;

        // Mark non-manually-overridden asset node as Tested upon verified finding promotion
        let now = Utc::now().to_rfc3339();
        let _ = self.conn().execute(
            "UPDATE asset_nodes
             SET test_status = 'tested', updated_at = ?1
             WHERE id = ?2 AND manual_override = 0 AND test_status != 'out_of_scope'",
            params![now, asset_id],
        );
        Ok(Some(anchor))
    }

    /// Updates `policy_clause_matched`, `repro_steps`, and `http_snapshots` on an existing anchor (`v0.6.8`).
    pub fn update_asset_anchor_details(
        &self,
        anchor_id: &str,
        policy_clause_matched: Option<&str>,
        repro_steps: Option<&[ReproStep]>,
        http_snapshots: Option<&[HttpSnapshot]>,
    ) -> StoreResult<()> {
        let repro_json = repro_steps
            .map(serde_json::to_string)
            .transpose()?;
        let snaps_json = http_snapshots
            .map(serde_json::to_string)
            .transpose()?;
        self.conn().execute(
            "UPDATE asset_anchors
             SET policy_clause_matched = COALESCE(?1, policy_clause_matched),
                 repro_steps_json = COALESCE(?2, repro_steps_json),
                 http_snapshots_json = COALESCE(?3, http_snapshots_json)
             WHERE id = ?4",
            params![policy_clause_matched, repro_json, snaps_json, anchor_id],
        )?;
        Ok(())
    }

    pub fn override_anchor_severity(
        &self,
        anchor_id: &str,
        severity: VulnSeverity,
    ) -> StoreResult<()> {
        self.conn().execute(
            "UPDATE asset_anchors SET severity = ?1, manual_override = 1 WHERE id = ?2",
            params![severity.as_str(), anchor_id],
        )?;
        Ok(())
    }

    /// Human verification decision on a `vuln_verify` (or `vuln_confirmed`) anchor:
    /// - `confirmed = true`: promotes to `vuln_confirmed` with `manual_override = 1` (`Human Confirmed`)
    /// - `confirmed = false`: marks as rejected/ignored (`relation = 'tested'`, `severity = 'ignore'`, `manual_override = 1`)
    pub fn verify_asset_anchor_human(
        &self,
        anchor_id: &str,
        confirmed: bool,
    ) -> StoreResult<()> {
        if confirmed {
            self.conn().execute(
                "UPDATE asset_anchors
                 SET relation = 'vuln_confirmed',
                     manual_override = 1,
                     policy_clause_matched = CASE
                         WHEN policy_clause_matched IS NULL OR TRIM(policy_clause_matched) = '' THEN '[Human Confirmed] 人工复核确认漏洞成立'
                         WHEN INSTR(policy_clause_matched, 'Human Confirmed') = 0 THEN '[Human Confirmed] ' || policy_clause_matched
                         ELSE policy_clause_matched
                     END
                 WHERE id = ?1",
                params![anchor_id],
            )?;
        } else {
            self.conn().execute(
                "UPDATE asset_anchors
                 SET relation = 'tested',
                     severity = 'ignore',
                     manual_override = 1
                 WHERE id = ?1",
                params![anchor_id],
            )?;
        }
        Ok(())
    }

    pub fn list_asset_anchors(
        &self,
        project_id: &str,
        asset_id: Option<&str>,
    ) -> StoreResult<Vec<AssetAnchorRecord>> {
        let mut out = Vec::new();
        if let Some(aid) = asset_id {
            let mut stmt = self.conn().prepare(
                "SELECT a.id, a.asset_id, a.run_id, a.graph_node_id, a.relation, a.severity, a.vuln_title, a.evidence_sha256, a.manual_override, a.policy_clause_matched, a.repro_steps_json, a.http_snapshots_json, a.created_at
                 FROM asset_anchors a
                 INNER JOIN asset_nodes n ON n.id = a.asset_id
                 WHERE n.project_id = ?1 AND a.asset_id = ?2
                 ORDER BY a.created_at DESC",
            )?;
            let rows = stmt.query_map(params![project_id, aid], row_to_asset_anchor)?;
            for r in rows {
                out.push(r?);
            }
        } else {
            let mut stmt = self.conn().prepare(
                "SELECT a.id, a.asset_id, a.run_id, a.graph_node_id, a.relation, a.severity, a.vuln_title, a.evidence_sha256, a.manual_override, a.policy_clause_matched, a.repro_steps_json, a.http_snapshots_json, a.created_at
                 FROM asset_anchors a
                 INNER JOIN asset_nodes n ON n.id = a.asset_id
                 WHERE n.project_id = ?1
                 ORDER BY a.created_at DESC",
            )?;
            let rows = stmt.query_map(params![project_id], row_to_asset_anchor)?;
            for r in rows {
                out.push(r?);
            }
        }
        Ok(out)
    }

    pub fn insert_traffic_evidence(&self, rec: &TrafficEvidenceRecord) -> StoreResult<()> {
        self.conn().execute(
            "INSERT INTO traffic_evidence
             (id, asset_id, run_id, method, url, status_code, req_path, resp_path, sha256, source, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                rec.id,
                rec.asset_id,
                rec.run_id,
                rec.method,
                rec.url,
                rec.status_code,
                rec.req_path,
                rec.resp_path,
                rec.sha256,
                rec.source,
                rec.created_at,
            ],
        )?;
        Ok(())
    }

    pub fn list_traffic_evidence(
        &self,
        asset_id: Option<&str>,
        limit: usize,
    ) -> StoreResult<Vec<TrafficEvidenceRecord>> {
        let lim = limit.clamp(1, 500) as i64;
        let mut out = Vec::new();
        if let Some(aid) = asset_id {
            let mut stmt = self.conn().prepare(
                "SELECT id, asset_id, run_id, method, url, status_code, req_path, resp_path, sha256, source, created_at
                 FROM traffic_evidence
                 WHERE asset_id = ?1
                 ORDER BY created_at DESC
                 LIMIT ?2",
            )?;
            let rows = stmt.query_map(params![aid, lim], row_to_traffic_evidence)?;
            for r in rows {
                out.push(r?);
            }
        } else {
            let mut stmt = self.conn().prepare(
                "SELECT id, asset_id, run_id, method, url, status_code, req_path, resp_path, sha256, source, created_at
                 FROM traffic_evidence
                 ORDER BY created_at DESC
                 LIMIT ?1",
            )?;
            let rows = stmt.query_map(params![lim], row_to_traffic_evidence)?;
            for r in rows {
                out.push(r?);
            }
        }
        Ok(out)
    }

    /// Computes live Master Asset Graph counters from pre-loaded slices in a single pass
    /// (avoiding duplicate SQLite table scans & duplicate `metadata_json` parsing).
    pub fn summarize_asset_graph_from_slice(
        nodes: &[AssetNodeRecord],
        anchors: &[AssetAnchorRecord],
    ) -> AssetGraphSummary {
        let mut summary = AssetGraphSummary::default();

        let mut seen_params: std::collections::HashSet<String> = std::collections::HashSet::new();
        let mut seen_fps: std::collections::HashSet<String> = std::collections::HashSet::new();

        for n in nodes {
            match n.asset_type {
                AssetType::RootDomain | AssetType::Subdomain => summary.domain_count += 1,
                AssetType::Site => summary.site_count += 1,
                AssetType::Service => summary.service_count += 1,
                AssetType::Endpoint => {
                    summary.endpoint_count += 1;
                    // Also harvest query parameter names from endpoint URLs (e.g. `?id=1&token=x`)
                    if let Some((_, query)) = n.display_name.split_once('?') {
                        let q = query.split('#').next().unwrap_or(query);
                        for pair in q.split('&') {
                            let key = pair.split('=').next().unwrap_or("").trim();
                            if !key.is_empty() && key.len() <= 48 {
                                seen_params.insert(format!("{}:{}", n.id, key.to_ascii_lowercase()));
                            }
                        }
                    }
                }
                AssetType::Parameter => {
                    summary.parameter_count += 1;
                    seen_params.insert(n.canonical_key.to_ascii_lowercase());
                }
                AssetType::Fingerprint => {
                    summary.fingerprint_count += 1;
                    seen_fps.insert(n.canonical_key.to_ascii_lowercase());
                }
                AssetType::CredentialRef => {}
            }
            // Fast-path: skip JSON parse for empty/default `{}` metadata
            let raw_meta = n.metadata_json.trim();
            if raw_meta.len() > 2 {
                if let Ok(meta) = serde_json::from_str::<serde_json::Value>(raw_meta) {
                    for key in ["fingerprints", "tech", "technologies", "stack"] {
                        if let Some(arr) = meta.get(key).and_then(|v| v.as_array()) {
                            for item in arr.iter().filter_map(|v| v.as_str()) {
                                let clean = item.trim().to_ascii_lowercase();
                                if !clean.is_empty() {
                                    seen_fps.insert(clean);
                                }
                            }
                        }
                    }
                    for key in ["server", "framework", "powered_by"] {
                        if let Some(s) = meta.get(key).and_then(|v| v.as_str()) {
                            let clean = s.trim().to_ascii_lowercase();
                            if !clean.is_empty() {
                                seen_fps.insert(clean);
                            }
                        }
                    }
                    for key in ["params", "parameters", "query_params"] {
                        if let Some(arr) = meta.get(key).and_then(|v| v.as_array()) {
                            for item in arr.iter().filter_map(|v| v.as_str()) {
                                let clean = item.trim().to_ascii_lowercase();
                                if !clean.is_empty() {
                                    seen_params.insert(format!("{}:{}", n.id, clean));
                                }
                            }
                        }
                    }
                }
            }
            if n.test_status != AssetTestStatus::OutOfScope {
                summary.total_in_scope += 1;
                if n.test_status == AssetTestStatus::Tested {
                    summary.tested_in_scope += 1;
                }
            }
            if n.suspected_honeypot || n.test_status == AssetTestStatus::SuspectedHoneypot {
                summary.suspected_honeypot_count += 1;
            }
        }
        summary.parameter_count = summary.parameter_count.max(seen_params.len());
        summary.fingerprint_count = summary.fingerprint_count.max(seen_fps.len());

        for a in anchors {
            match a.relation {
                AssetAnchorRelation::VulnConfirmed => match a.severity {
                    Some(VulnSeverity::Critical) => summary.critical_count += 1,
                    Some(VulnSeverity::High) => summary.high_count += 1,
                    Some(VulnSeverity::Medium) => summary.medium_count += 1,
                    Some(VulnSeverity::Low) => summary.low_count += 1,
                    _ => {}
                },
                AssetAnchorRelation::VulnVerify => {
                    summary.verify_count += 1;
                }
                _ => {}
            }
        }

        summary.coverage_pct = if summary.total_in_scope == 0 {
            0.0
        } else {
            ((summary.tested_in_scope as f32) / (summary.total_in_scope as f32) * 100.0)
                .clamp(0.0, 100.0)
        };
        summary
    }

    /// Computes live Master Asset Graph counters and coverage for the Project Overview sidebar card.
    pub fn summarize_asset_graph(&self, project_id: &str) -> StoreResult<AssetGraphSummary> {
        let nodes = self.list_asset_nodes(project_id)?;
        let anchors = self.list_asset_anchors(project_id, None)?;
        Ok(Self::summarize_asset_graph_from_slice(&nodes, &anchors))
    }

    /// Imports a normalized asset & traffic batch (`scope.txt`, `httpx`, Burp XML, HAR) into the project graph
    /// inside a single atomic SQLite transaction (50x-200x faster than per-row auto-commit).
    pub fn import_asset_batch(
        &self,
        project_id: &str,
        batch: &ImportedAssetBatch,
        traffic_dir: Option<&Path>,
    ) -> StoreResult<(usize, usize)> {
        let mut key_to_id: HashMap<String, String> = HashMap::new();
        for existing in self.list_asset_nodes(project_id)? {
            key_to_id.insert(existing.canonical_key, existing.id);
        }

        if let Some(dir) = traffic_dir {
            if !batch.traffic.is_empty() {
                let _ = fs::create_dir_all(dir);
            }
        }

        self.conn().execute_batch("BEGIN IMMEDIATE;")?;
        let tx_res: StoreResult<(usize, usize)> = (|| {
            let mut upserted = 0usize;
            for item in &batch.nodes {
                let mut rec = AssetNodeRecord::new(
                    project_id,
                    item.asset_type,
                    &item.canonical_key,
                    &item.display_name,
                );
                rec.metadata_json = item.metadata_json.clone();
                if let Some(ref pkey) = item.parent_canonical_key {
                    rec.parent_id = key_to_id.get(pkey).cloned();
                }
                let saved = self.upsert_asset_node(&rec)?;
                key_to_id.insert(saved.canonical_key.clone(), saved.id.clone());
                upserted += 1;
            }

            let mut traffic_count = 0usize;
            for trf in &batch.traffic {
                let short_sha = if trf.sha256.len() > 24 {
                    &trf.sha256[..24]
                } else {
                    &trf.sha256
                };
                let req_rel = format!("assets/traffic/{short_sha}.req.txt");
                let resp_rel = format!("assets/traffic/{short_sha}.resp.txt");
                if let Some(dir) = traffic_dir {
                    let _ = fs::write(dir.join(format!("{short_sha}.req.txt")), &trf.request_raw);
                    let _ = fs::write(dir.join(format!("{short_sha}.resp.txt")), &trf.response_raw);
                }
                let mut rec = TrafficEvidenceRecord::new(
                    &trf.method,
                    &trf.url,
                    req_rel,
                    resp_rel,
                    &trf.sha256,
                    &trf.source,
                );
                rec.status_code = trf.status_code;
                rec.asset_id = trf
                    .asset_canonical_key
                    .as_ref()
                    .and_then(|k| key_to_id.get(k).cloned());
                self.insert_traffic_evidence(&rec)?;
                traffic_count += 1;
            }
            Ok((upserted, traffic_count))
        })();

        match tx_res {
            Ok(counts) => {
                self.conn().execute_batch("COMMIT;")?;
                Ok(counts)
            }
            Err(e) => {
                let _ = self.conn().execute_batch("ROLLBACK;");
                Err(e)
            }
        }
    }

    // ---- v0.6.7 KB Evolution Proposals & Evolution Telemetry ----

    pub fn insert_kb_evolution_proposal(&self, p: &KbEvolutionProposalRecord) -> StoreResult<()> {
        self.conn().execute(
            "INSERT INTO kb_evolution_proposals
             (id, project_id, run_id, operation, target_dir, target_rel_path, title, surprise_score, evidence_sha256, sanitization_passed, sanitization_warnings_json, unified_diff, proposed_content, status, rejection_reason, history_backup_path, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)",
            params![
                p.id,
                p.project_id,
                p.run_id,
                p.operation,
                p.target_dir,
                p.target_rel_path,
                p.title,
                p.surprise_score,
                p.evidence_sha256,
                if p.sanitization_passed { 1i64 } else { 0i64 },
                p.sanitization_warnings_json,
                p.unified_diff,
                p.proposed_content,
                p.status,
                p.rejection_reason,
                p.history_backup_path,
                p.created_at,
                p.updated_at,
            ],
        )?;
        Ok(())
    }

    pub fn list_kb_evolution_proposals(
        &self,
        status_filter: Option<&str>,
        limit: usize,
    ) -> StoreResult<Vec<KbEvolutionProposalRecord>> {
        let lim = limit.clamp(1, 200) as i64;
        let mut out = Vec::new();
        if let Some(st) = status_filter {
            let mut stmt = self.conn().prepare(
                "SELECT id, project_id, run_id, operation, target_dir, target_rel_path, title, surprise_score, evidence_sha256, sanitization_passed, sanitization_warnings_json, unified_diff, proposed_content, status, rejection_reason, history_backup_path, created_at, updated_at
                 FROM kb_evolution_proposals
                 WHERE status = ?1
                 ORDER BY created_at DESC
                 LIMIT ?2",
            )?;
            let rows = stmt.query_map(params![st, lim], row_to_kb_proposal)?;
            for r in rows {
                out.push(r?);
            }
        } else {
            let mut stmt = self.conn().prepare(
                "SELECT id, project_id, run_id, operation, target_dir, target_rel_path, title, surprise_score, evidence_sha256, sanitization_passed, sanitization_warnings_json, unified_diff, proposed_content, status, rejection_reason, history_backup_path, created_at, updated_at
                 FROM kb_evolution_proposals
                 ORDER BY created_at DESC
                 LIMIT ?1",
            )?;
            let rows = stmt.query_map(params![lim], row_to_kb_proposal)?;
            for r in rows {
                out.push(r?);
            }
        }
        Ok(out)
    }

    pub fn get_kb_evolution_proposal(
        &self,
        id: &str,
    ) -> StoreResult<Option<KbEvolutionProposalRecord>> {
        self.conn()
            .query_row(
                "SELECT id, project_id, run_id, operation, target_dir, target_rel_path, title, surprise_score, evidence_sha256, sanitization_passed, sanitization_warnings_json, unified_diff, proposed_content, status, rejection_reason, history_backup_path, created_at, updated_at
                 FROM kb_evolution_proposals WHERE id = ?1",
                params![id],
                row_to_kb_proposal,
            )
            .optional()
            .map_err(Into::into)
    }

    pub fn update_kb_evolution_proposal_status(
        &self,
        id: &str,
        status: &str,
        rejection_reason: Option<&str>,
        history_backup_path: Option<&str>,
        proposed_content: Option<&str>,
    ) -> StoreResult<()> {
        let now = Utc::now().to_rfc3339();
        self.conn().execute(
            "UPDATE kb_evolution_proposals
             SET status = ?1,
                 rejection_reason = COALESCE(?2, rejection_reason),
                 history_backup_path = COALESCE(?3, history_backup_path),
                 proposed_content = COALESCE(?4, proposed_content),
                 updated_at = ?5
             WHERE id = ?6",
            params![
                status,
                rejection_reason,
                history_backup_path,
                proposed_content,
                now,
                id,
            ],
        )?;
        Ok(())
    }

    pub fn insert_evolution_telemetry(&self, rec: &EvolutionTelemetryRecord) -> StoreResult<()> {
        self.conn().execute(
            "INSERT INTO evolution_telemetry
             (id, project_id, run_id, project_mode, active_skills_json, kb_hit_count, jev_confirmed_count, jev_rejected_count, waf_block_count, bypass_after_block_count, token_usage, elapsed_ms, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                rec.id,
                rec.project_id,
                rec.run_id,
                rec.project_mode,
                rec.active_skills_json,
                rec.kb_hit_count,
                rec.jev_confirmed_count,
                rec.jev_rejected_count,
                rec.waf_block_count,
                rec.bypass_after_block_count,
                rec.token_usage,
                rec.elapsed_ms,
                rec.created_at,
            ],
        )?;
        Ok(())
    }

    pub fn list_evolution_telemetry(&self, limit: usize) -> StoreResult<Vec<EvolutionTelemetryRecord>> {
        let lim = limit.clamp(1, 500) as i64;
        let mut stmt = self.conn().prepare(
            "SELECT id, project_id, run_id, project_mode, active_skills_json, kb_hit_count, jev_confirmed_count, jev_rejected_count, waf_block_count, bypass_after_block_count, token_usage, elapsed_ms, created_at
             FROM evolution_telemetry
             ORDER BY created_at DESC
             LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![lim], |r| {
            Ok(EvolutionTelemetryRecord {
                id: r.get(0)?,
                project_id: r.get(1)?,
                run_id: r.get(2)?,
                project_mode: r.get(3)?,
                active_skills_json: r.get(4)?,
                kb_hit_count: r.get(5)?,
                jev_confirmed_count: r.get(6)?,
                jev_rejected_count: r.get(7)?,
                waf_block_count: r.get(8)?,
                bypass_after_block_count: r.get(9)?,
                token_usage: r.get(10)?,
                elapsed_ms: r.get(11)?,
                created_at: r.get(12)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }
}

fn merge_metadata_json(old_raw: &str, new_raw: &str) -> String {
    let Ok(mut old_obj) = serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(old_raw) else {
        return new_raw.to_string();
    };
    let Ok(new_obj) = serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(new_raw) else {
        return old_raw.to_string();
    };
    for (k, v) in new_obj {
        if !v.is_null() {
            old_obj.insert(k, v);
        }
    }
    serde_json::Value::Object(old_obj).to_string()
}

fn row_to_asset_node(r: &Row<'_>) -> rusqlite::Result<AssetNodeRecord> {
    let at_raw: String = r.get(2)?;
    let asset_type = AssetType::parse(&at_raw).unwrap_or(AssetType::Site);
    let ts_raw: String = r.get(7)?;
    let tier_raw: Option<String> = r.get(9)?;
    Ok(AssetNodeRecord {
        id: r.get(0)?,
        project_id: r.get(1)?,
        asset_type,
        parent_id: r.get(3)?,
        canonical_key: r.get(4)?,
        display_name: r.get(5)?,
        metadata_json: r.get(6)?,
        test_status: AssetTestStatus::parse(&ts_raw),
        manual_override: r.get::<_, i64>(8)? != 0,
        business_tier: tier_raw.as_deref().and_then(BusinessTier::parse),
        suspected_honeypot: r.get::<_, i64>(10)? != 0,
        honeypot_reason: r.get(11)?,
        created_at: r.get(12)?,
        updated_at: r.get(13)?,
    })
}

fn row_to_asset_anchor(r: &Row<'_>) -> rusqlite::Result<AssetAnchorRecord> {
    let rel_raw: String = r.get(4)?;
    let sev_raw: Option<String> = r.get(5)?;
    let repro_raw: String = r.get(10)?;
    let snaps_raw: String = r.get(11)?;
    Ok(AssetAnchorRecord {
        id: r.get(0)?,
        asset_id: r.get(1)?,
        run_id: r.get(2)?,
        graph_node_id: r.get(3)?,
        relation: AssetAnchorRelation::parse(&rel_raw).unwrap_or(AssetAnchorRelation::Discovered),
        severity: sev_raw.as_deref().and_then(VulnSeverity::parse),
        vuln_title: r.get(6)?,
        evidence_sha256: r.get(7)?,
        manual_override: r.get::<_, i64>(8)? != 0,
        policy_clause_matched: r.get(9)?,
        repro_steps: serde_json::from_str(&repro_raw).unwrap_or_default(),
        http_snapshots: serde_json::from_str(&snaps_raw).unwrap_or_default(),
        created_at: r.get(12)?,
    })
}

fn row_to_traffic_evidence(r: &Row<'_>) -> rusqlite::Result<TrafficEvidenceRecord> {
    Ok(TrafficEvidenceRecord {
        id: r.get(0)?,
        asset_id: r.get(1)?,
        run_id: r.get(2)?,
        method: r.get(3)?,
        url: r.get(4)?,
        status_code: r.get(5)?,
        req_path: r.get(6)?,
        resp_path: r.get(7)?,
        sha256: r.get(8)?,
        source: r.get(9)?,
        created_at: r.get(10)?,
    })
}

impl GraphStore {
    /// Ensures `src_coverage_cells` exists on legacy SQLite workspace databases.
    pub fn ensure_src_coverage_schema(&self) -> StoreResult<()> {
        self.conn().execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS src_coverage_cells (
                id TEXT PRIMARY KEY,
                project_id TEXT NOT NULL,
                run_id TEXT,
                surface_key TEXT NOT NULL,
                risk_area TEXT NOT NULL,
                vector TEXT NOT NULL,
                actor TEXT NOT NULL DEFAULT 'unauth',
                status TEXT NOT NULL DEFAULT 'queued',
                priority_score REAL NOT NULL DEFAULT 0.5,
                evidence_ref TEXT,
                notes TEXT NOT NULL DEFAULT '',
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL,
                UNIQUE(project_id, surface_key, risk_area, vector, actor)
            );
            CREATE INDEX IF NOT EXISTS idx_src_coverage_frontier
                ON src_coverage_cells(project_id, status, priority_score DESC);
            "#,
        )?;
        Ok(())
    }

    /// Upserts a 4D `(surface × risk_area × vector × actor)` SRC coverage cell with
    /// Scanner-Failure Discipline (`degraded_err` never downgrades to `clean`) and
    /// `DUP_BETTER` evidence upgrade semantics (returns `(record, dup_better_upgraded)`).
    #[allow(clippy::too_many_arguments)]
    pub fn upsert_src_coverage_cell(
        &self,
        project_id: &str,
        run_id: Option<&str>,
        surface_key: &str,
        risk_area: &str,
        vector: &str,
        actor: &str,
        status: &str,
        priority_score: f64,
        evidence_ref: Option<&str>,
        notes: &str,
    ) -> StoreResult<(SrcCoverageCellRecord, bool)> {
        self.ensure_src_coverage_schema()?;
        let pid = project_id.trim();
        let surface = surface_key.trim();
        let risk = risk_area.trim().to_ascii_lowercase();
        let vec_key = vector.trim().to_ascii_lowercase();
        let act = if actor.trim().is_empty() {
            "unauth".to_string()
        } else {
            actor.trim().to_ascii_lowercase()
        };
        let norm_status = match status.trim().to_ascii_lowercase().as_str() {
            "queued" | "testing" | "verified_vuln" | "clean" | "blocked_waf" | "degraded_err"
            | "ignored" => status.trim().to_ascii_lowercase(),
            "vuln" | "confirmed" => "verified_vuln".to_string(),
            "error" | "failed" | "timeout" => "degraded_err".to_string(),
            _ => "queued".to_string(),
        };
        let clamped_prio = priority_score.clamp(0.0, 1.0);
        let now = Utc::now().to_rfc3339();

        let existing: Option<SrcCoverageCellRecord> = self
            .conn()
            .query_row(
                "SELECT id, project_id, run_id, surface_key, risk_area, vector, actor, status,
                        priority_score, evidence_ref, notes, created_at, updated_at
                 FROM src_coverage_cells
                 WHERE project_id = ?1 AND surface_key = ?2 AND risk_area = ?3 AND vector = ?4 AND actor = ?5",
                params![pid, surface, risk, vec_key, act],
                row_to_src_coverage_cell,
            )
            .optional()?;

        if let Some(ex) = existing {
            // Never overwrite a verified_vuln back to queued/clean, and enforce DUP_BETTER upgrades.
            let mut dup_better = false;
            let next_status = if ex.status == "verified_vuln" && norm_status != "verified_vuln" {
                ex.status.clone()
            } else if ex.status == "degraded_err" && norm_status == "queued" {
                ex.status.clone()
            } else {
                norm_status.clone()
            };
            let incoming_ev = evidence_ref.map(str::trim).filter(|s| !s.is_empty());
            let next_ev = if let Some(ev) = incoming_ev {
                if ex.status == "verified_vuln"
                    && norm_status == "verified_vuln"
                    && (ex.evidence_ref.as_deref() != Some(ev) || clamped_prio > ex.priority_score)
                {
                    dup_better = true;
                }
                Some(ev.to_string())
            } else {
                ex.evidence_ref.clone()
            };
            let next_prio = ex.priority_score.max(clamped_prio);
            let next_notes = if notes.trim().is_empty() {
                ex.notes.clone()
            } else if dup_better {
                format!("[DUP_BETTER] {} | prev: {}", notes.trim(), ex.notes.trim())
            } else {
                notes.trim().to_string()
            };
            let next_run = run_id.map(ToString::to_string).or(ex.run_id.clone());

            self.conn().execute(
                "UPDATE src_coverage_cells
                 SET run_id = ?1, status = ?2, priority_score = ?3, evidence_ref = ?4, notes = ?5, updated_at = ?6
                 WHERE id = ?7",
                params![next_run, next_status, next_prio, next_ev, next_notes, now, ex.id],
            )?;
            let updated = SrcCoverageCellRecord {
                id: ex.id,
                project_id: ex.project_id,
                run_id: next_run,
                surface_key: ex.surface_key,
                risk_area: ex.risk_area,
                vector: ex.vector,
                actor: ex.actor,
                status: next_status,
                priority_score: next_prio,
                evidence_ref: next_ev,
                notes: next_notes,
                created_at: ex.created_at,
                updated_at: now,
            };
            return Ok((updated, dup_better));
        }

        let id = format!("cov_{}", &uuid::Uuid::new_v4().simple().to_string()[..12]);
        let ev_owned = evidence_ref
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);
        self.conn().execute(
            "INSERT INTO src_coverage_cells
             (id, project_id, run_id, surface_key, risk_area, vector, actor, status, priority_score, evidence_ref, notes, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                id,
                pid,
                run_id,
                surface,
                risk,
                vec_key,
                act,
                norm_status,
                clamped_prio,
                ev_owned,
                notes.trim(),
                now,
                now
            ],
        )?;
        Ok((
            SrcCoverageCellRecord {
                id,
                project_id: pid.to_string(),
                run_id: run_id.map(ToString::to_string),
                surface_key: surface.to_string(),
                risk_area: risk,
                vector: vec_key,
                actor: act,
                status: norm_status,
                priority_score: clamped_prio,
                evidence_ref: ev_owned,
                notes: notes.trim().to_string(),
                created_at: now.clone(),
                updated_at: now,
            },
            false,
        ))
    }

    /// Returns the highest-priority untested (`queued` / `degraded_err`) SRC frontier cells.
    pub fn next_src_frontier_cells(
        &self,
        project_id: &str,
        risk_area: Option<&str>,
        limit: usize,
    ) -> StoreResult<Vec<SrcCoverageCellRecord>> {
        self.ensure_src_coverage_schema()?;
        let lim = limit.clamp(1, 50) as i64;
        let mut out = Vec::new();
        if let Some(risk) = risk_area.map(str::trim).filter(|s| !s.is_empty()) {
            let mut stmt = self.conn().prepare(
                "SELECT id, project_id, run_id, surface_key, risk_area, vector, actor, status,
                        priority_score, evidence_ref, notes, created_at, updated_at
                 FROM src_coverage_cells
                 WHERE project_id = ?1 AND risk_area = ?2 AND status IN ('queued', 'degraded_err')
                 ORDER BY CASE status WHEN 'queued' THEN 0 ELSE 1 END, priority_score DESC, updated_at ASC
                 LIMIT ?3",
            )?;
            let rows = stmt.query_map(
                params![project_id, risk.to_ascii_lowercase(), lim],
                row_to_src_coverage_cell,
            )?;
            for r in rows {
                out.push(r?);
            }
        } else {
            let mut stmt = self.conn().prepare(
                "SELECT id, project_id, run_id, surface_key, risk_area, vector, actor, status,
                        priority_score, evidence_ref, notes, created_at, updated_at
                 FROM src_coverage_cells
                 WHERE project_id = ?1 AND status IN ('queued', 'degraded_err')
                 ORDER BY CASE status WHEN 'queued' THEN 0 ELSE 1 END, priority_score DESC, updated_at ASC
                 LIMIT ?2",
            )?;
            let rows = stmt.query_map(params![project_id, lim], row_to_src_coverage_cell)?;
            for r in rows {
                out.push(r?);
            }
        }
        Ok(out)
    }

    /// Computes aggregate SRC coverage frontier progress metrics for a project.
    pub fn summarize_src_coverage(&self, project_id: &str) -> StoreResult<SrcCoverageSummary> {
        self.ensure_src_coverage_schema()?;
        let mut summary = SrcCoverageSummary::default();
        let mut stmt = self.conn().prepare(
            "SELECT status, COUNT(*) FROM src_coverage_cells WHERE project_id = ?1 GROUP BY status",
        )?;
        let rows = stmt.query_map(params![project_id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as usize))
        })?;
        for row in rows {
            let (st, cnt) = row?;
            summary.total_cells += cnt;
            match st.as_str() {
                "queued" => summary.queued += cnt,
                "testing" => summary.testing += cnt,
                "verified_vuln" => summary.verified_vuln += cnt,
                "clean" => summary.clean += cnt,
                "blocked_waf" => summary.blocked_waf += cnt,
                "degraded_err" => summary.degraded_err += cnt,
                "ignored" => summary.ignored += cnt,
                _ => {}
            }
        }
        summary.distinct_surfaces = self.conn().query_row(
            "SELECT COUNT(DISTINCT surface_key) FROM src_coverage_cells WHERE project_id = ?1",
            params![project_id],
            |r| r.get::<_, i64>(0),
        )? as usize;
        Ok(summary)
    }

    /// Formats a <=250-token compact SRC Coverage Frontier digest for system prompt injection.
    pub fn format_src_frontier_digest(&self, project_id: &str, top_n: usize) -> String {
        let Ok(sum) = self.summarize_src_coverage(project_id) else {
            return String::new();
        };
        if sum.total_cells == 0 {
            return "### SRC Coverage Frontier\n- 覆盖矩阵尚未初始化：首轮侦察请使用 `code_mode` (`h.src.passive_recon` / `h.src.harvest_js`) 收集资产与路由，并调用 `src_frontier_record` 批量入队，再通过 `src_frontier_next` 驱动高优验证。".to_string();
        }
        let top = self
            .next_src_frontier_cells(project_id, None, top_n.clamp(1, 6))
            .unwrap_or_default();
        let mut lines = vec![format!(
            "### SRC Coverage Frontier (surfaces={}, cells={}, queued={}, verified={}, clean={}, waf={}, degraded={})",
            sum.distinct_surfaces,
            sum.total_cells,
            sum.queued,
            sum.verified_vuln,
            sum.clean,
            sum.blocked_waf,
            sum.degraded_err
        )];
        for c in top {
            lines.push(format!(
                "- [p={:.2} {}] `{}` × `{}`/`{}` (actor=`{}`)",
                c.priority_score, c.status, c.surface_key, c.risk_area, c.vector, c.actor
            ));
        }
        lines.join("\n")
    }
}

fn row_to_src_coverage_cell(r: &Row<'_>) -> rusqlite::Result<SrcCoverageCellRecord> {
    Ok(SrcCoverageCellRecord {
        id: r.get(0)?,
        project_id: r.get(1)?,
        run_id: r.get(2)?,
        surface_key: r.get(3)?,
        risk_area: r.get(4)?,
        vector: r.get(5)?,
        actor: r.get(6)?,
        status: r.get(7)?,
        priority_score: r.get(8)?,
        evidence_ref: r.get(9)?,
        notes: r.get(10)?,
        created_at: r.get(11)?,
        updated_at: r.get(12)?,
    })
}

fn row_to_kb_proposal(r: &Row<'_>) -> rusqlite::Result<KbEvolutionProposalRecord> {
    Ok(KbEvolutionProposalRecord {
        id: r.get(0)?,
        project_id: r.get(1)?,
        run_id: r.get(2)?,
        operation: r.get(3)?,
        target_dir: r.get(4)?,
        target_rel_path: r.get(5)?,
        title: r.get(6)?,
        surprise_score: r.get(7)?,
        evidence_sha256: r.get(8)?,
        sanitization_passed: r.get::<_, i64>(9)? != 0,
        sanitization_warnings_json: r.get(10)?,
        unified_diff: r.get(11)?,
        proposed_content: r.get(12)?,
        status: r.get(13)?,
        rejection_reason: r.get(14)?,
        history_backup_path: r.get(15)?,
        created_at: r.get(16)?,
        updated_at: r.get(17)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn v068_asset_store_persists_business_tier_honeypot_clause_repro_and_snapshots() {
        let store = GraphStore::open_in_memory().unwrap();
        let mut node = AssetNodeRecord::new(
            "proj-bili",
            AssetType::Endpoint,
            "endpoint|api.bilibili.com|GET|/x/user/info",
            "GET /x/user/info",
        );
        node.business_tier = Some(BusinessTier::L0);
        let saved = store.upsert_asset_node(&node).unwrap();
        assert_eq!(saved.business_tier, Some(BusinessTier::L0));
        assert!(!saved.suspected_honeypot);

        // Toggle honeypot flag and verify summary count
        let hp = store
            .set_asset_suspected_honeypot(&saved.id, true, Some("5 consecutive similar 200 OKs"))
            .unwrap();
        assert!(hp.suspected_honeypot);
        assert_eq!(hp.honeypot_reason.as_deref(), Some("5 consecutive similar 200 OKs"));

        // Lock manual_override and verify tier update protection
        let locked = store.set_asset_manual_override(&saved.id, true).unwrap();
        assert!(locked.manual_override);
        let ignored_auto = store
            .update_asset_business_tier(&saved.id, Some(BusinessTier::L3), false)
            .unwrap();
        assert_eq!(ignored_auto.business_tier, Some(BusinessTier::L0));

        // Promote JEV finding with policy clause + repro_steps + http_snapshots
        let anchor = store
            .promote_jev_finding_to_asset_v2(
                &saved.id,
                "run-1",
                "node-1",
                FindingTrustState::Confirmed,
                VulnSeverity::High,
                "哔哩哔哩-用户信息接口-水平越权",
                Some("deadbeef"),
                Some("核心业务敏感越权/管理后台绕过"),
                vec![ReproStep {
                    step_number: 1,
                    title: "修改 uid 参数重放请求".to_string(),
                    navigation_path: Some("设置 --> 个人信息".to_string()),
                    detail: "将 uid 替换为测试账号 B 的 ID".to_string(),
                    http_request: Some("GET /x/user/info?uid=2 HTTP/1.1".to_string()),
                    http_response: Some("HTTP/1.1 200 OK\n{\"uid\":2}".to_string()),
                    evidence_sha256: Some("deadbeef".to_string()),
                }],
                vec![HttpSnapshot {
                    method: "GET".to_string(),
                    url: "https://api.bilibili.com/x/user/info?uid=2".to_string(),
                    status_code: Some(200),
                    request_raw: "GET /x/user/info?uid=2 HTTP/1.1".to_string(),
                    response_raw: "HTTP/1.1 200 OK\n{\"uid\":2}".to_string(),
                    sha256: "deadbeef".to_string(),
                    captured_at: Some("2026-12-16T08:00:00Z".to_string()),
                }],
            )
            .unwrap()
            .expect("promoted anchor");

        let anchors = store.list_asset_anchors("proj-bili", Some(&saved.id)).unwrap();
        assert_eq!(anchors.len(), 1);
        assert_eq!(anchors[0].id, anchor.id);
        assert_eq!(
            anchors[0].policy_clause_matched.as_deref(),
            Some("核心业务敏感越权/管理后台绕过")
        );
        assert_eq!(anchors[0].repro_steps.len(), 1);
        assert_eq!(anchors[0].http_snapshots.len(), 1);

        let summary = store.summarize_asset_graph("proj-bili").unwrap();
        assert_eq!(summary.high_count, 1);
        assert_eq!(summary.suspected_honeypot_count, 1);
    }

    #[test]
    fn v073_src_coverage_frontier_priority_degraded_and_dup_better() {
        let store = GraphStore::open_in_memory().unwrap();

        let (c1, up1) = store
            .upsert_src_coverage_cell(
                "proj-src",
                Some("run-1"),
                "GET /api/v2/orders/{id}",
                "authz",
                "bola_id_swap",
                "user_b",
                "queued",
                0.92,
                None,
                "from js harvest",
            )
            .unwrap();
        assert!(!up1);
        assert_eq!(c1.status, "queued");

        let _ = store
            .upsert_src_coverage_cell(
                "proj-src",
                Some("run-1"),
                "GET /api/v2/public/banner",
                "info_leak",
                "header_check",
                "unauth",
                "degraded_err",
                0.40,
                None,
                "timeout on upstream",
            )
            .unwrap();

        // Scanner-Failure Discipline: re-queueing a degraded_err cell must keep degraded_err until re-verified
        let (degraded_kept, _) = store
            .upsert_src_coverage_cell(
                "proj-src",
                Some("run-1"),
                "GET /api/v2/public/banner",
                "info_leak",
                "header_check",
                "unauth",
                "queued",
                0.40,
                None,
                "",
            )
            .unwrap();
        assert_eq!(degraded_kept.status, "degraded_err");

        let next = store.next_src_frontier_cells("proj-src", None, 5).unwrap();
        assert_eq!(next.len(), 2);
        assert_eq!(next[0].surface_key, "GET /api/v2/orders/{id}");

        // Verify finding then upgrade via DUP_BETTER with stronger evidence hash
        let (_, up_first) = store
            .upsert_src_coverage_cell(
                "proj-src",
                Some("run-1"),
                "GET /api/v2/orders/{id}",
                "authz",
                "bola_id_swap",
                "user_b",
                "verified_vuln",
                0.92,
                Some("sha256:aaa111"),
                "initial proof",
            )
            .unwrap();
        assert!(!up_first);

        let (upgraded_rec, up_second) = store
            .upsert_src_coverage_cell(
                "proj-src",
                Some("run-2"),
                "GET /api/v2/orders/{id}",
                "authz",
                "bola_id_swap",
                "user_b",
                "verified_vuln",
                0.98,
                Some("sha256:bbb222"),
                "full dual-account baseline diff",
            )
            .unwrap();
        assert!(up_second);
        assert!(upgraded_rec.notes.starts_with("[DUP_BETTER]"));
        assert_eq!(upgraded_rec.evidence_ref.as_deref(), Some("sha256:bbb222"));

        let digest = store.format_src_frontier_digest("proj-src", 5);
        assert!(digest.contains("verified=1"));
        assert!(digest.contains("degraded=1"));
    }
}
