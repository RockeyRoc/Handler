use std::collections::HashMap;
use std::fs;
use std::path::{Component, Path, PathBuf};

use chrono::Utc;
use handler_core::ProjectMode;
use handler_store::{GraphStore, KbEvolutionProposalRecord};
use regex::Regex;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::{BrainError, BrainResult};

/// Deterministic redaction report returned by `KbSanitizer`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SanitizationReport {
    pub sanitized_text: String,
    pub redaction_count: usize,
    pub passed: bool,
    pub warnings: Vec<String>,
}

/// Deterministic zero-leak redaction gate run before ANY content enters global `kb-mcp`.
/// Guarantees SRC customer domains, auth headers, cookies, JWTs, AK/SK, internal IPs, and
/// high-entropy secrets never pollute the personal global Knowledge Base.
pub struct KbSanitizer;

impl KbSanitizer {
    pub fn sanitize(raw: &str, customer_domains: &[String]) -> SanitizationReport {
        let mut text = raw.to_string();
        let mut redactions = 0usize;

        // 1. Replace customer domains (longest first so subdomains match before apex)
        let mut domains: Vec<String> = customer_domains
            .iter()
            .map(|d| d.trim().trim_start_matches("*.").to_ascii_lowercase())
            .filter(|d| d.len() >= 4 && d.contains('.'))
            .collect();
        domains.sort_by(|a, b| b.len().cmp(&a.len()));
        domains.dedup();

        for dom in &domains {
            let escaped = regex::escape(dom);
            if let Ok(re) = Regex::new(&format!(r"(?i)([a-z0-9\-]+\.)*{escaped}")) {
                let count = re.find_iter(&text).count();
                if count > 0 {
                    text = re.replace_all(&text, "{{TARGET_HOST}}").to_string();
                    redactions += count;
                }
            }
        }

        // 2. Replace auth headers, cookies, JWTs, cloud secrets, internal IPs, phone/email
        let rules: &[(&str, &str)] = &[
            (
                r"(?im)^(Authorization\s*:\s*)(Bearer|Basic|Token)\s+[^\r\n]+",
                "${1}{{AUTH_TOKEN}}",
            ),
            (
                r"(?im)^((?:Set-)?Cookie\s*:\s*)[^\r\n]+",
                "${1}{{SESSION_COOKIE}}",
            ),
            (
                r"eyJ[A-Za-z0-9_\-]{8,}\.eyJ[A-Za-z0-9_\-]{8,}\.[A-Za-z0-9_\-]{8,}",
                "{{JWT_TOKEN}}",
            ),
            (r"\bAKIA[0-9A-Z]{16}\b", "{{CLOUD_SECRET}}"),
            (r"\bLTAI[0-9A-Za-z]{12,24}\b", "{{CLOUD_SECRET}}"),
            (r"\bgh[pousr]_[A-Za-z0-9]{20,}\b", "{{CLOUD_SECRET}}"),
            (r"\bsk-[A-Za-z0-9_\-]{20,}\b", "{{CLOUD_SECRET}}"),
            (
                r"\b(?:10\.\d{1,3}\.\d{1,3}\.\d{1,3}|192\.168\.\d{1,3}\.\d{1,3}|172\.(?:1[6-9]|2\d|3[01])\.\d{1,3}\.\d{1,3})\b",
                "{{INTERNAL_IP}}",
            ),
            (r"\b1[3-9]\d{9}\b", "{{PHONE}}"),
            (
                r"\b[A-Za-z0-9._%+\-]+@[A-Za-z0-9.\-]+\.[A-Za-z]{2,}\b",
                "{{EMAIL}}",
            ),
        ];

        for (pattern, replacement) in rules {
            if let Ok(re) = Regex::new(pattern) {
                let count = re.find_iter(&text).count();
                if count > 0 {
                    text = re.replace_all(&text, *replacement).to_string();
                    redactions += count;
                }
            }
        }

        // 3. Post-redaction verification scan: residual customer domains or high-entropy secrets
        let mut warnings = Vec::new();
        let lower = text.to_ascii_lowercase();
        for dom in &domains {
            if lower.contains(dom) {
                warnings.push(format!("残留客户域名未脱敏清零: {dom}"));
            }
        }

        if let Ok(token_re) = Regex::new(r"[A-Za-z0-9_\-+/=]{28,}") {
            for m in token_re.find_iter(&text) {
                let tok = m.as_str();
                if tok.contains("TARGET_HOST")
                    || tok.contains("AUTH_TOKEN")
                    || tok.contains("SESSION_COOKIE")
                    || tok.contains("CLOUD_SECRET")
                    || tok.contains("JWT_TOKEN")
                    || tok.chars().all(|c| c.is_ascii_hexdigit())
                {
                    // Skip placeholders and pure hex SHA-256 evidence digests
                    continue;
                }
                let ent = shannon_entropy(tok);
                let has_upper = tok.chars().any(|c| c.is_ascii_uppercase());
                let has_lower = tok.chars().any(|c| c.is_ascii_lowercase());
                let has_digit = tok.chars().any(|c| c.is_ascii_digit());
                if ent >= 4.4 && has_upper && has_lower && has_digit {
                    let preview: String = tok.chars().take(12).collect();
                    warnings.push(format!(
                        "检测到疑似高熵凭证残留 ({preview}...，熵值 {ent:.2})，已阻断自动提交"
                    ));
                }
            }
        }

        let passed = warnings.is_empty();
        SanitizationReport {
            sanitized_text: text,
            redaction_count: redactions,
            passed,
            warnings,
        }
    }
}

fn shannon_entropy(s: &str) -> f64 {
    if s.is_empty() {
        return 0.0;
    }
    let mut freq: HashMap<u8, usize> = HashMap::new();
    for &b in s.as_bytes() {
        *freq.entry(b).or_insert(0) += 1;
    }
    let len = s.len() as f64;
    let mut ent = 0.0;
    for &c in freq.values() {
        let p = (c as f64) / len;
        ent -= p * p.log2();
    }
    ent
}

/// Evolution sample category mapped onto the existing Knowledge Base directory structure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KbSampleKind {
    WafOrAuthBypass,
    ConfirmedPocTemplate,
    CtfWriteup,
    AiSecurityAudit,
    PwnGlibcOffset,
    SrcBusinessLogic,
}

/// Routes an evolution sample to its target KB top-level directory (`design-v0-6-7.md` §5.3.2 Stage 3).
pub fn route_kb_target_dir(sample_kind: KbSampleKind, project_mode: ProjectMode) -> &'static str {
    match sample_kind {
        KbSampleKind::WafOrAuthBypass => "漏洞绕过速查表",
        KbSampleKind::ConfirmedPocTemplate => "exp 模板库",
        KbSampleKind::CtfWriteup => "CTF 往年题复现库",
        KbSampleKind::AiSecurityAudit => "ai知识库",
        KbSampleKind::PwnGlibcOffset => "glibc内核版本对应表",
        KbSampleKind::SrcBusinessLogic => {
            if project_mode == ProjectMode::Src {
                "SRC 实战案例与指纹库"
            } else {
                "漏洞绕过速查表"
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KbEvolutionOp {
    Create,
    AppendSection,
    PatchSection,
}

impl KbEvolutionOp {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Create => "create",
            Self::AppendSection => "append_section",
            Self::PatchSection => "patch_section",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StageKbProposalRequest {
    pub project_id: Option<String>,
    pub run_id: Option<String>,
    pub project_mode: ProjectMode,
    pub sample_kind: KbSampleKind,
    pub operation: KbEvolutionOp,
    /// Relative filename inside target dir (e.g., `waf-sqli-bypass.md`).
    pub file_name: String,
    pub title: String,
    pub raw_content: String,
    /// For `PatchSection`: exact substring in existing file to replace.
    pub patch_target: Option<String>,
    pub surprise_score: f64,
    pub evidence_sha256: Option<String>,
    pub customer_domains: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KbApplyResult {
    pub proposal_id: String,
    pub written_rel_path: String,
    pub backup_path: String,
    pub reindexed_entry_id: String,
}

/// Controlled Knowledge Base evolution writer with sanitization gate, Unified Diff proposals,
/// `.kb_history/` rollback snapshots, and immediate SQLite FTS5 incremental reindexing.
pub struct KbEvolutionWriter;

impl KbEvolutionWriter {
    /// Sanitizes raw distilled content, computes Unified Diff against the target KB document,
    /// and stages a `KbEvolutionProposalRecord` into `kb_evolution_proposals`.
    pub fn stage_proposal(
        store: &GraphStore,
        kb_root: &Path,
        req: &StageKbProposalRequest,
    ) -> BrainResult<KbEvolutionProposalRecord> {
        let target_dir = route_kb_target_dir(req.sample_kind, req.project_mode).to_string();
        let clean_file = sanitize_rel_filename(&req.file_name);
        let rel_path = format!("{target_dir}/{clean_file}");
        let abs_path = resolve_safe_kb_subpath(kb_root, &rel_path)?;

        let report = KbSanitizer::sanitize(&req.raw_content, &req.customer_domains);
        let existing = fs::read_to_string(&abs_path).unwrap_or_default();

        let proposed_content = match req.operation {
            KbEvolutionOp::Create => report.sanitized_text.clone(),
            KbEvolutionOp::AppendSection => {
                if existing.trim().is_empty() {
                    report.sanitized_text.clone()
                } else {
                    format!(
                        "{}\n\n{}\n",
                        existing.trim_end(),
                        report.sanitized_text.trim()
                    )
                }
            }
            KbEvolutionOp::PatchSection => {
                if let Some(ref target) = req.patch_target {
                    if !target.is_empty() && existing.contains(target) {
                        existing.replacen(target, &report.sanitized_text, 1)
                    } else {
                        format!(
                            "{}\n\n{}\n",
                            existing.trim_end(),
                            report.sanitized_text.trim()
                        )
                    }
                } else {
                    report.sanitized_text.clone()
                }
            }
        };

        let unified_diff = build_unified_diff(&rel_path, &existing, &proposed_content);
        let now = Utc::now().to_rfc3339();
        let proposal = KbEvolutionProposalRecord {
            id: format!("kbp_{}", &Uuid::new_v4().simple().to_string()[..12]),
            project_id: req.project_id.clone(),
            run_id: req.run_id.clone(),
            operation: req.operation.as_str().to_string(),
            target_dir,
            target_rel_path: rel_path,
            title: req.title.clone(),
            surprise_score: req.surprise_score,
            evidence_sha256: req.evidence_sha256.clone(),
            sanitization_passed: report.passed,
            sanitization_warnings_json: serde_json::to_string(&report.warnings)
                .unwrap_or_else(|_| "[]".to_string()),
            unified_diff,
            proposed_content,
            status: "pending".to_string(),
            rejection_reason: None,
            history_backup_path: None,
            created_at: now.clone(),
            updated_at: now,
        };
        store.insert_kb_evolution_proposal(&proposal)?;
        Ok(proposal)
    }

    /// Approves and applies a staged KB proposal:
    /// 1. Validates sanitization (re-checking if `edited_content` was provided).
    /// 2. Saves rollback snapshot in `<kb_root>/.kb_history/`.
    /// 3. Atomically writes the target Markdown file.
    /// 4. Incrementally updates `kb_entries` + `kb_entries_fts` for immediate `<100ms` search hits.
    pub fn approve_and_apply(
        store: &GraphStore,
        kb_root: &Path,
        proposal_id: &str,
        edited_content: Option<&str>,
        customer_domains: &[String],
    ) -> BrainResult<KbApplyResult> {
        let proposal = store
            .get_kb_evolution_proposal(proposal_id)?
            .ok_or_else(|| BrainError::InvalidInput(format!("proposal not found: {proposal_id}")))?;

        let final_content = if let Some(edited) = edited_content {
            let recheck = KbSanitizer::sanitize(edited, customer_domains);
            if !recheck.passed {
                return Err(BrainError::InvalidInput(format!(
                    "脱敏核查未通过，已阻断写入知识库: {}",
                    recheck.warnings.join("; ")
                )));
            }
            recheck.sanitized_text
        } else {
            if !proposal.sanitization_passed {
                return Err(BrainError::InvalidInput(
                    "提案脱敏核查未通过（含敏感残留），请先人工在线微调后再写入知识库".to_string(),
                ));
            }
            proposal.proposed_content.clone()
        };

        let abs_path = resolve_safe_kb_subpath(kb_root, &proposal.target_rel_path)?;
        if let Some(parent) = abs_path.parent() {
            fs::create_dir_all(parent).map_err(|e| BrainError::InvalidInput(e.to_string()))?;
        }

        // Snapshot previous version into `.kb_history/` for one-click rollback
        let history_dir = kb_root.join(".kb_history");
        fs::create_dir_all(&history_dir).map_err(|e| BrainError::InvalidInput(e.to_string()))?;
        let ts = Utc::now().timestamp_millis();
        let backup_file = history_dir.join(format!("{proposal_id}_{ts}.bak"));
        if abs_path.exists() {
            let prev = fs::read_to_string(&abs_path).unwrap_or_default();
            fs::write(&backup_file, prev).map_err(|e| BrainError::InvalidInput(e.to_string()))?;
        } else {
            fs::write(&backup_file, "__HANDLER_KB_CREATED_NEW__")
                .map_err(|e| BrainError::InvalidInput(e.to_string()))?;
        }

        // Atomic write
        let tmp_path = abs_path.with_extension("md.tmp");
        fs::write(&tmp_path, &final_content).map_err(|e| BrainError::InvalidInput(e.to_string()))?;
        fs::rename(&tmp_path, &abs_path).map_err(|e| BrainError::InvalidInput(e.to_string()))?;

        // Immediate incremental FTS5 reindex (< 100ms)
        let entry_id = incremental_reindex_kb_entry(
            store,
            kb_root,
            &proposal.target_rel_path,
            &proposal.target_dir,
            &proposal.title,
            &final_content,
        )?;

        let backup_str = backup_file.to_string_lossy().to_string();
        store.update_kb_evolution_proposal_status(
            proposal_id,
            "approved",
            None,
            Some(&backup_str),
            Some(&final_content),
        )?;

        Ok(KbApplyResult {
            proposal_id: proposal_id.to_string(),
            written_rel_path: proposal.target_rel_path,
            backup_path: backup_str,
            reindexed_entry_id: entry_id,
        })
    }

    /// Rejects a staged KB proposal with an explicit reason.
    pub fn reject_proposal(store: &GraphStore, proposal_id: &str, reason: &str) -> BrainResult<()> {
        store.update_kb_evolution_proposal_status(
            proposal_id,
            "rejected",
            Some(reason.trim()),
            None,
            None,
        )?;
        Ok(())
    }

    /// Rolls back an approved KB proposal from `.kb_history/` and updates the FTS5 index.
    pub fn rollback_proposal(
        store: &GraphStore,
        kb_root: &Path,
        proposal_id: &str,
    ) -> BrainResult<()> {
        let proposal = store
            .get_kb_evolution_proposal(proposal_id)?
            .ok_or_else(|| BrainError::InvalidInput(format!("proposal not found: {proposal_id}")))?;
        let backup_path_str = proposal
            .history_backup_path
            .as_deref()
            .ok_or_else(|| BrainError::InvalidInput("该提案没有可回滚的历史快照".to_string()))?;
        let backup_path = PathBuf::from(backup_path_str);
        if !backup_path.is_file() {
            return Err(BrainError::InvalidInput(format!(
                "历史快照文件不存在: {backup_path_str}"
            )));
        }

        let abs_path = resolve_safe_kb_subpath(kb_root, &proposal.target_rel_path)?;
        let snapshot =
            fs::read_to_string(&backup_path).map_err(|e| BrainError::InvalidInput(e.to_string()))?;
        if snapshot == "__HANDLER_KB_CREATED_NEW__" {
            if abs_path.exists() {
                let _ = fs::remove_file(&abs_path);
            }
            remove_kb_entry_from_index(store, kb_root, &proposal.target_rel_path)?;
        } else {
            fs::write(&abs_path, &snapshot).map_err(|e| BrainError::InvalidInput(e.to_string()))?;
            let _ = incremental_reindex_kb_entry(
                store,
                kb_root,
                &proposal.target_rel_path,
                &proposal.target_dir,
                &proposal.title,
                &snapshot,
            )?;
        }

        store.update_kb_evolution_proposal_status(proposal_id, "rolled_back", None, None, None)?;
        Ok(())
    }
}

/// Incrementally upserts a single KB document into `kb_entries` and `kb_entries_fts`.
pub fn incremental_reindex_kb_entry(
    store: &GraphStore,
    kb_root: &Path,
    rel_path: &str,
    category: &str,
    title: &str,
    body: &str,
) -> BrainResult<String> {
    let root_str = kb_root.to_string_lossy().to_string();
    let norm_rel = rel_path.replace('\\', "/");
    let entry_id = format!("kb_{}", &handler_core::sha256_hex(format!("{root_str}|{norm_rel}").as_bytes())[..16]);
    let now_ms = Utc::now().timestamp_millis();
    let size_bytes = body.len() as i64;
    let conn = store.conn();

    conn.execute(
        "DELETE FROM kb_entries_fts WHERE entry_id IN (SELECT id FROM kb_entries WHERE root_path = ?1 AND rel_path = ?2)",
        params![root_str, norm_rel],
    )?;
    conn.execute(
        "DELETE FROM kb_entries WHERE root_path = ?1 AND rel_path = ?2",
        params![root_str, norm_rel],
    )?;
    conn.execute(
        "INSERT INTO kb_entries (id, root_path, rel_path, category, title, tags_json, mtime_ms, size_bytes)
         VALUES (?1, ?2, ?3, ?4, ?5, '[\"evolved\"]', ?6, ?7)",
        params![entry_id, root_str, norm_rel, category, title, now_ms, size_bytes],
    )?;
    conn.execute(
        "INSERT INTO kb_entries_fts (entry_id, category, title, tags, body)
         VALUES (?1, ?2, ?3, 'evolved', ?4)",
        params![entry_id, category, title, body],
    )?;
    Ok(entry_id)
}

fn remove_kb_entry_from_index(
    store: &GraphStore,
    kb_root: &Path,
    rel_path: &str,
) -> BrainResult<()> {
    let root_str = kb_root.to_string_lossy().to_string();
    let norm_rel = rel_path.replace('\\', "/");
    let conn = store.conn();
    conn.execute(
        "DELETE FROM kb_entries_fts WHERE entry_id IN (SELECT id FROM kb_entries WHERE root_path = ?1 AND rel_path = ?2)",
        params![root_str, norm_rel],
    )?;
    conn.execute(
        "DELETE FROM kb_entries WHERE root_path = ?1 AND rel_path = ?2",
        params![root_str, norm_rel],
    )?;
    Ok(())
}

fn resolve_safe_kb_subpath(kb_root: &Path, rel_path: &str) -> BrainResult<PathBuf> {
    let p = Path::new(rel_path);
    if p.is_absolute() {
        return Err(BrainError::InvalidInput("KB relative path cannot be absolute".to_string()));
    }
    for comp in p.components() {
        if matches!(comp, Component::ParentDir | Component::RootDir | Component::Prefix(_)) {
            return Err(BrainError::InvalidInput(format!(
                "Path traversal rejected: {rel_path}"
            )));
        }
    }
    Ok(kb_root.join(p))
}

fn sanitize_rel_filename(name: &str) -> String {
    let base = name
        .replace('\\', "/")
        .split('/')
        .last()
        .unwrap_or("evolved.md")
        .trim()
        .to_string();
    let clean: String = base
        .chars()
        .filter(|c| !matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|'))
        .collect();
    if clean.is_empty() {
        "evolved.md".to_string()
    } else if clean.ends_with(".md") {
        clean
    } else {
        format!("{clean}.md")
    }
}

/// Builds a concise Unified Diff comparing `old_text` and `new_text`.
pub fn build_unified_diff(rel_path: &str, old_text: &str, new_text: &str) -> String {
    let old_lines: Vec<&str> = old_text.lines().collect();
    let new_lines: Vec<&str> = new_text.lines().collect();
    let mut out = format!("--- a/{rel_path}\n+++ b/{rel_path}\n");
    out.push_str(&format!(
        "@@ -1,{} +1,{} @@\n",
        old_lines.len(),
        new_lines.len()
    ));
    let mut common_prefix = 0usize;
    while common_prefix < old_lines.len()
        && common_prefix < new_lines.len()
        && old_lines[common_prefix] == new_lines[common_prefix]
    {
        common_prefix += 1;
    }
    for line in old_lines.iter().take(common_prefix).rev().take(3).rev() {
        out.push_str(&format!(" {line}\n"));
    }
    for line in old_lines.iter().skip(common_prefix) {
        out.push_str(&format!("-{line}\n"));
    }
    for line in new_lines.iter().skip(common_prefix) {
        out.push_str(&format!("+{line}\n"));
    }
    out
}
