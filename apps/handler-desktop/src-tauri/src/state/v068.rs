use std::fs;
use std::path::{Path, PathBuf};

use base64::engine::general_purpose::STANDARD as B64_STANDARD;
use base64::Engine;
use handler_core::{
    validate_src_report_summary, AssetAnchorRecord, AssetNodeRecord, AssetTestStatus, BusinessTier,
    HoneypotUserAction, PolicyExtractor, ProjectMode, ScoringPolicy, Workspace,
};
use handler_store::GraphStore;
use regex::Regex;
use serde_json::json;

use crate::doc_reader;
use crate::state::{
    lock_or_recover, DesktopState, GeneratedSrcReportDto, ImportPolicyResultDto,
    ProjectLayoutMigrationResultDto, ProjectLayoutStatusDto, SecurityAlertEvent,
    SessionMcpMountResultDto, SlashCommandResultDto, SrcReportFormFields, UpdateMemoryItemRequest,
};

impl DesktopState {
    // ---- Security Alert Emission (L1-L5 Anti-Honeypot Shield) ----

    pub fn emit_security_alert(&self, event: SecurityAlertEvent) {
        self.emit_app_event("handler://security-alert", &event);
    }

    // ---- Prompt Profile (Minimal Goldilocks default vs Guided for small models) ----

    pub fn get_prompt_profile(&self, workspace_path: &Path, run_id: Option<&str>) -> String {
        if let Some(rid) = run_id.map(str::trim).filter(|s| !s.is_empty()) {
            if let Some(p) = lock_or_recover(&self.session_prompt_profiles).get(rid).cloned() {
                return normalize_prompt_profile(&p);
            }
        }
        let ws_key = workspace_path.display().to_string();
        if let Some(p) = lock_or_recover(&self.session_prompt_profiles)
            .get(&ws_key)
            .cloned()
        {
            return normalize_prompt_profile(&p);
        }
        if let Ok(meta) = self.get_project_meta(workspace_path) {
            if let Some(ref p) = meta.prompt_profile {
                return normalize_prompt_profile(p);
            }
        }
        "minimal".to_string()
    }

    pub fn set_prompt_profile(
        &self,
        workspace_path: &Path,
        profile: &str,
        run_id: Option<&str>,
    ) -> anyhow::Result<String> {
        let norm = normalize_prompt_profile(profile);
        {
            let mut map = lock_or_recover(&self.session_prompt_profiles);
            if let Some(rid) = run_id.map(str::trim).filter(|s| !s.is_empty()) {
                map.insert(rid.to_string(), norm.clone());
            }
            if !workspace_path.as_os_str().is_empty() {
                map.insert(workspace_path.display().to_string(), norm.clone());
            }
        }
        if !workspace_path.as_os_str().is_empty() && workspace_path.exists() {
            if let Ok(mut meta) = self.get_project_meta(workspace_path) {
                meta.prompt_profile = Some(norm.clone());
                let _ = self.save_project_meta(workspace_path, meta);
            }
        }
        self.emit_app_event(
            "handler://prompt-profile-updated",
            &json!({
                "workspace_path": workspace_path.display().to_string(),
                "run_id": run_id,
                "prompt_profile": norm,
            }),
        );
        Ok(norm)
    }

    pub fn unmount_session_mcp(
        &self,
        run_id: &str,
        server_name: &str,
        workspace_path: Option<&Path>,
    ) -> Vec<String> {
        let target = server_name.trim().to_ascii_lowercase().replace('_', "-");
        let key = if run_id.trim().is_empty() {
            workspace_path
                .map(|p| format!("ws:{}", p.display()))
                .unwrap_or_else(|| "global".to_string())
        } else {
            run_id.trim().to_string()
        };
        let mut guard = lock_or_recover(&self.session_mounted_mcps);
        let list = guard.entry(key).or_default();
        list.retain(|s| s.trim().to_ascii_lowercase().replace('_', "-") != target);
        list.clone()
    }

    // ---- On-Demand Progressive MCP Mounting (/mcp <name>) ----

    pub fn mount_session_mcp(
        &self,
        run_id: &str,
        server_name: &str,
        workspace_path: Option<&Path>,
    ) -> anyhow::Result<SessionMcpMountResultDto> {
        let trimmed = server_name.trim();
        if trimmed.is_empty() {
            anyhow::bail!("MCP 服务名不能为空，例如 `/mcp kali-mcp` 或 `/mcp tscanplus-mcp`");
        }
        let key = if run_id.trim().is_empty() {
            workspace_path
                .map(|p| format!("ws:{}", p.display()))
                .unwrap_or_else(|| "global".to_string())
        } else {
            run_id.trim().to_string()
        };

        // Resolve canonical server id & known tools from MCP library or builtins
        let norm_low = trimmed.to_ascii_lowercase();
        let mut resolved_id = trimmed.to_string();
        let mut tools: Vec<String> = Vec::new();
        for srv in self.load_mcp_v2_servers() {
            if srv.id.eq_ignore_ascii_case(&norm_low)
                || srv.name.eq_ignore_ascii_case(&norm_low)
                || srv.id.replace('-', "_").eq_ignore_ascii_case(&norm_low.replace('-', "_"))
            {
                resolved_id = srv.id.clone();
                tools = srv.last_tools.clone();
                break;
            }
        }
        if tools.is_empty() {
            use handler_mcp::BuiltinMcpServer;
            match norm_low.replace('_', "-").as_str() {
                "kali-mcp" | "kali" => {
                    resolved_id = "kali-mcp".to_string();
                    tools = self
                        .kali_server
                        .list_tools()
                        .into_iter()
                        .map(|t| t.name)
                        .collect();
                }
                "cyberchef-mcp" | "cyberchef" => {
                    resolved_id = "cyberchef-mcp".to_string();
                    tools = self
                        .cyberchef_server
                        .list_tools()
                        .into_iter()
                        .map(|t| t.name)
                        .collect();
                }
                "cve" | "cve-mcp" => {
                    resolved_id = "cve".to_string();
                    tools = vec![
                        "cve_search_latest".to_string(),
                        "cve_lookup".to_string(),
                        "cve_enrich".to_string(),
                    ];
                }
                "osint" | "osint-mcp-server" => {
                    resolved_id = "osint-mcp-server".to_string();
                    tools = vec!["osint_recon".to_string()];
                }
                "aig" | "aig-mcp-scan" => {
                    resolved_id = "aig-mcp-scan".to_string();
                    tools = vec!["aig_audit".to_string()];
                }
                "semgrep" | "semgrep-mcp" => {
                    resolved_id = "semgrep-mcp".to_string();
                    tools = vec!["semgrep_scan".to_string()];
                }
                _ => {}
            }
        }

        let mounted_servers = {
            let mut map = lock_or_recover(&self.session_mounted_mcps);
            let list = map.entry(key).or_default();
            if !list.iter().any(|s| s.eq_ignore_ascii_case(&resolved_id)) {
                list.push(resolved_id.clone());
            }
            list.clone()
        };

        Ok(SessionMcpMountResultDto {
            server_name: resolved_id,
            tools,
            mounted_servers,
        })
    }

    pub fn list_mounted_session_mcps(&self, run_id: &str) -> Vec<String> {
        let key = run_id.trim();
        if key.is_empty() {
            return Vec::new();
        }
        lock_or_recover(&self.session_mounted_mcps)
            .get(key)
            .cloned()
            .unwrap_or_default()
    }

    // ---- Project Scoring Policy (PDF / Markdown -> policy.json) ----

    pub fn get_project_policy(&self, workspace_path: &Path) -> anyhow::Result<Option<ScoringPolicy>> {
        let ws = Workspace::open(workspace_path)?;
        let path = ws.policy_json_path();
        if !path.is_file() {
            return Ok(None);
        }
        let policy = ScoringPolicy::load_from_path(&path)?;
        Ok(Some(policy))
    }

    pub fn save_project_policy(
        &self,
        workspace_path: &Path,
        policy: ScoringPolicy,
    ) -> anyhow::Result<ScoringPolicy> {
        let ws = Workspace::open(workspace_path)?;
        let path = ws.policy_json_path();
        policy.save_to_path(&path)?;
        if let Ok(mut meta) = self.get_project_meta(workspace_path) {
            if meta.policy_file.as_deref().unwrap_or("").trim().is_empty() {
                meta.policy_file = Some("policy.json".to_string());
                let _ = self.save_project_meta(workspace_path, meta);
            }
        }
        self.emit_app_event(
            "handler://policy-updated",
            &json!({
                "workspace_path": ws.root().display().to_string(),
                "program_name": policy.program_name,
                "version": policy.version,
            }),
        );
        Ok(policy)
    }

    pub fn import_project_policy_pdf(
        &self,
        workspace_path: &Path,
        file_path: Option<&str>,
        file_name: Option<&str>,
        content_base64: Option<&str>,
    ) -> anyhow::Result<ImportPolicyResultDto> {
        let ws = Workspace::open(workspace_path)?;
        let uploads_dir = ws.uploads_dir();
        fs::create_dir_all(&uploads_dir)?;

        let mut warnings: Vec<String> = Vec::new();

        // 1. Resolve source document path (uploaded base64 -> explicit path -> auto-detect in uploads/)
        let source_abs: PathBuf = if let Some(b64) = content_base64.map(str::trim).filter(|s| !s.is_empty()) {
            let raw_bytes = B64_STANDARD.decode(b64)?;
            let name = file_name
                .and_then(|n| Path::new(n).file_name())
                .and_then(|n| n.to_str())
                .map(str::trim)
                .filter(|n| !n.is_empty())
                .unwrap_or("scoring_policy.pdf");
            let dest = uploads_dir.join(name);
            fs::write(&dest, &raw_bytes)?;
            dest
        } else if let Some(fp) = file_path.map(str::trim).filter(|s| !s.is_empty()) {
            let candidate = PathBuf::from(fp);
            if candidate.is_absolute() && candidate.is_file() {
                // Copy into uploads/ if outside workspace so project stays self-contained
                let name = candidate
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("scoring_policy.pdf");
                let dest = uploads_dir.join(name);
                if candidate != dest {
                    let _ = fs::copy(&candidate, &dest);
                }
                if dest.is_file() { dest } else { candidate }
            } else {
                let rel = ws.root().join(fp);
                if rel.is_file() {
                    rel
                } else {
                    let in_up = uploads_dir.join(fp);
                    if in_up.is_file() {
                        in_up
                    } else {
                        anyhow::bail!("找不到指定的评分标准文件: {fp}");
                    }
                }
            }
        } else {
            // Auto-detect latest PDF/Markdown policy document in uploads/
            detect_policy_file_in_uploads(&uploads_dir)
                .ok_or_else(|| anyhow::anyhow!("uploads/ 目录中未发现评分标准 PDF 或 Markdown 文件，请先上传或指定文件路径"))?
        };

        // 2. Extract UTF-8 text via doc_reader.rs (PDF/DOCX/etc.) or direct UTF-8 read
        let wsl_distro = {
            let cfg = lock_or_recover(&self.config);
            cfg.shell.wsl_distro.clone()
        };
        let extracted_text = if doc_reader::is_rich_document_path(&source_abs) {
            match doc_reader::try_extract_rich_document(&source_abs, &wsl_distro) {
                Some(doc) => {
                    if doc.format_label == "pdf-unextracted" {
                        warnings.push("未能从 PDF 中提取有效纯文本（可能是扫描件或缺少 pdftotext/pypdf），已生成默认模板供人工微调。".to_string());
                    }
                    doc.text
                }
                None => {
                    warnings.push("富文档文本解析器返回为空，请检查文件内容。".to_string());
                    String::new()
                }
            }
        } else {
            fs::read_to_string(&source_abs).unwrap_or_else(|_| {
                let raw = fs::read(&source_abs).unwrap_or_default();
                String::from_utf8_lossy(&raw).into_owned()
            })
        };

        let extracted_chars = extracted_text.chars().count();
        let mut policy = PolicyExtractor::extract_from_text(&extracted_text);
        if extracted_chars >= 200 && policy_needs_llm_refinement(&policy) {
            if let Some(refined) = self.try_refine_policy_with_llm_blocking(&extracted_text, &policy) {
                policy = merge_policy_with_llm_refinement(policy, refined);
            }
        }
        let rel_source = source_abs
            .strip_prefix(ws.root())
            .unwrap_or(&source_abs)
            .to_string_lossy()
            .replace('\\', "/");
        policy.source_file = Some(rel_source.clone());
        policy.updated_at = Some(chrono::Utc::now().to_rfc3339());
        let policy_path = ws.policy_json_path();
        policy.save_to_path(&policy_path)?;

        if let Ok(mut meta) = self.get_project_meta(workspace_path) {
            meta.policy_file = Some(rel_source.clone());
            let _ = self.save_project_meta(workspace_path, meta);
        }

        let redline_summary = policy.build_redline_summary(150);
        self.emit_app_event(
            "handler://policy-updated",
            &json!({
                "workspace_path": ws.root().display().to_string(),
                "program_name": policy.program_name,
                "version": policy.version,
                "source_path": rel_source,
            }),
        );

        Ok(ImportPolicyResultDto {
            policy,
            source_path: rel_source,
            extracted_chars,
            redline_summary,
            warnings,
        })
    }

    // ---- Asset Graph v0.6.8 Commands ----

    pub fn set_asset_manual_override(
        &self,
        workspace_path: &Path,
        asset_id: &str,
        manual_override: bool,
    ) -> anyhow::Result<AssetNodeRecord> {
        let ws = Workspace::open(workspace_path)?;
        let store = GraphStore::open(&ws.graph_db_path())?;
        let updated = store.set_asset_manual_override(asset_id, manual_override)?;
        self.refresh_asset_mirrors(&ws, &store);
        Ok(updated)
    }

    pub fn update_asset_business_tier(
        &self,
        workspace_path: &Path,
        asset_id: &str,
        business_tier: &str,
    ) -> anyhow::Result<AssetNodeRecord> {
        let ws = Workspace::open(workspace_path)?;
        let store = GraphStore::open(&ws.graph_db_path())?;
        let tier = BusinessTier::parse(business_tier)
            .ok_or_else(|| anyhow::anyhow!("无效的 SRC 业务等级: {business_tier}（需为 L0/L1/L2/L3）"))?;
        let updated = store.update_asset_business_tier(asset_id, Some(tier), true)?;
        self.refresh_asset_mirrors(&ws, &store);
        Ok(updated)
    }

    pub fn honeypot_action(
        &self,
        workspace_path: &Path,
        asset_id: &str,
        action: &str,
        run_id: Option<&str>,
    ) -> anyhow::Result<AssetNodeRecord> {
        let ws = Workspace::open(workspace_path)?;
        let store = GraphStore::open(&ws.graph_db_path())?;
        let pid = ws.config().project_slug.clone();
        let nodes = store.list_asset_nodes(&pid)?;
        let req_host = extract_host_from_asset(asset_id);
        let target_node = nodes
            .iter()
            .find(|n| {
                n.id == asset_id
                    || (!req_host.is_empty()
                        && (extract_host_from_asset(&n.display_name).eq_ignore_ascii_case(&req_host)
                            || n.canonical_key.to_ascii_lowercase().contains(&req_host.to_ascii_lowercase())))
            })
            .cloned();

        let user_action = match action.trim().to_ascii_lowercase().as_str() {
            "force_continue" | "continue" => HoneypotUserAction::ForceContinue,
            _ => HoneypotUserAction::ConfirmSkip,
        };

        // Always update TarpitHoneypotDetector state even if asset node hasn't been indexed yet
        let host_key = target_node
            .as_ref()
            .map(|n| extract_host_from_asset(&n.display_name))
            .filter(|h| !h.is_empty())
            .unwrap_or_else(|| {
                if !req_host.is_empty() {
                    req_host.clone()
                } else {
                    asset_id.trim().to_string()
                }
            });
        {
            let mut detectors = lock_or_recover(&self.honeypot_detectors);
            let det = detectors.entry(ws.root().display().to_string()).or_default();
            det.apply_user_decision(&host_key, user_action);
        }

        let updated = if let Some(ref node) = target_node {
            match user_action {
                HoneypotUserAction::ConfirmSkip => {
                    let _ = store.set_asset_suspected_honeypot(
                        &node.id,
                        true,
                        Some("人工确认疑似蜜罐，已跳过扫描"),
                    )?;
                    store.update_asset_node_manual(
                        &node.id,
                        None,
                        None,
                        Some(AssetTestStatus::SuspectedHoneypot),
                        true,
                    )?
                }
                HoneypotUserAction::ForceContinue => {
                    let _ = store.set_asset_suspected_honeypot(&node.id, false, None)?;
                    store.update_asset_node_manual(
                        &node.id,
                        None,
                        None,
                        Some(AssetTestStatus::InProgress),
                        false,
                    )?
                }
            }
        } else {
            let mut fallback = AssetNodeRecord::new(
                &pid,
                handler_core::AssetType::Site,
                format!("site|{host_key}"),
                &host_key,
            );
            fallback.suspected_honeypot = matches!(user_action, HoneypotUserAction::ConfirmSkip);
            fallback.test_status = if fallback.suspected_honeypot {
                AssetTestStatus::SuspectedHoneypot
            } else {
                AssetTestStatus::InProgress
            };
            fallback
        };

        self.refresh_asset_mirrors(&ws, &store);
        // Emit L3_RESOLVED (action_required=false) so any open alert banner for this host+run clears cleanly
        self.emit_security_alert(SecurityAlertEvent {
            id: format!("hp_act_{}", &uuid::Uuid::new_v4().simple().to_string()[..8]),
            run_id: run_id.unwrap_or("").to_string(),
            workspace_path: ws.root().display().to_string(),
            layer: "L3_RESOLVED".to_string(),
            severity: "info".to_string(),
            title: match user_action {
                HoneypotUserAction::ConfirmSkip => format!("已确认跳过疑似蜜罐节点: {}", updated.display_name),
                HoneypotUserAction::ForceContinue => format!("已解除蜜罐暂停并允许继续探测: {}", updated.display_name),
            },
            detail: format!("host={host_key}, action={action}"),
            target_host: Some(host_key),
            asset_id: target_node.map(|n| n.id),
            sha256: None,
            action_required: false,
            paused: matches!(user_action, HoneypotUserAction::ConfirmSkip),
            created_at: chrono::Utc::now().to_rfc3339(),
        });
        Ok(updated)
    }

    // ---- SRC Standard Vulnerability Report Generator (漏洞盒子 / BILISRC Form Aligned) ----

    pub fn generate_src_report(
        &self,
        workspace_path: &Path,
        asset_id: &str,
        anchor_id: Option<&str>,
    ) -> anyhow::Result<GeneratedSrcReportDto> {
        let ws = Workspace::open(workspace_path)?;
        let store = GraphStore::open(&ws.graph_db_path())?;
        let pid = ws.config().project_slug.clone();
        let nodes = store.list_asset_nodes(&pid)?;
        let anchors = store.list_asset_anchors(&pid, Some(asset_id))?;
        let traffic = store.list_traffic_evidence(Some(asset_id), 20)?;
        let policy = self.get_project_policy(workspace_path).ok().flatten();

        let asset = nodes
            .iter()
            .find(|n| n.id == asset_id)
            .ok_or_else(|| anyhow::anyhow!("未找到资产节点: {asset_id}"))?;

        let chosen_anchor: Option<&AssetAnchorRecord> = if let Some(aid) = anchor_id {
            anchors.iter().find(|a| a.id == aid)
        } else {
            anchors
                .iter()
                .max_by_key(|a| severity_rank(a.severity.map(|s| s.as_str()).unwrap_or("info")))
        };

        let program_name = policy
            .as_ref()
            .map(|p| p.program_name.clone())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| ws.config().effective_display_name().to_string());

        let vendor_short = derive_vendor_short(&program_name);
        let vuln_domain = derive_vuln_domain(asset, &nodes);
        let raw_vuln_name = chosen_anchor
            .and_then(|a| a.vuln_title.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("接口安全漏洞");

        let (cat_l1, cat_l2) = classify_src_vuln_category(raw_vuln_name);
        let feature_point = derive_feature_point(&asset.display_name);
        let vuln_title = if raw_vuln_name.contains('-') && raw_vuln_name.contains(&vendor_short) {
            raw_vuln_name.to_string()
        } else {
            format!("{vendor_short}-{feature_point}-{cat_l2}")
        };

        // Grade severity against ScoringPolicy if present
        let mut severity_str = chosen_anchor
            .and_then(|a| a.severity.map(|s| s.as_str().to_string()))
            .unwrap_or_else(|| "medium".to_string());
        let mut policy_clause_basis = chosen_anchor
            .and_then(|a| a.policy_clause_matched.clone())
            .unwrap_or_default();

        if let Some(ref pol) = policy {
            let grade = pol.match_finding_severity(raw_vuln_name, &asset.display_name, asset.business_tier);
            if policy_clause_basis.trim().is_empty() && !grade.matched_clause.trim().is_empty() {
                policy_clause_basis = format!(
                    "依据 {} v{} ({})：{}",
                    pol.program_name,
                    pol.version,
                    grade.severity.label_zh(),
                    grade.matched_clause
                );
            }
            if chosen_anchor.and_then(|a| a.severity).is_none() {
                severity_str = grade.severity.as_str().to_string();
            }
        }
        if policy_clause_basis.trim().is_empty() {
            let tier_label = asset
                .business_tier
                .map(|t| t.label_zh())
                .unwrap_or("一般业务");
            policy_clause_basis = format!("业务等级：{tier_label}；由 JEV 确定性证据链定级为 {severity_str}");
        }

        // Build clean summary (STRICT ZERO URL / ZERO PAYLOAD rule per Design Doc §3.2)
        let tier_desc = asset
            .business_tier
            .map(|t| format!("{}（{}）", t.as_str(), t.label_zh()))
            .unwrap_or_else(|| "业务系统".to_string());
        let candidate_summary = format!(
            "{vendor_short} {tier_desc}「{feature_point}」功能存在{cat_l2}风险。由于服务端未对请求主体权限与输入边界实施充分校验，攻击者在满足前提条件下可触发非预期访问或业务数据泄露，对平台数据安全与业务合规造成实质影响。"
        );
        let (clean_summary, validation_passed, validation_warnings) =
            enforce_clean_src_summary(&candidate_summary);

        // Build numbered 1/2/3 reproduction steps with nav path, HTTP req/resp & SHA-256
        let mut repro_lines: Vec<String> = Vec::new();
        if let Some(anchor) = chosen_anchor {
            if !anchor.repro_steps.is_empty() {
                for step in &anchor.repro_steps {
                    repro_lines.push(format!("### {}. {}", step.step_number, step.title));
                    if let Some(ref nav) = step.navigation_path {
                        if !nav.trim().is_empty() {
                            repro_lines.push(format!("- **功能导航路径**：`{}`", nav.trim()));
                        }
                    }
                    repro_lines.push(format!("- **操作说明**：{}", step.detail));
                    if let Some(ref req_raw) = step.http_request {
                        repro_lines.push(format!("\n```http\n{}\n```\n", redact_http_package(req_raw)));
                    }
                    if let Some(ref resp_raw) = step.http_response {
                        repro_lines.push(format!("\n```http\n{}\n```\n", redact_http_package(resp_raw)));
                    }
                    if let Some(ref sha) = step.evidence_sha256 {
                        repro_lines.push(format!("- **证据 SHA-256**：`{sha}`"));
                    }
                }
            }
        }
        if repro_lines.is_empty() {
            repro_lines.push(format!(
                "1. **进入目标业务功能**：打开目标站点 `{vuln_domain}`，通过功能导航路径进入 `{feature_point}` 模块（资产标识：`{}`）。",
                asset.display_name
            ));
            repro_lines.push(format!(
                "2. **构造验证请求（Proof-of-Existence）**：在授权范围内对 `{feature_point}` 触发验证请求，保持零破坏与最小读取原则（越权验证不超过 5 条记录）。"
            ));
            if let Some(t) = traffic.first() {
                let req_raw = fs::read_to_string(ws.root().join(&t.req_path)).unwrap_or_default();
                let resp_raw = fs::read_to_string(ws.root().join(&t.resp_path)).unwrap_or_default();
                repro_lines.push(format!(
                    "3. **观察响应与证据校验**：服务端返回 HTTP {}（证据 SHA-256：`{}`）。",
                    t.status_code.unwrap_or(200),
                    t.sha256
                ));
                if !req_raw.trim().is_empty() {
                    repro_lines.push(format!(
                        "\n**脱敏 HTTP 请求包**：\n```http\n{}\n```",
                        redact_http_package(&req_raw)
                    ));
                }
                if !resp_raw.trim().is_empty() {
                    repro_lines.push(format!(
                        "\n**脱敏 HTTP 响应包**：\n```http\n{}\n```",
                        redact_http_package(&resp_raw)
                    ));
                }
            } else {
                let sha_note = chosen_anchor
                    .and_then(|a| a.evidence_sha256.as_deref())
                    .unwrap_or("待补充");
                repro_lines.push(format!(
                    "3. **确认漏洞成立**：观察返回结果与正常基线的确定性差分（JEV 证据 SHA-256：`{sha_note}`）。"
                ));
            }
        }
        let repro_steps_markdown = repro_lines.join("\n");
        let remediation = build_src_remediation(&cat_l2);

        let fields = SrcReportFormFields {
            program_name: program_name.clone(),
            vuln_title: vuln_title.clone(),
            vuln_domain: vuln_domain.clone(),
            vuln_category_l1: cat_l1.to_string(),
            vuln_category_l2: cat_l2.to_string(),
            severity: severity_str.clone(),
            policy_clause_basis: policy_clause_basis.clone(),
            summary: clean_summary.clone(),
            repro_steps_markdown: repro_steps_markdown.clone(),
            remediation: remediation.clone(),
        };

        let markdown = format!(
            "# {vuln_title}\n\n\
             ## 一、表单核心字段（对齐漏洞盒子 / BILISRC）\n\
             - **项目名称**：{program_name}\n\
             - **漏洞标题**：{vuln_title}\n\
             - **漏洞域名**：{vuln_domain}\n\
             - **漏洞类型**：{cat_l1} / {cat_l2}\n\
             - **漏洞等级**：{severity_str}\n\
             - **评级条款依据**：{policy_clause_basis}\n\n\
             ## 二、漏洞简述（已通过零 URL/Payload 校验）\n\
             {clean_summary}\n\n\
             ## 三、复现步骤与脱敏流量证据\n\
             {repro_steps_markdown}\n\n\
             ## 四、修复建议与参考代码\n\
             {remediation}\n"
        );

        let reports_dir = ws.reports_dir();
        fs::create_dir_all(&reports_dir)?;
        let safe_slug: String = asset_id
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .take(24)
            .collect();
        let ts = chrono::Utc::now().format("%Y%m%d_%H%M%S");
        let file_name = format!("src_report_{safe_slug}_{ts}.md");
        let report_abs = reports_dir.join(&file_name);
        fs::write(&report_abs, &markdown)?;
        let report_rel = format!("reports/{file_name}");

        Ok(GeneratedSrcReportDto {
            report_path: report_rel,
            fields,
            markdown,
            summary_validation_passed: validation_passed,
            summary_validation_warnings: validation_warnings,
        })
    }

    // ---- Project Layout Migration (v0.6.7 -> v0.6.8 Minimal Directory) ----

    pub fn get_project_layout_status(
        &self,
        workspace_path: &Path,
    ) -> anyhow::Result<ProjectLayoutStatusDto> {
        let ws = Workspace::open(workspace_path)?;
        let is_v068 = ws.layout() == handler_core::WorkspaceLayout::MinimalV068;
        let has_leftovers = ws.has_legacy_root_entries();
        let ctf_has_src_dirs = ws.config().project_mode == handler_core::ProjectMode::Ctf
            && (!ws.root().join("challenges").is_dir()
                || ws.root().join("assets").is_dir()
                || ws.root().join("reports").is_dir()
                || ws.root().join("runs").is_dir()
                || fs::read_dir(ws.root())
                    .map(|rd| {
                        rd.flatten().any(|e| {
                            e.path().is_dir()
                                && e.file_name().to_string_lossy().starts_with("run_")
                        })
                    })
                    .unwrap_or(false));
        let clean_v070 = is_v068 && !has_leftovers && !ctf_has_src_dirs;
        Ok(ProjectLayoutStatusDto {
            workspace_path: ws.root().display().to_string(),
            layout_version: if clean_v070 { "v0.9.0" } else { "v0.6.7" }.to_string(),
            is_legacy: !clean_v070,
            has_hidden_handler_dir: ws.handler_dir().is_dir(),
            has_policy_json: ws.policy_json_path().is_file(),
        })
    }

    pub fn migrate_project_to_v068(
        &self,
        workspace_path: &Path,
    ) -> anyhow::Result<ProjectLayoutMigrationResultDto> {
        let is_ctf = Workspace::open(workspace_path)
            .map(|w| w.config().project_mode == handler_core::ProjectMode::Ctf)
            .unwrap_or(false);
        // Fast native WSL ext4 migration path for `\\wsl.localhost\<distro>\...` workspaces so
        // workspaces containing tens of thousands of artifact files migrate in <50ms instead of
        // walking the Windows <-> WSL 9P UNC mount one file at a time.
        if let Some(wsl_report) = try_fast_wsl_migrate_v068(workspace_path, is_ctf) {
            if let Ok(mut meta) = self.get_project_meta(workspace_path) {
                meta.layout_version = Some("v0.9.0".to_string());
                let _ = self.save_project_meta(workspace_path, meta);
            }
            return Ok(wsl_report);
        }

        let mut ws = Workspace::open(workspace_path)?;
        let report = ws.migrate_to_v068_layout()?;
        if let Ok(mut meta) = self.get_project_meta(workspace_path) {
            meta.layout_version = Some("v0.9.0".to_string());
            let _ = self.save_project_meta(workspace_path, meta);
        }
        let already_v068 = !report.migrated
            && report.layout == handler_core::WorkspaceLayout::MinimalV068;
        Ok(ProjectLayoutMigrationResultDto {
            workspace_path: ws.root().display().to_string(),
            migrated: report.migrated,
            already_v068,
            moved_entries: report.moved_entries,
            warnings: report.skipped_entries,
            layout_version: "v0.9.0".to_string(),
        })
    }

    // ---- Memory CRUD (v0.6.8 Modal Edit) ----

    pub fn update_memory_item(
        &self,
        req: UpdateMemoryItemRequest,
    ) -> anyhow::Result<handler_brain::SharedMemoryRecord> {
        let kind = handler_brain::MemoryKind::parse(&req.kind)
            .ok_or_else(|| anyhow::anyhow!("不支持的记忆类型: {}", req.kind))?;
        let scope = req
            .scope
            .as_deref()
            .and_then(handler_brain::MemoryScope::parse);
        let update_req = handler_brain::SharedMemoryUpdateRequest {
            slug: req.slug.clone(),
            title: req.title.trim().to_string(),
            kind,
            description: req.description.trim().to_string(),
            content: req.content,
            pinned: req.pinned,
            project_id: req.project_id.clone(),
            scope,
        };
        let saved = self.shared_memory.update_item(update_req)?;
        self.emit_app_event(
            "handler://memory-updated",
            &json!({
                "project_id": saved.project_id,
                "slug": saved.slug,
                "kind": saved.kind.as_str(),
                "scope": saved.scope.as_str(),
            }),
        );
        Ok(saved)
    }

    // ---- Unified `/` Slash Command Executor ----

    #[allow(clippy::too_many_arguments)]
    pub async fn execute_slash_command(
        &self,
        workspace_path: &Path,
        run_id: Option<&str>,
        raw_command: &str,
        target: Option<&str>,
        goal: Option<&str>,
        model_label: Option<&str>,
        group_name: Option<&str>,
    ) -> anyhow::Result<SlashCommandResultDto> {
        let trimmed = raw_command.trim();
        let (cmd_token, rest) = match trimmed.split_once(char::is_whitespace) {
            Some((c, r)) => (c.trim().to_ascii_lowercase(), r.trim().to_string()),
            None => (trimmed.to_ascii_lowercase(), String::new()),
        };

        match cmd_token.as_str() {
            "/goal" => {
                let goal_text = if !rest.is_empty() {
                    rest
                } else {
                    goal.unwrap_or("").trim().to_string()
                };
                if !workspace_path.as_os_str().is_empty() && workspace_path.exists() {
                    if let Ok(mut meta) = self.get_project_meta(workspace_path) {
                        if !goal_text.is_empty() {
                            meta.goal_prompt = goal_text.clone();
                        }
                        if let Some(t) = target.map(str::trim).filter(|s| !s.is_empty()) {
                            if meta.goal_url.trim().is_empty() {
                                meta.goal_url = t.to_string();
                            }
                        }
                        let _ = self.save_project_meta(workspace_path, meta);
                    }
                }
                Ok(SlashCommandResultDto {
                    command: trimmed.to_string(),
                    action_kind: "goal".to_string(),
                    handled: true,
                    message: if goal_text.is_empty() {
                        "已开启 Goal 自主推进模式，请在靶标栏补充终极研究目标。".to_string()
                    } else {
                        format!("已同步靶标栏并激活 Goal 自主推进模式：{goal_text}")
                    },
                    prompt_profile: None,
                    goal_auto_active: Some(true),
                    synced_goal_text: Some(goal_text),
                    mounted_mcp_server: None,
                    mounted_mcp_tools: Vec::new(),
                    btw_answer: None,
                    report: None,
                    writeup: None,
                })
            }
            "/compact" => {
                let rid = run_id
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| anyhow::anyhow!("当前没有活跃会话可供压缩"))?;
                let res = self.compact_run_context(workspace_path, rid, 131_072)?;
                Ok(SlashCommandResultDto {
                    command: trimmed.to_string(),
                    action_kind: "compact".to_string(),
                    handled: true,
                    message: format!(
                        "上下文无损压缩完成：{} -> {} tokens（保留 {} 条核心证据与能力）",
                        res.anchor.before_tokens,
                        res.anchor.after_tokens,
                        res.anchor.preserved_confirmed_ids.len() + res.anchor.preserved_capability_ids.len()
                    ),
                    prompt_profile: None,
                    goal_auto_active: None,
                    synced_goal_text: None,
                    mounted_mcp_server: None,
                    mounted_mcp_tools: Vec::new(),
                    btw_answer: None,
                    report: None,
                    writeup: None,
                })
            }
            "/find-skill" => {
                let q = rest.trim().to_ascii_lowercase();
                let dirs = self.collect_skill_dirs();
                let mut lines = Vec::new();
                if let Ok(reg) = handler_core::SkillRegistry::scan_dirs_deduped(&dirs) {
                    for e in reg.list() {
                        if q.is_empty()
                            || e.meta.name.to_ascii_lowercase().contains(&q)
                            || e.meta.summary.to_ascii_lowercase().contains(&q)
                        {
                            lines.push(format!("- `/{}` — {}", e.meta.name, e.meta.summary));
                        }
                    }
                }
                let msg = if lines.is_empty() {
                    format!("未找到匹配 `{}` 的已安装技能。", rest.trim())
                } else {
                    format!(
                        "共匹配到 {} 个真实技能（输入 `/<slug>` 或点击卡片上的「使用」按需挂载）：\n{}",
                        lines.len(),
                        lines.into_iter().take(24).collect::<Vec<_>>().join("\n")
                    )
                };
                Ok(SlashCommandResultDto {
                    command: trimmed.to_string(),
                    action_kind: "find_skill".to_string(),
                    handled: true,
                    message: msg,
                    prompt_profile: None,
                    goal_auto_active: None,
                    synced_goal_text: None,
                    mounted_mcp_server: None,
                    mounted_mcp_tools: Vec::new(),
                    btw_answer: None,
                    report: None,
                    writeup: None,
                })
            }
            "/context" => {
                let assembled = handler_prompt::build_effective_system_prompt(
                    &handler_prompt::EffectivePromptRequest::default(),
                );
                let snap = assembled.audit_snapshot();
                let mut lines = vec![format!(
                    "Prompt Runtime (Claude 6-Layer) | static_sha256=`{}` | static={} tok | dynamic={} tok | cache_break={}",
                    &snap.static_prefix_sha256[..snap.static_prefix_sha256.len().min(12)],
                    snap.static_estimated_tokens,
                    snap.dynamic_estimated_tokens,
                    snap.cache_break_detected
                )];
                for s in &snap.sections {
                    lines.push(format!(
                        "- `{}` [{}] {} B (~{} tok)",
                        s.name, s.cache_policy, s.bytes, s.estimated_tokens
                    ));
                }
                Ok(SlashCommandResultDto {
                    command: trimmed.to_string(),
                    action_kind: "context".to_string(),
                    handled: true,
                    message: lines.join("\n"),
                    prompt_profile: None,
                    goal_auto_active: None,
                    synced_goal_text: None,
                    mounted_mcp_server: None,
                    mounted_mcp_tools: Vec::new(),
                    btw_answer: None,
                    report: None,
                    writeup: None,
                })
            }
            "/plan" => Ok(SlashCommandResultDto {
                command: trimmed.to_string(),
                action_kind: "plan".to_string(),
                handled: true,
                message: "已进入 Plan 先行规划模式：下一次提交将先输出分步攻防计划供确认。".to_string(),
                prompt_profile: None,
                goal_auto_active: None,
                synced_goal_text: None,
                mounted_mcp_server: None,
                mounted_mcp_tools: Vec::new(),
                btw_answer: None,
                report: None,
                writeup: None,
            }),
            "/teamwork" => Ok(SlashCommandResultDto {
                command: trimmed.to_string(),
                action_kind: "teamwork".to_string(),
                handled: true,
                message: "已切换至多智能体协同军团模式（Swarm / Cluster），将按攻击面并行分工推进。".to_string(),
                prompt_profile: None,
                goal_auto_active: None,
                synced_goal_text: None,
                mounted_mcp_server: None,
                mounted_mcp_tools: Vec::new(),
                btw_answer: None,
                report: None,
                writeup: None,
            }),
            "/mcp" => {
                if rest.is_empty() {
                    let enabled: Vec<String> = self
                        .load_mcp_v2_servers()
                        .into_iter()
                        .filter(|s| s.enabled)
                        .map(|s| s.id)
                        .collect();
                    return Ok(SlashCommandResultDto {
                        command: trimmed.to_string(),
                        action_kind: "mcp".to_string(),
                        handled: true,
                        message: format!(
                            "用法：`/mcp <服务名>` 按需挂载工具 Schema。当前可用 MCP：[{}]",
                            enabled.join(", ")
                        ),
                        prompt_profile: None,
                        goal_auto_active: None,
                        synced_goal_text: None,
                        mounted_mcp_server: None,
                        mounted_mcp_tools: enabled,
                        btw_answer: None,
                        report: None,
                        writeup: None,
                    });
                }
                let res = self.mount_session_mcp(
                    run_id.unwrap_or(""),
                    &rest,
                    if workspace_path.as_os_str().is_empty() {
                        None
                    } else {
                        Some(workspace_path)
                    },
                )?;
                Ok(SlashCommandResultDto {
                    command: trimmed.to_string(),
                    action_kind: "mcp".to_string(),
                    handled: true,
                    message: format!(
                        "已按需挂载 MCP `{}`（{} 个工具 Schema 已就绪，当前会话已挂载：{}）",
                        res.server_name,
                        res.tools.len(),
                        res.mounted_servers.join(", ")
                    ),
                    prompt_profile: None,
                    goal_auto_active: None,
                    synced_goal_text: None,
                    mounted_mcp_server: Some(res.server_name),
                    mounted_mcp_tools: res.tools,
                    btw_answer: None,
                    report: None,
                    writeup: None,
                })
            }
            "/btw" => {
                let question = rest.trim();
                if question.is_empty() {
                    return Ok(SlashCommandResultDto {
                        command: trimmed.to_string(),
                        action_kind: "btw".to_string(),
                        handled: true,
                        message: "用法：`/btw <问题>` 进行旁路速问（不中断且不污染主任务上下文）。".to_string(),
                        prompt_profile: None,
                        goal_auto_active: None,
                        synced_goal_text: None,
                        mounted_mcp_server: None,
                        mounted_mcp_tools: Vec::new(),
                        btw_answer: None,
                        report: None,
                        writeup: None,
                    });
                }
                let answer = self
                    .run_side_channel_btw(workspace_path, question, model_label, group_name)
                    .await?;
                Ok(SlashCommandResultDto {
                    command: trimmed.to_string(),
                    action_kind: "btw".to_string(),
                    handled: true,
                    message: "旁路问答完成（未写入主会话上下文）。".to_string(),
                    prompt_profile: None,
                    goal_auto_active: None,
                    synced_goal_text: None,
                    mounted_mcp_server: None,
                    mounted_mcp_tools: Vec::new(),
                    btw_answer: Some(answer),
                    report: None,
                    writeup: None,
                })
            }
            "/report" => {
                let ws = Workspace::open(workspace_path)?;
                if ws.config().project_mode == ProjectMode::Ctf {
                    let rid = run_id
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .ok_or_else(|| anyhow::anyhow!("CTF Writeup 导出需要选中的会话 run_id"))?;
                    let wp = self.export_run_writeup(workspace_path, rid)?;
                    Ok(SlashCommandResultDto {
                        command: trimmed.to_string(),
                        action_kind: "report".to_string(),
                        handled: true,
                        message: format!("已生成 CTF Writeup：{}", wp.writeup_path),
                        prompt_profile: None,
                        goal_auto_active: None,
                        synced_goal_text: None,
                        mounted_mcp_server: None,
                        mounted_mcp_tools: Vec::new(),
                        btw_answer: None,
                        report: None,
                        writeup: Some(wp),
                    })
                } else {
                    // Pick specified asset_id or highest-severity confirmed asset
                    let store = GraphStore::open(&ws.graph_db_path())?;
                    let pid = ws.config().project_slug.clone();
                    let chosen_asset_id = if !rest.is_empty() {
                        rest.clone()
                    } else {
                        let anchors = store.list_asset_anchors(&pid, None)?;
                        anchors
                            .iter()
                            .max_by_key(|a| {
                                severity_rank(a.severity.map(|s| s.as_str()).unwrap_or("info"))
                            })
                            .map(|a| a.asset_id.clone())
                            .or_else(|| {
                                store
                                    .list_asset_nodes(&pid)
                                    .ok()
                                    .and_then(|ns| ns.into_iter().next().map(|n| n.id))
                            })
                            .ok_or_else(|| {
                                anyhow::anyhow!("当前项目暂无可生成报告的资产节点，请先在资产图中添加或发现资产")
                            })?
                    };
                    let rep = self.generate_src_report(workspace_path, &chosen_asset_id, None)?;
                    Ok(SlashCommandResultDto {
                        command: trimmed.to_string(),
                        action_kind: "report".to_string(),
                        handled: true,
                        message: format!(
                            "已生成 SRC 标准漏洞报告：{}（简述合规校验：{}）",
                            rep.report_path,
                            if rep.summary_validation_passed { "通过" } else { "含警告" }
                        ),
                        prompt_profile: None,
                        goal_auto_active: None,
                        synced_goal_text: None,
                        mounted_mcp_server: None,
                        mounted_mcp_tools: Vec::new(),
                        btw_answer: None,
                        report: Some(rep),
                        writeup: None,
                    })
                }
            }
            _ => Ok(SlashCommandResultDto {
                command: trimmed.to_string(),
                action_kind: "skill".to_string(),
                handled: false,
                message: "将作为技能包或普通指令提交至主会话。".to_string(),
                prompt_profile: None,
                goal_auto_active: None,
                synced_goal_text: None,
                mounted_mcp_server: None,
                mounted_mcp_tools: Vec::new(),
                btw_answer: None,
                report: None,
                writeup: None,
            }),
        }
    }

    async fn run_side_channel_btw(
        &self,
        workspace_path: &Path,
        question: &str,
        model_label: Option<&str>,
        group_name: Option<&str>,
    ) -> anyhow::Result<String> {
        let cfg = lock_or_recover(&self.config).clone();
        let req = crate::state::LaunchTaskRequest {
            workspace_path: workspace_path.display().to_string(),
            group_name: group_name.unwrap_or("offline_solo").to_string(),
            tier: "tier1".to_string(),
            model_label: model_label.map(ToString::to_string),
            ..Default::default()
        };
        let target = crate::agent::resolve_llm_target(
            self,
            &cfg,
            &req,
            handler_core::ReasoningEffort::Medium,
        )
        .map_err(|e| anyhow::anyhow!(e))?;
        let url = format!("{}/chat/completions", target.base_url.trim_end_matches('/'));
        let payload = json!({
            "model": target.model,
            "stream": false,
            "max_tokens": 1024,
            "messages": [
                {
                    "role": "system",
                    "content": "You are Handler's side-channel quick advisor (/btw). Answer concisely, accurately, and directly in the user's language without calling tools or modifying the active task."
                },
                {
                    "role": "user",
                    "content": question
                }
            ]
        });
        let mut builder = self.shared_http.post(&url).json(&payload);
        if !target.api_key.trim().is_empty() && target.api_key != "local-no-key" {
            builder = builder.bearer_auth(target.api_key.trim());
        }
        let resp = tokio::time::timeout(std::time::Duration::from_secs(30), builder.send())
            .await
            .map_err(|_| anyhow::anyhow!("旁路问答超时（30s）"))??;
        let body: serde_json::Value = resp.json().await?;
        let text = body
            .pointer("/choices/0/message/content")
            .and_then(|v| v.as_str())
            .unwrap_or("（模型未返回内容）")
            .trim()
            .to_string();
        Ok(text)
    }
}

pub fn normalize_prompt_profile(raw: &str) -> String {
    if raw.trim().eq_ignore_ascii_case("guided") || raw.trim().eq_ignore_ascii_case("small") {
        "guided".to_string()
    } else {
        "minimal".to_string()
    }
}

fn detect_policy_file_in_uploads(uploads_dir: &Path) -> Option<PathBuf> {
    let entries = fs::read_dir(uploads_dir).ok()?;
    let mut candidates: Vec<(i32, std::time::SystemTime, PathBuf)> = Vec::new();
    for ent in entries.flatten() {
        let p = ent.path();
        if !p.is_file() {
            continue;
        }
        let ext = p
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        if !matches!(ext.as_str(), "pdf" | "md" | "txt" | "docx") {
            continue;
        }
        let name_low = p
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let mut score = 0;
        for kw in ["src", "评分", "标准", "policy", "rubric", "scope", "红线", "规则", "奖励"] {
            if name_low.contains(kw) {
                score += 10;
            }
        }
        if ext == "pdf" {
            score += 3;
        }
        let mtime = ent
            .metadata()
            .and_then(|m| m.modified())
            .unwrap_or(std::time::UNIX_EPOCH);
        candidates.push((score, mtime, p));
    }
    candidates.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
    candidates.into_iter().next().map(|(_, _, p)| p)
}

fn severity_rank(sev: &str) -> u8 {
    match sev.trim().to_ascii_lowercase().as_str() {
        "critical" => 5,
        "high" => 4,
        "medium" => 3,
        "low" => 2,
        "info" => 1,
        _ => 0,
    }
}

fn derive_vendor_short(program_name: &str) -> String {
    let trimmed = program_name.trim();
    if trimmed.contains("哔哩哔哩") || trimmed.to_ascii_uppercase().contains("BILISRC") {
        return "哔哩哔哩".to_string();
    }
    if let Some((head, _)) = trimmed.split_once('(') {
        let clean = head
            .replace("安全应急响应中心", "")
            .replace("SRC", "")
            .trim()
            .to_string();
        if !clean.is_empty() {
            return clean;
        }
    }
    let clean = trimmed
        .replace("安全应急响应中心", "")
        .trim()
        .to_string();
    if clean.is_empty() {
        "目标厂商".to_string()
    } else {
        clean.chars().take(16).collect()
    }
}

fn derive_vuln_domain(asset: &AssetNodeRecord, all_nodes: &[AssetNodeRecord]) -> String {
    let mut cur = Some(asset);
    while let Some(node) = cur {
        let h = extract_host_from_asset(&node.display_name);
        if h.contains('.') && !h.starts_with('/') {
            return h;
        }
        cur = node
            .parent_id
            .as_deref()
            .and_then(|pid| all_nodes.iter().find(|n| n.id == pid));
    }
    extract_host_from_asset(&asset.display_name)
}

pub fn extract_host_from_asset(raw: &str) -> String {
    let s = raw.trim();
    let without_scheme = s
        .strip_prefix("https://")
        .or_else(|| s.strip_prefix("http://"))
        .unwrap_or(s);
    let host_port = without_scheme
        .split('/')
        .next()
        .unwrap_or(without_scheme)
        .split('?')
        .next()
        .unwrap_or(without_scheme);
    host_port
        .split(':')
        .next()
        .unwrap_or(host_port)
        .trim()
        .to_ascii_lowercase()
}

fn derive_feature_point(display_name: &str) -> String {
    let cleaned = display_name
        .trim()
        .strip_prefix("https://")
        .or_else(|| display_name.trim().strip_prefix("http://"))
        .unwrap_or(display_name.trim());
    if let Some((_, path)) = cleaned.split_once('/') {
        let segs: Vec<&str> = path
            .split('?')
            .next()
            .unwrap_or(path)
            .split('/')
            .filter(|s| !s.is_empty() && !s.chars().all(|c| c.is_ascii_digit()))
            .take(3)
            .collect();
        if !segs.is_empty() {
            return format!("{}接口", segs.join("·"));
        }
    }
    "业务功能接口".to_string()
}

fn classify_src_vuln_category(title: &str) -> (&'static str, &'static str) {
    let low = title.to_ascii_lowercase();
    if low.contains("rce") || low.contains("命令执行") || low.contains("代码执行") {
        ("Web漏洞", "远程代码执行")
    } else if low.contains("sqli") || low.contains("sql") || low.contains("注入") {
        ("Web漏洞", "SQL注入")
    } else if low.contains("idor") || low.contains("越权") || low.contains("鉴权") {
        ("Web漏洞", "越权访问")
    } else if low.contains("ssrf") {
        ("Web漏洞", "SSRF")
    } else if low.contains("xxe") {
        ("Web漏洞", "XXE")
    } else if low.contains("xss") {
        ("Web漏洞", "XSS")
    } else if low.contains("upload") || low.contains("上传") {
        ("Web漏洞", "上传漏洞")
    } else if low.contains("lfi") || low.contains("文件包含") {
        ("Web漏洞", "文件包含")
    } else if low.contains("文件读") || low.contains("任意文件") || low.contains("traversal") {
        ("Web漏洞", "任意文件操作")
    } else if low.contains("redirect") || low.contains("跳转") {
        ("Web漏洞", "URL重定向")
    } else if low.contains("apk") || low.contains("android") || low.contains("ios") {
        ("移动客户端漏洞", "客户端安全缺陷")
    } else {
        ("Web漏洞", "逻辑漏洞")
    }
}

fn enforce_clean_src_summary(raw: &str) -> (String, bool, Vec<String>) {
    let check = validate_src_report_summary(raw);
    if check.valid {
        return (raw.to_string(), true, Vec::new());
    }
    // Strip any accidental URL or payload fragments and re-validate deterministically
    let mut scrubbed = raw.to_string();
    if let Ok(re_url) = Regex::new(r"https?://[^\s\)\]\x22']+") {
        scrubbed = re_url.replace_all(&scrubbed, "[目标接口]").into_owned();
    }
    if let Ok(re_path) = Regex::new(r"/(?:api|admin|v\d+)/[A-Za-z0-9_./?&=%-]+") {
        scrubbed = re_path.replace_all(&scrubbed, "[业务接口]").into_owned();
    }
    let recheck = validate_src_report_summary(&scrubbed);
    let warnings: Vec<String> = recheck
        .violations
        .iter()
        .map(|v| format!("{} ({}): {}", v.kind, v.reason, v.excerpt))
        .collect();
    (scrubbed, recheck.valid, warnings)
}

fn redact_http_package(raw: &str) -> String {
    let mut out = raw.to_string();
    if let Ok(re) = Regex::new(r"(?im)^(Cookie|Authorization|X-Api-Key|Token):\s*(.+)$") {
        out = re
            .replace_all(&out, "$1: [REDACTED_FOR_SRC_REPORT]")
            .into_owned();
    }
    out
}

fn build_src_remediation(cat_l2: &str) -> String {
    match cat_l2 {
        "SQL注入" => "**根因定位**：用户输入直接拼接进入 SQL 语句，缺少参数化绑定。\n\n```java\n// 推荐使用预编译参数绑定\nPreparedStatement ps = conn.prepareStatement(\"SELECT id, name FROM items WHERE id = ?\");\nps.setLong(1, itemId);\n```".to_string(),
        "越权访问" => "**根因定位**：服务端仅校验登录态或前端传参，未校验目标资源的归属关系（owner_id == session.uid）。\n\n```python\n# 服务端强制校验资源归属\nrecord = db.get_record(req.record_id)\nif record is None or record.owner_id != current_user.id:\n    raise HTTPException(status_code=403, detail=\"Forbidden\")\n```".to_string(),
        "SSRF" => "**根因定位**：服务端直接发起用户可控目标地址的网络请求，缺少协议与目标 IP 白名单校验。\n\n```python\n# 校验协议白名单并禁止解析到内网/回环/元数据网段\nvalidate_scheme_http_https(url)\nresolved_ip = resolve_and_reject_private_or_link_local(url)\n```".to_string(),
        "XSS" => "**根因定位**：不可信输入未经过上下文敏感编码即输出至 HTML/DOM。\n\n```ts\n// 输出前执行 HTML 实体转义并配置严格 CSP\nelement.textContent = untrustedInput;\n```".to_string(),
        "远程代码执行" => "**根因定位**：不可信参数流入命令执行或动态表达式求值入口。\n\n```python\n# 禁止 shell=True，改用参数数组与严格白名单校验\nsubprocess.run([\"/usr/bin/safe_tool\", validated_arg], shell=False, check=True)\n```".to_string(),
        _ => "**根因定位**：目标业务接口缺少严格的服务端权限校验与输入白名单约束。\n\n**修复建议**：\n1. 在服务端入口统一实施认证鉴权与资源归属校验，不信任客户端提交的身份或状态字段；\n2. 对外部输入实施严格的类型、范围与白名单校验，并在异常响应中避免暴露内部堆栈或敏感信息。".to_string(),
    }
}

impl DesktopState {
    fn try_refine_policy_with_llm_blocking(
        &self,
        extracted_text: &str,
        baseline: &ScoringPolicy,
    ) -> Option<ScoringPolicy> {
        if self.gateway.is_egress_blocked() {
            return None;
        }
        let handle = tokio::runtime::Handle::try_current().ok()?;
        let cfg = lock_or_recover(&self.config).clone();
        let req = crate::state::LaunchTaskRequest {
            group_name: "legion".to_string(),
            tier: "tier1".to_string(),
            ..Default::default()
        };
        let target = crate::agent::resolve_llm_target(
            self,
            &cfg,
            &req,
            handler_core::ReasoningEffort::Low,
        )
        .or_else(|_| {
            let fallback_req = crate::state::LaunchTaskRequest {
                group_name: "local".to_string(),
                tier: "tier1".to_string(),
                ..Default::default()
            };
            crate::agent::resolve_llm_target(
                self,
                &cfg,
                &fallback_req,
                handler_core::ReasoningEffort::Low,
            )
        })
        .ok()?;

        // Bound input text to <= 16,000 chars so one-shot extraction stays fast & compact
        let snippet: String = extracted_text.chars().take(16_000).collect();
        let url = format!("{}/chat/completions", target.base_url.trim_end_matches('/'));
        let payload = json!({
            "model": target.model,
            "stream": false,
            "temperature": 0.1,
            "max_tokens": 2048,
            "messages": [
                {
                    "role": "system",
                    "content": "你是 SRC 漏洞评分标准结构化抽取器。请严格从文档原文提炼 JSON，不要编造未出现的条款，不要包含安全情报章节或 CVSS 表格噪音。仅输出一个合法 JSON 对象，字段必须严格匹配：{\"program_name\": string, \"version\": string, \"authorized_scope\": string[], \"business_tiers\": {\"L0\": string[], \"L1\": string[], \"L2\": string[], \"L3\": string[]}, \"severity_rubric\": {\"critical\": string[], \"high\": string[], \"medium\": string[], \"low\": string[], \"ignore\": string[]}, \"dedup_rules\": string[], \"prohibited_actions\": string[]}。"
                },
                {
                    "role": "user",
                    "content": format!(
                        "当前规则初抽取摘要（program={} v{}），请基于以下完整原文补齐并精炼标准 JSON：\n\n{}",
                        baseline.program_name, baseline.version, snippet
                    )
                }
            ]
        });

        let http = self.shared_http.clone();
        let api_key = target.api_key.clone();
        let raw_content: String = handle.block_on(async move {
            let mut builder = http.post(&url).json(&payload);
            if !api_key.trim().is_empty() && api_key != "local-no-key" {
                builder = builder.bearer_auth(api_key.trim());
            }
            let resp = tokio::time::timeout(std::time::Duration::from_secs(25), builder.send())
                .await
                .ok()?
                .ok()?;
            if !resp.status().is_success() {
                return None;
            }
            let body: serde_json::Value = resp.json().await.ok()?;
            body.pointer("/choices/0/message/content")
                .and_then(|v| v.as_str())
                .map(ToString::to_string)
        })?;

        let json_str = extract_first_json_object(&raw_content)?;
        ScoringPolicy::from_json_str(json_str).ok()
    }
}

fn policy_needs_llm_refinement(policy: &ScoringPolicy) -> bool {
    let tiers_empty = policy.business_tiers.l0.is_empty()
        && policy.business_tiers.l1.is_empty()
        && policy.business_tiers.l2.is_empty()
        && policy.business_tiers.l3.is_empty();
    let populated_sev = [
        !policy.severity_rubric.critical.is_empty(),
        !policy.severity_rubric.high.is_empty(),
        !policy.severity_rubric.medium.is_empty(),
        !policy.severity_rubric.low.is_empty(),
        !policy.severity_rubric.ignore.is_empty(),
    ]
    .into_iter()
    .filter(|&b| b)
    .count();
    tiers_empty || populated_sev < 3 || policy.prohibited_actions.is_empty()
}

fn merge_policy_with_llm_refinement(
    mut base: ScoringPolicy,
    refined: ScoringPolicy,
) -> ScoringPolicy {
    if (base.program_name.is_empty() || base.program_name == "SRC 安全应急响应中心")
        && !refined.program_name.trim().is_empty()
    {
        base.program_name = refined.program_name.trim().to_string();
    }
    if (base.version.is_empty() || base.version == "1.0") && !refined.version.trim().is_empty() {
        base.version = refined.version.trim().to_string();
    }
    if base.authorized_scope.is_empty() && !refined.authorized_scope.is_empty() {
        base.authorized_scope = refined.authorized_scope;
    }
    if base.business_tiers.l0.is_empty() {
        base.business_tiers.l0 = refined.business_tiers.l0;
    }
    if base.business_tiers.l1.is_empty() {
        base.business_tiers.l1 = refined.business_tiers.l1;
    }
    if base.business_tiers.l2.is_empty() {
        base.business_tiers.l2 = refined.business_tiers.l2;
    }
    if base.business_tiers.l3.is_empty() {
        base.business_tiers.l3 = refined.business_tiers.l3;
    }
    if base.severity_rubric.critical.is_empty() {
        base.severity_rubric.critical = refined.severity_rubric.critical;
    }
    if base.severity_rubric.high.is_empty() {
        base.severity_rubric.high = refined.severity_rubric.high;
    }
    if base.severity_rubric.medium.is_empty() {
        base.severity_rubric.medium = refined.severity_rubric.medium;
    }
    if base.severity_rubric.low.is_empty() {
        base.severity_rubric.low = refined.severity_rubric.low;
    }
    if base.severity_rubric.ignore.is_empty() {
        base.severity_rubric.ignore = refined.severity_rubric.ignore;
    }
    if base.dedup_rules.is_empty() {
        base.dedup_rules = refined.dedup_rules;
    }
    if base.prohibited_actions.is_empty() {
        base.prohibited_actions = refined.prohibited_actions;
    }
    base
}

fn extract_first_json_object(raw: &str) -> Option<&str> {
    let start = raw.find('{')?;
    let end = raw.rfind('}')?;
    if end > start {
        Some(&raw[start..=end])
    } else {
        None
    }
}

/// Parses `\\wsl.localhost\<distro>\<linux_path>` or `\\wsl$\<distro>\<linux_path>`.
fn parse_wsl_unc_distro_and_path(path: &Path) -> Option<(String, String)> {
    let norm = path.to_string_lossy().replace('\\', "/");
    for prefix in ["//wsl.localhost/", "//wsl$/"] {
        if let Some(rest) = norm.strip_prefix(prefix) {
            let idx = rest.find('/')?;
            let distro = rest[..idx].trim().to_string();
            let linux_path = rest[idx..].to_string();
            if !distro.is_empty() && linux_path.starts_with('/') {
                return Some((distro, linux_path));
            }
        }
    }
    None
}

/// Runs native Linux ext4 O(1) migration inside WSL so workspaces with 10,000+ files under
/// `artifacts/` / `scratch/` migrate in <50ms without crossing the Windows 9P UNC mount per file.
fn try_fast_wsl_migrate_v068(
    workspace_path: &Path,
    is_ctf: bool,
) -> Option<ProjectLayoutMigrationResultDto> {
    if !cfg!(windows) {
        return None;
    }
    let (distro, linux_root) = parse_wsl_unc_distro_and_path(workspace_path)?;

    const WSL_MIGRATE_PY: &str = r#"
import json, os, shutil, sys

root = sys.argv[1]
is_ctf = (len(sys.argv) > 2 and sys.argv[2] == 'ctf')
handler_dir = os.path.join(root, '.handler')
moved = []
skipped = []

def is_dir_empty(p):
    try:
        return not any(os.scandir(p))
    except OSError:
        return False

def rm_if_empty(p):
    try:
        if os.path.isdir(p) and is_dir_empty(p):
            os.rmdir(p)
    except OSError:
        pass

def move_file_merge(src, dst, label, rename_on_conflict=False):
    if os.path.exists(dst):
        try:
            if os.path.isfile(src) and os.path.isfile(dst) and os.path.getsize(src) == os.path.getsize(dst):
                os.remove(src)
                moved.append(label + ' (deduped)')
                return
        except OSError:
            pass
        if rename_on_conflict and os.path.isfile(src):
            base, ext = os.path.splitext(dst)
            idx = 1
            cand = f"{base}.legacy{ext}"
            while os.path.exists(cand):
                idx += 1
                cand = f"{base}.legacy{idx}{ext}"
            dst = cand
        else:
            skipped.append(label + ' (destination exists)')
            return
    os.makedirs(os.path.dirname(dst), exist_ok=True)
    try:
        os.rename(src, dst)
    except OSError:
        shutil.copy2(src, dst)
        os.remove(src)
    moved.append(label)

def move_dir_fast(src, dst, label, rename_on_conflict=False):
    if os.path.isdir(dst) and is_dir_empty(dst):
        try:
            os.rmdir(dst)
        except OSError:
            pass
    if not os.path.exists(dst):
        os.makedirs(os.path.dirname(dst), exist_ok=True)
        try:
            os.rename(src, dst)
            moved.append(label + '/')
            return
        except OSError:
            pass
    os.makedirs(dst, exist_ok=True)
    for ent in list(os.scandir(src)):
        s_child = ent.path
        d_child = os.path.join(dst, ent.name)
        c_label = f"{label}/{ent.name}"
        if ent.is_dir(follow_symlinks=False):
            move_dir_fast(s_child, d_child, c_label, rename_on_conflict=rename_on_conflict)
            rm_if_empty(s_child)
        else:
            move_file_merge(s_child, d_child, c_label, rename_on_conflict=rename_on_conflict)
    rm_if_empty(src)

def is_root_run_dir(name, full_path):
    return os.path.isdir(full_path) and name.startswith('run_') and len(name) > 4

legacy_files = ['workspace.toml', 'project_meta.json', 'AGENTS.md']
legacy_dirs = ['graph', 'memory', 'scratch', 'artifacts']
has_legacy = any(os.path.isfile(os.path.join(root, f)) for f in legacy_files) or any(os.path.isdir(os.path.join(root, d)) for d in legacy_dirs)
has_root_runs = is_ctf and any(is_root_run_dir(e.name, e.path) for e in os.scandir(root))
ctf_needs = is_ctf and (
    not os.path.isdir(os.path.join(root, 'challenges'))
    or os.path.isdir(os.path.join(root, 'assets'))
    or os.path.isdir(os.path.join(root, 'reports'))
    or os.path.isdir(os.path.join(root, 'runs'))
    or has_root_runs
)
already_v068 = os.path.isfile(os.path.join(handler_dir, 'workspace.toml')) and not has_legacy and not ctf_needs

if already_v068:
    print(json.dumps({'migrated': False, 'already_v068': True, 'moved_entries': [], 'warnings': []}))
    sys.exit(0)

if is_ctf:
    for d in ['challenges', 'attachments', 'work', 'writeups', '.handler', os.path.join('.handler', 'runs')]:
        os.makedirs(os.path.join(root, d), exist_ok=True)
    # Remove empty legacy SRC dirs or tuck non-empty assets/reports/uploads/runs cleanly inside .handler/
    for src_d, target_sub in [
        ('assets', 'legacy_assets'),
        ('reports', 'legacy_reports'),
        ('uploads', 'legacy_uploads'),
        ('runs', 'runs'),
    ]:
        p = os.path.join(root, src_d)
        if not os.path.isdir(p):
            continue
        if is_dir_empty(p):
            try:
                os.rmdir(p)
                moved.append(f'removed empty {src_d}/')
            except OSError:
                pass
        else:
            move_dir_fast(p, os.path.join(handler_dir, target_sub), src_d, rename_on_conflict=True)
    # Move root-level `run_*` directories into `.handler/runs/<run_id>` (flattening `run_x/run_x/` nesting)
    for ent in list(os.scandir(root)):
        if is_root_run_dir(ent.name, ent.path):
            nested = os.path.join(ent.path, ent.name)
            if os.path.isdir(nested):
                move_dir_fast(nested, os.path.join(handler_dir, 'runs', ent.name), f'{ent.name}/{ent.name}', rename_on_conflict=True)
            move_dir_fast(ent.path, os.path.join(handler_dir, 'runs', ent.name), ent.name, rename_on_conflict=True)
else:
    for d in ['assets', os.path.join('assets', 'traffic'), 'reports', 'uploads', 'runs', '.handler']:
        os.makedirs(os.path.join(root, d), exist_ok=True)

for fname in ['project_meta.json', 'AGENTS.md']:
    s = os.path.join(root, fname)
    if os.path.isfile(s):
        move_file_merge(s, os.path.join(handler_dir, fname), fname)

gdir = os.path.join(root, 'graph')
if os.path.isdir(gdir):
    for dbn in ['handler.db', 'handler.db-wal', 'handler.db-shm']:
        s = os.path.join(gdir, dbn)
        if os.path.isfile(s):
            move_file_merge(s, os.path.join(handler_dir, dbn), f'graph/{dbn}')
    rm_if_empty(gdir)

for dname in ['memory', 'scratch']:
    s = os.path.join(root, dname)
    if os.path.isdir(s):
        move_dir_fast(s, os.path.join(handler_dir, dname), dname, rename_on_conflict=True)

adir = os.path.join(root, 'artifacts')
if os.path.isdir(adir):
    runs_target_base = os.path.join(handler_dir, 'runs') if is_ctf else os.path.join(root, 'runs')
    for ent in list(os.scandir(adir)):
        if ent.is_dir(follow_symlinks=False):
            run_parent = os.path.join(runs_target_base, ent.name)
            os.makedirs(run_parent, exist_ok=True)
            move_dir_fast(ent.path, os.path.join(run_parent, 'artifacts'), f'artifacts/{ent.name}', rename_on_conflict=True)
        elif ent.is_file(follow_symlinks=False):
            move_file_merge(ent.path, os.path.join(runs_target_base, ent.name), f'artifacts/{ent.name}', rename_on_conflict=True)
    rm_if_empty(adir)

for d in [os.path.join(handler_dir, 'memory', 'sessions'), os.path.join(handler_dir, 'scratch')]:
    os.makedirs(d, exist_ok=True)

ws_src = os.path.join(root, 'workspace.toml')
if os.path.isfile(ws_src):
    move_file_merge(ws_src, os.path.join(handler_dir, 'workspace.toml'), 'workspace.toml')

print(json.dumps({
    'migrated': True,
    'already_v068': False,
    'moved_entries': moved,
    'warnings': skipped,
}, ensure_ascii=False))
"#;

    let mut cmd = std::process::Command::new("wsl.exe");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    let mode_arg = if is_ctf { "ctf" } else { "src" };
    cmd.args(["-d", &distro, "-e", "python3", "-c", WSL_MIGRATE_PY, &linux_root, mode_arg])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null());

    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    let val: serde_json::Value = serde_json::from_slice(&out.stdout).ok()?;
    let migrated = val.get("migrated").and_then(|v| v.as_bool()).unwrap_or(false);
    let already_v068 = val
        .get("already_v068")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let moved_entries = val
        .get("moved_entries")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(ToString::to_string))
                .collect()
        })
        .unwrap_or_default();
    let warnings = val
        .get("warnings")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(ToString::to_string))
                .collect()
        })
        .unwrap_or_default();

    Some(ProjectLayoutMigrationResultDto {
        workspace_path: workspace_path.display().to_string(),
        migrated,
        already_v068,
        moved_entries,
        warnings,
        layout_version: "v0.9.0".to_string(),
    })
}
