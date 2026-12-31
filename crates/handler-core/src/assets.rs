use std::collections::BTreeSet;

use chrono::Utc;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::scoring_policy::BusinessTier;
use crate::trust::{sha256_hex, CapabilitySanitizer};

/// First-class project operating mode (`v0.6.7`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ProjectMode {
    Src,
    #[default]
    Pentest,
    Ctf,
    Audit,
}

impl ProjectMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Src => "src",
            Self::Pentest => "pentest",
            Self::Ctf => "ctf",
            Self::Audit => "audit",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "src" | "bugbounty" | "bug_bounty" | "bounty" => Self::Src,
            "ctf" | "competition" => Self::Ctf,
            "audit" | "code_audit" | "source_audit" => Self::Audit,
            _ => Self::Pentest,
        }
    }

    pub fn label_zh(&self) -> &'static str {
        match self {
            Self::Src => "SRC 漏洞挖掘",
            Self::Pentest => "常规渗透",
            Self::Ctf => "CTF 竞赛",
            Self::Audit => "代码审计",
        }
    }

    pub fn preset_summary_zh(&self) -> &'static str {
        match self {
            Self::Src => "自动初始化 scope.md 授权边界、开启目标范围强护栏与全局资产态势母图，优先调度 src-* 技能",
            Self::Pentest => "均衡调度 Web/内网/提权与常见 CVE 技能，启用标准背压与范围提醒",
            Self::Ctf => "优先 ctf-fast-triage 与 Pwn/Reverse/Crypto/Web 技能，低超时快速取证",
            Self::Audit => "默认开启断网锁聚焦本地源码/Git 审计，优先 semgrep 与白盒污点分析",
        }
    }

    pub fn default_egress_locked(&self) -> bool {
        matches!(self, Self::Audit)
    }

    pub fn max_scan_concurrency(&self) -> usize {
        match self {
            Self::Src => 2,
            Self::Pentest => 3,
            Self::Ctf => 5,
            Self::Audit => 1,
        }
    }

    /// Generates an initial `scope.md` template for newly created SRC (or Pentest) projects.
    pub fn default_scope_template(&self, project_name: &str) -> String {
        match self {
            Self::Src => format!(
                "# {project_name} — SRC 授权边界 (Scope)\n\n\
                 ## In-Scope (授权范围)\n\
                 # 每行一个域名、通配符或 URL，例如：\n\
                 # *.example.com\n\
                 # https://api.example.com\n\n\
                 ## Out-of-Scope (排除域名 / 黑名单)\n\
                 # 严禁触碰的域名或 IP 段，例如：\n\
                 # pay.example.com\n\
                 # sso-prod.example.com\n\n\
                 ## Blacklisted Paths (禁止路径)\n\
                 # /logout\n\
                 # /api/v1/account/delete\n\n\
                 ## Rate Limits & Rules (速率与合规红线)\n\
                 - 禁止 DoS / 压测 / 破坏性写入与批量删库\n\
                 - 优先低噪温和探测（默认并发上限：2），避开 WAF 封禁\n\
                 - 仅允许使用测试账号验证越权与业务逻辑，严禁越权拖取真实用户敏感数据\n"
            ),
            Self::Audit => format!(
                "# {project_name} — 代码审计范围 (Audit Scope)\n\n\
                 ## In-Scope\n\
                 # 本地源码目录与指定模块\n\n\
                 ## Out-of-Scope\n\
                 # 默认关闭外连主动扫描，仅限本地静态审计与本地复现环境\n"
            ),
            _ => format!(
                "# {project_name} — 测试范围 (Scope)\n\n\
                 ## In-Scope\n\
                 # 填写授权目标域名、IP 或本地靶场地址\n\n\
                 ## Out-of-Scope\n\
                 # 填写排除项\n"
            ),
        }
    }
}

/// Asset node category in the project-level Master Asset Graph (`asset_nodes`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssetType {
    RootDomain,
    Subdomain,
    Site,
    Service,
    Endpoint,
    Parameter,
    Fingerprint,
    CredentialRef,
}

impl AssetType {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::RootDomain => "root_domain",
            Self::Subdomain => "subdomain",
            Self::Site => "site",
            Self::Service => "service",
            Self::Endpoint => "endpoint",
            Self::Parameter => "parameter",
            Self::Fingerprint => "fingerprint",
            Self::CredentialRef => "credential_ref",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "root_domain" => Some(Self::RootDomain),
            "subdomain" => Some(Self::Subdomain),
            "site" => Some(Self::Site),
            "service" => Some(Self::Service),
            "endpoint" => Some(Self::Endpoint),
            "parameter" => Some(Self::Parameter),
            "fingerprint" => Some(Self::Fingerprint),
            "credential_ref" => Some(Self::CredentialRef),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AssetTestStatus {
    #[default]
    Untested,
    InProgress,
    Tested,
    OutOfScope,
    SuspectedHoneypot,
}

impl AssetTestStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Untested => "untested",
            Self::InProgress => "in_progress",
            Self::Tested => "tested",
            Self::OutOfScope => "out_of_scope",
            Self::SuspectedHoneypot => "suspected_honeypot",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "in_progress" => Self::InProgress,
            "tested" => Self::Tested,
            "out_of_scope" => Self::OutOfScope,
            "suspected_honeypot" | "honeypot" | "疑似蜜罐" => Self::SuspectedHoneypot,
            _ => Self::Untested,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssetAnchorRelation {
    Discovered,
    Tested,
    VulnConfirmed,
    VulnVerify,
}

impl AssetAnchorRelation {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Discovered => "discovered",
            Self::Tested => "tested",
            Self::VulnConfirmed => "vuln_confirmed",
            Self::VulnVerify => "vuln_verify",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "discovered" => Some(Self::Discovered),
            "tested" => Some(Self::Tested),
            "vuln_confirmed" => Some(Self::VulnConfirmed),
            "vuln_verify" => Some(Self::VulnVerify),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VulnSeverity {
    Critical,
    High,
    Medium,
    Low,
    Info,
    Ignore,
}

impl VulnSeverity {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Critical => "critical",
            Self::High => "high",
            Self::Medium => "medium",
            Self::Low => "low",
            Self::Info => "info",
            Self::Ignore => "ignore",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "critical" | "严重" | "p0" | "p1" => Some(Self::Critical),
            "high" | "高危" | "p2" => Some(Self::High),
            "medium" | "中危" | "p3" => Some(Self::Medium),
            "low" | "低危" | "p4" => Some(Self::Low),
            "info" | "informational" | "信息" | "p5" => Some(Self::Info),
            "ignore" | "ignored" | "忽略" | "不收" => Some(Self::Ignore),
            _ => None,
        }
    }

    /// Severity weight used by the v0.6.7 Surprise Score formula.
    pub fn surprise_weight(&self) -> f64 {
        match self {
            Self::Critical => 1.0,
            Self::High => 0.8,
            Self::Medium => 0.5,
            Self::Low => 0.2,
            Self::Info => 0.05,
            Self::Ignore => 0.0,
        }
    }
}

/// Structured reproduction step attached to a confirmed/verify asset vulnerability anchor (`v0.6.8`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReproStep {
    pub step_number: u32,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub navigation_path: Option<String>,
    pub detail: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub http_request: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub http_response: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence_sha256: Option<String>,
}

/// Structured HTTP request/response snapshot attached to a finding or asset (`v0.6.8`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HttpSnapshot {
    pub method: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_code: Option<i64>,
    pub request_raw: String,
    pub response_raw: String,
    pub sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub captured_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetNodeRecord {
    pub id: String,
    pub project_id: String,
    pub asset_type: AssetType,
    #[serde(default)]
    pub parent_id: Option<String>,
    pub canonical_key: String,
    pub display_name: String,
    #[serde(default = "default_empty_json")]
    pub metadata_json: String,
    #[serde(default)]
    pub test_status: AssetTestStatus,
    #[serde(default)]
    pub manual_override: bool,
    #[serde(default)]
    pub business_tier: Option<BusinessTier>,
    #[serde(default)]
    pub suspected_honeypot: bool,
    #[serde(default)]
    pub honeypot_reason: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

fn default_empty_json() -> String {
    "{}".to_string()
}

impl AssetNodeRecord {
    pub fn new(
        project_id: impl Into<String>,
        asset_type: AssetType,
        canonical_key: impl Into<String>,
        display_name: impl Into<String>,
    ) -> Self {
        let now = Utc::now().to_rfc3339();
        Self {
            id: format!("ast_{}", &Uuid::new_v4().simple().to_string()[..12]),
            project_id: project_id.into(),
            asset_type,
            parent_id: None,
            canonical_key: canonical_key.into(),
            display_name: display_name.into(),
            metadata_json: "{}".to_string(),
            test_status: AssetTestStatus::Untested,
            manual_override: false,
            business_tier: None,
            suspected_honeypot: false,
            honeypot_reason: None,
            created_at: now.clone(),
            updated_at: now,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetAnchorRecord {
    pub id: String,
    pub asset_id: String,
    pub run_id: String,
    pub graph_node_id: String,
    pub relation: AssetAnchorRelation,
    #[serde(default)]
    pub severity: Option<VulnSeverity>,
    #[serde(default)]
    pub vuln_title: Option<String>,
    #[serde(default)]
    pub evidence_sha256: Option<String>,
    #[serde(default)]
    pub manual_override: bool,
    #[serde(default)]
    pub policy_clause_matched: Option<String>,
    #[serde(default)]
    pub repro_steps: Vec<ReproStep>,
    #[serde(default)]
    pub http_snapshots: Vec<HttpSnapshot>,
    pub created_at: String,
}

impl AssetAnchorRecord {
    pub fn new(
        asset_id: impl Into<String>,
        run_id: impl Into<String>,
        graph_node_id: impl Into<String>,
        relation: AssetAnchorRelation,
    ) -> Self {
        Self {
            id: format!("anc_{}", &Uuid::new_v4().simple().to_string()[..12]),
            asset_id: asset_id.into(),
            run_id: run_id.into(),
            graph_node_id: graph_node_id.into(),
            relation,
            severity: None,
            vuln_title: None,
            evidence_sha256: None,
            manual_override: false,
            policy_clause_matched: None,
            repro_steps: Vec::new(),
            http_snapshots: Vec::new(),
            created_at: Utc::now().to_rfc3339(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrafficEvidenceRecord {
    pub id: String,
    #[serde(default)]
    pub asset_id: Option<String>,
    #[serde(default)]
    pub run_id: Option<String>,
    pub method: String,
    pub url: String,
    #[serde(default)]
    pub status_code: Option<i64>,
    pub req_path: String,
    pub resp_path: String,
    pub sha256: String,
    pub source: String,
    pub created_at: String,
}

impl TrafficEvidenceRecord {
    pub fn new(
        method: impl Into<String>,
        url: impl Into<String>,
        req_path: impl Into<String>,
        resp_path: impl Into<String>,
        sha256: impl Into<String>,
        source: impl Into<String>,
    ) -> Self {
        Self {
            id: format!("trf_{}", &Uuid::new_v4().simple().to_string()[..12]),
            asset_id: None,
            run_id: None,
            method: method.into().to_ascii_uppercase(),
            url: url.into(),
            status_code: None,
            req_path: req_path.into(),
            resp_path: resp_path.into(),
            sha256: sha256.into(),
            source: source.into(),
            created_at: Utc::now().to_rfc3339(),
        }
    }
}

/// Real-time Master Asset Graph summary displayed on the Project Overview sidebar card.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AssetGraphSummary {
    pub critical_count: usize,
    pub high_count: usize,
    pub medium_count: usize,
    pub low_count: usize,
    pub verify_count: usize,
    pub domain_count: usize,
    pub site_count: usize,
    pub endpoint_count: usize,
    pub parameter_count: usize,
    pub fingerprint_count: usize,
    pub service_count: usize,
    pub total_in_scope: usize,
    pub tested_in_scope: usize,
    pub coverage_pct: f32,
    #[serde(default)]
    pub suspected_honeypot_count: usize,
}

/// Persisted Composer attachment metadata (`chat_messages.attachments_json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatAttachmentItem {
    pub path: String,
    pub name: String,
    pub sha256: String,
    pub file_type: String,
    pub size_bytes: u64,
    #[serde(default)]
    pub pages: Option<u32>,
    #[serde(default)]
    pub char_count: Option<usize>,
    #[serde(default)]
    pub preview: Option<String>,
    #[serde(default = "default_ready_status")]
    pub status: String,
}

fn default_ready_status() -> String {
    "ready".to_string()
}

/// Formats turn-attached files into a compact, deterministic `<attached_files>` XML block.
pub fn format_attached_files_xml(items: &[ChatAttachmentItem]) -> String {
    if items.is_empty() {
        return String::new();
    }
    let mut out = String::from("<attached_files>\n");
    for item in items {
        let short_sha = if item.sha256.len() > 16 {
            &item.sha256[..16]
        } else {
            item.sha256.as_str()
        };
        out.push_str(&format!(
            "  <file path=\"{}\" sha256=\"{}\" type=\"{}\"",
            escape_xml_attr(&item.path),
            escape_xml_attr(short_sha),
            escape_xml_attr(&item.file_type),
        ));
        if let Some(pages) = item.pages {
            out.push_str(&format!(" pages=\"{pages}\""));
        }
        if let Some(preview) = item.preview.as_deref() {
            let compact: String = preview
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(160)
                .collect();
            if !compact.is_empty() {
                out.push_str(&format!(" preview=\"{}\"", escape_xml_attr(&compact)));
            }
        }
        out.push_str(" />\n");
    }
    out.push_str("</attached_files>");
    out
}

fn escape_xml_attr(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Deterministic Rust asset sanitizer & deduplication key generator (`AssetNormalizer`).
pub struct AssetNormalizer;

impl AssetNormalizer {
    /// Normalizes a domain or host string to lowercase ASCII without scheme/port/path/trailing dot
    /// or trailing full-width CJK / ASCII punctuation (`）`, `】`, `、`, etc.).
    pub fn normalize_domain(raw: &str) -> Option<String> {
        let trimmed = raw
            .trim()
            .trim_start_matches(|c: char| matches!(c, '(' | '[' | '<' | '（' | '【' | '《' | '「'))
            .trim_end_matches(|c: char| {
                matches!(
                    c,
                    ')' | ']' | '>' | ',' | ';' | '）' | '】' | '、' | '。' | '，' | '；' | '》' | '」' | '』'
                )
            });
        if trimmed.is_empty() || trimmed.len() > 255 || trimmed.contains('\n') || trimmed.contains('\r') {
            return None;
        }
        let no_scheme = trimmed
            .strip_prefix("https://")
            .or_else(|| trimmed.strip_prefix("http://"))
            .or_else(|| trimmed.strip_prefix("ws://"))
            .or_else(|| trimmed.strip_prefix("wss://"))
            .unwrap_or(trimmed);
        let authority = no_scheme.split('/').next().unwrap_or(no_scheme);
        let authority = authority.split('?').next().unwrap_or(authority);
        let authority = authority.split('#').next().unwrap_or(authority);
        let authority = authority.rsplit('@').next().unwrap_or(authority);
        let host = if authority.starts_with('[') {
            authority.split(']').next().unwrap_or(authority).trim_start_matches('[')
        } else {
            authority.split(':').next().unwrap_or(authority)
        };
        let host = host.trim().trim_end_matches('.').to_ascii_lowercase();
        if host.is_empty() || host.len() > 253 {
            return None;
        }
        if !host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.' || b == b':')
        {
            return None;
        }
        if host.starts_with('-') || host.ends_with('-') || host.contains("..") {
            return None;
        }
        Some(host)
    }

    /// Extracts the registrable root domain (apex) from a normalized host.
    pub fn extract_root_domain(host: &str) -> String {
        let lower = host.trim().trim_end_matches('.').to_ascii_lowercase();
        if lower == "localhost"
            || lower.contains(':')
            || lower.split('.').all(|seg| !seg.is_empty() && seg.bytes().all(|b| b.is_ascii_digit()))
        {
            return lower;
        }
        let parts: Vec<&str> = lower.split('.').filter(|s| !s.is_empty()).collect();
        if parts.len() <= 2 {
            return lower;
        }
        let last_two = format!("{}.{}", parts[parts.len() - 2], parts[parts.len() - 1]);
        let two_part_suffixes = [
            "co.uk", "org.uk", "ac.uk", "com.cn", "net.cn", "org.cn", "gov.cn", "edu.cn",
            "com.hk", "com.tw", "co.jp", "ne.jp", "or.jp", "com.sg", "com.au", "com.br",
        ];
        if two_part_suffixes.contains(&last_two.as_str()) && parts.len() >= 3 {
            format!("{}.{}.{}", parts[parts.len() - 3], parts[parts.len() - 2], parts[parts.len() - 1])
        } else {
            last_two
        }
    }

    /// Parses and normalizes an HTTP/HTTPS site URL into `(canonical_site_url, host, port)`.
    pub fn normalize_site(raw: &str) -> Option<(String, String, u16)> {
        let trimmed = raw
            .trim()
            .trim_start_matches(|c: char| matches!(c, '(' | '[' | '<' | '（' | '【' | '《' | '「'))
            .trim_end_matches(|c: char| {
                matches!(
                    c,
                    ')' | ']' | '>' | ',' | ';' | '）' | '】' | '、' | '。' | '，' | '；' | '》' | '」' | '』'
                )
            });
        let (scheme, rest) = if let Some(r) = trimmed.strip_prefix("https://") {
            ("https", r)
        } else if let Some(r) = trimmed.strip_prefix("http://") {
            ("http", r)
        } else {
            return None;
        };
        let authority = rest.split('/').next().unwrap_or(rest);
        let authority = authority.split('?').next().unwrap_or(authority);
        let authority = authority.split('#').next().unwrap_or(authority);
        let authority = authority.rsplit('@').next().unwrap_or(authority);

        let (host_raw, port_opt) = if let Some((h, p)) = authority.rsplit_once(':') {
            if let Ok(port) = p.parse::<u16>() {
                (h, Some(port))
            } else {
                (authority, None)
            }
        } else {
            (authority, None)
        };
        let host = Self::normalize_domain(host_raw)?;
        let default_port = if scheme == "https" { 443 } else { 80 };
        let port = port_opt.unwrap_or(default_port);
        let canonical = if port == default_port {
            format!("{scheme}://{host}")
        } else {
            format!("{scheme}://{host}:{port}")
        };
        Some((canonical, host, port))
    }

    /// Extracts `(host, path, query_params)` from a URL.
    pub fn parse_url_parts(raw: &str) -> Option<(String, String, Vec<String>)> {
        let trimmed = raw.trim();
        let no_scheme = trimmed
            .strip_prefix("https://")
            .or_else(|| trimmed.strip_prefix("http://"))?;
        let (authority, rest) = match no_scheme.find('/') {
            Some(idx) => (&no_scheme[..idx], &no_scheme[idx..]),
            None => (no_scheme, "/"),
        };
        let host = Self::normalize_domain(authority)?;
        let rest = rest.split('#').next().unwrap_or(rest);
        let (path_raw, query_raw) = match rest.split_once('?') {
            Some((p, q)) => (p, Some(q)),
            None => (rest, None),
        };
        let normalized_path = CapabilitySanitizer::normalize_endpoint(path_raw)
            .unwrap_or_else(|| "/".to_string());
        let mut params = Vec::new();
        if let Some(q) = query_raw {
            for pair in q.split('&') {
                let key = pair.split('=').next().unwrap_or("").trim();
                if !key.is_empty()
                    && key.len() <= 64
                    && key
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b'[' | b']'))
                {
                    params.push(key.to_string());
                }
            }
        }
        Some((host, normalized_path, params))
    }

    /// Builds a deterministic deduplication key for any `AssetType`.
    pub fn canonical_key(
        asset_type: AssetType,
        primary: &str,
        secondary: Option<&str>,
    ) -> Option<String> {
        match asset_type {
            AssetType::RootDomain => {
                let host = Self::normalize_domain(primary)?;
                Some(format!("root_domain|{}", Self::extract_root_domain(&host)))
            }
            AssetType::Subdomain => {
                let host = Self::normalize_domain(primary)?;
                Some(format!("subdomain|{host}"))
            }
            AssetType::Site => {
                let (site, _, _) = Self::normalize_site(primary)?;
                Some(format!("site|{site}"))
            }
            AssetType::Service => {
                let host = Self::normalize_domain(primary)?;
                let svc = secondary.unwrap_or("tcp").trim().to_ascii_lowercase();
                if svc.is_empty() {
                    return None;
                }
                Some(format!("service|{host}|{svc}"))
            }
            AssetType::Endpoint => {
                if let Some((host, path, _)) = Self::parse_url_parts(primary) {
                    let method = secondary.unwrap_or("GET").trim().to_ascii_uppercase();
                    let dedup = CapabilitySanitizer::endpoint_dedup_key(&host, &method, &path);
                    return Some(format!("endpoint|{dedup}"));
                }
                let host = Self::normalize_domain(primary)?;
                let raw_ep = secondary?;
                let (method, path_raw) = match raw_ep.trim().split_once(' ') {
                    Some((m, p)) => (m.trim().to_ascii_uppercase(), p.trim()),
                    None => ("GET".to_string(), raw_ep.trim()),
                };
                let norm_path = CapabilitySanitizer::normalize_endpoint(path_raw)?;
                let dedup = CapabilitySanitizer::endpoint_dedup_key(&host, &method, &norm_path);
                Some(format!("endpoint|{dedup}"))
            }
            AssetType::Parameter => {
                let host_or_ep = primary.trim().to_ascii_lowercase();
                let param = secondary?.trim();
                if host_or_ep.is_empty() || param.is_empty() || param.len() > 64 {
                    return None;
                }
                Some(format!("parameter|{host_or_ep}|{param}"))
            }
            AssetType::Fingerprint => {
                let host = Self::normalize_domain(primary)?;
                let fp = secondary?.trim().to_ascii_lowercase();
                if fp.is_empty() || fp.len() > 80 {
                    return None;
                }
                Some(format!("fingerprint|{host}|{fp}"))
            }
            AssetType::CredentialRef => {
                let clean = CapabilitySanitizer::sanitize_credential(primary)?;
                let hash = sha256_hex(clean.as_bytes());
                Some(format!("credential_ref|{}", &hash[..16]))
            }
        }
    }
}

/// Parsed authorization scope from `<project_root>/scope.md`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScopeConfig {
    pub in_scope_hosts: Vec<String>,
    pub out_of_scope_hosts: Vec<String>,
    pub blacklisted_paths: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScopeDecision {
    Allowed,
    BlockedOutOfScope { target: String, reason: String },
    BlockedBlacklist { target: String, rule: String },
}

impl ScopeDecision {
    pub fn is_allowed(&self) -> bool {
        matches!(self, Self::Allowed)
    }
}

/// Deterministic `scope.md` parser and enforcement guard (`ScopeGuard`).
#[derive(Debug, Clone, Default)]
pub struct ScopeGuard {
    pub config: ScopeConfig,
}

impl ScopeGuard {
    pub fn from_markdown(raw: &str) -> Self {
        #[derive(Clone, Copy)]
        enum Section {
            None,
            InScope,
            OutOfScope,
            BlacklistedPaths,
        }
        let mut section = Section::None;
        let mut in_scope = BTreeSet::new();
        let mut out_of_scope = BTreeSet::new();
        let mut blacklisted_paths = BTreeSet::new();

        let mut saw_in_scope_header = false;

        for line in raw.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with("<!--") {
                continue;
            }
            if trimmed.starts_with('#') {
                let header = trimmed.trim_start_matches('#').trim().to_ascii_lowercase();
                if header.contains("out-of-scope")
                    || header.contains("out of scope")
                    || header.contains("排除")
                    || (header.contains("黑名单") && !header.contains("路径"))
                {
                    section = Section::OutOfScope;
                } else if header.contains("blacklisted path")
                    || header.contains("禁止路径")
                    || header.contains("黑名单路径")
                    || header.contains("excluded path")
                {
                    section = Section::BlacklistedPaths;
                } else if header.contains("in-scope")
                    || header.contains("in scope")
                    || header.contains("授权范围")
                    || header.contains("测试范围")
                {
                    section = Section::InScope;
                    saw_in_scope_header = true;
                } else if header.contains("rate limit")
                    || header.contains("rule")
                    || header.contains("红线")
                    || header.contains("说明")
                {
                    section = Section::None;
                }
                continue;
            }

            let stripped = trimmed
                .strip_prefix("- ")
                .or_else(|| trimmed.strip_prefix("* "))
                .or_else(|| trimmed.strip_prefix("+ "))
                .or_else(|| trimmed.strip_prefix("• "))
                .unwrap_or(trimmed);
            let entry = stripped.trim().trim_matches('`').trim();
            if entry.is_empty() || entry.starts_with('#') {
                continue;
            }
            // Strip inline comments after whitespace `#`
            let token = entry.split_whitespace().next().unwrap_or("").trim();
            if token.is_empty() {
                continue;
            }

            match section {
                Section::InScope => {
                    if let Some(rule) = normalize_scope_host_rule(token) {
                        in_scope.insert(rule);
                    }
                }
                Section::OutOfScope => {
                    if token.starts_with('/') {
                        blacklisted_paths.insert(token.to_ascii_lowercase());
                    } else if let Some(rule) = normalize_scope_host_rule(token) {
                        out_of_scope.insert(rule);
                    }
                }
                Section::BlacklistedPaths => {
                    if token.starts_with('/') {
                        blacklisted_paths.insert(token.to_ascii_lowercase());
                    } else {
                        blacklisted_paths.insert(format!("/{}", token.to_ascii_lowercase()));
                    }
                }
                Section::None => {
                    // Fallback: if user pasted raw domains/URLs directly into scope.md without
                    // writing a `## In-Scope` heading, accept valid domain/URL entries.
                    if !saw_in_scope_header
                        && (token.starts_with("http://")
                            || token.starts_with("https://")
                            || token.starts_with("*.")
                            || looks_like_cli_domain_arg(token))
                    {
                        if let Some(rule) = normalize_scope_host_rule(token) {
                            in_scope.insert(rule);
                        }
                    }
                }
            }
        }

        Self {
            config: ScopeConfig {
                in_scope_hosts: in_scope.into_iter().collect(),
                out_of_scope_hosts: out_of_scope.into_iter().collect(),
                blacklisted_paths: blacklisted_paths.into_iter().collect(),
            },
        }
    }

    /// Parses `scope.md` and merges additional authorized host rules (e.g. from `workspace.toml`
    /// `target_scope` or `policy.json` `authorized_scope` / `business_tiers`), never overriding
    /// explicit `out_of_scope_hosts`.
    pub fn from_markdown_with_extra_rules(raw: &str, extra_in_scope: &[String]) -> Self {
        let mut guard = Self::from_markdown(raw);
        let mut merged: BTreeSet<String> = guard.config.in_scope_hosts.iter().cloned().collect();
        for item in extra_in_scope {
            for part in item.split(|c: char| {
                c.is_whitespace() || matches!(c, ',' | ';' | '，' | '、' | '|' | '\n' | '\r')
            }) {
                let clean = part.trim().trim_matches('`').trim_matches('"').trim_matches('\'');
                if clean.is_empty() || clean.starts_with('#') {
                    continue;
                }
                if let Some(rule) = normalize_scope_host_rule(clean) {
                    let rule_host = rule.trim_start_matches("*.");
                    let blocked_by_oos = guard
                        .config
                        .out_of_scope_hosts
                        .iter()
                        .any(|oos| host_matches_rule(rule_host, oos));
                    if !blocked_by_oos {
                        merged.insert(rule);
                    }
                }
            }
        }
        guard.config.in_scope_hosts = merged.into_iter().collect();
        guard
    }

    /// Checks a target URL or hostname against `scope.md` under the given `ProjectMode`.
    pub fn check_target(&self, mode: ProjectMode, raw_target: &str) -> ScopeDecision {
        let trimmed = raw_target.trim();
        if trimmed.is_empty() {
            return ScopeDecision::Allowed;
        }
        let (host_opt, path_lower) = if let Some((h, p, _)) = AssetNormalizer::parse_url_parts(trimmed) {
            (Some(h), Some(p.to_ascii_lowercase()))
        } else {
            (AssetNormalizer::normalize_domain(trimmed), None)
        };

        // 1. Check blacklisted paths first (always enforced in all modes)
        if let Some(ref p) = path_lower {
            for rule in &self.config.blacklisted_paths {
                let norm_rule = rule.trim_end_matches('*');
                if !norm_rule.is_empty() && (p == norm_rule || p.starts_with(norm_rule)) {
                    return ScopeDecision::BlockedBlacklist {
                        target: trimmed.to_string(),
                        rule: rule.clone(),
                    };
                }
            }
        }

        let Some(host) = host_opt else {
            return ScopeDecision::Allowed;
        };

        // 2. Check explicit out-of-scope / blacklisted hosts (always enforced)
        for rule in &self.config.out_of_scope_hosts {
            if host_matches_rule(&host, rule) {
                return ScopeDecision::BlockedBlacklist {
                    target: host,
                    rule: rule.clone(),
                };
            }
        }

        // 3. Mode-specific enforcement
        match mode {
            ProjectMode::Src => {
                // Local loopback is never blocked unless explicitly blacklisted above
                if is_local_host(&host) {
                    return ScopeDecision::Allowed;
                }
                if self.config.in_scope_hosts.is_empty() {
                    return ScopeDecision::BlockedOutOfScope {
                        target: host.clone(),
                        reason: format!(
                            "SRC 模式下 scope.md 尚未配置任何 In-Scope 授权域名，已阻断对 `{host}` 的外发探测（请在 scope.md 的 ## In-Scope 下添加授权域名或在项目设置配置目标范围）"
                        ),
                    };
                }
                let matched = self
                    .config
                    .in_scope_hosts
                    .iter()
                    .any(|r| host_matches_rule(&host, r));
                if !matched {
                    return ScopeDecision::BlockedOutOfScope {
                        target: host,
                        reason: "目标不在 scope.md 授权范围内（SRC 强护栏已拦截）".to_string(),
                    };
                }
                ScopeDecision::Allowed
            }
            ProjectMode::Audit => {
                if is_local_host(&host) {
                    return ScopeDecision::Allowed;
                }
                if self
                    .config
                    .in_scope_hosts
                    .iter()
                    .any(|r| host_matches_rule(&host, r))
                {
                    ScopeDecision::Allowed
                } else {
                    ScopeDecision::BlockedOutOfScope {
                        target: host,
                        reason: "代码审计模式默认阻断未授权外网请求".to_string(),
                    }
                }
            }
            ProjectMode::Pentest => {
                if is_local_host(&host) {
                    return ScopeDecision::Allowed;
                }
                if !self.config.in_scope_hosts.is_empty()
                    && !self
                        .config
                        .in_scope_hosts
                        .iter()
                        .any(|r| host_matches_rule(&host, r))
                {
                    return ScopeDecision::BlockedOutOfScope {
                        target: host,
                        reason: "目标不在 scope.md 授权范围内（渗透模式安全护栏已拦截）".to_string(),
                    };
                }
                ScopeDecision::Allowed
            }
            ProjectMode::Ctf => ScopeDecision::Allowed,
        }
    }

    /// Scans a shell command or tool argument string for outbound URLs/targets and enforces ScopeGuard.
    ///
    /// Command-intent-aware (v0.7.3): splits compound commands into segments so pure local filesystem
    /// commands (`cd /...`, `ls`, `cat`, `mkdir`, `rg`, etc.) never false-positive on directory/file names
    /// while all explicit URLs and network-tool host targets remain strictly enforced.
    pub fn check_command(&self, mode: ProjectMode, command_text: &str) -> ScopeDecision {
        for segment in split_shell_segments(command_text) {
            let trimmed_seg = segment.trim();
            if trimmed_seg.is_empty() {
                continue;
            }
            let verb = leading_command_verb(trimmed_seg);
            if verb == "cd" {
                // `cd <dir>` is purely local directory navigation and never performs network egress.
                continue;
            }
            let local_only_verb = is_pure_local_command_verb(&verb);
            let check_bare_domains = is_network_or_script_command_verb(&verb);

            for raw_token in trimmed_seg.split(|c: char| {
                c.is_whitespace()
                    || matches!(
                        c,
                        '\'' | '"' | ';' | '|' | '&' | '(' | ')' | ',' | '<' | '>' | '（' | '）' | '【' | '】' | '、' | '，' | '。'
                    )
            }) {
                let token = raw_token.trim();
                if token.is_empty() {
                    continue;
                }
                if token.starts_with("http://")
                    || token.starts_with("https://")
                    || token.starts_with("ws://")
                    || token.starts_with("wss://")
                {
                    let dec = self.check_target(mode, token);
                    if !dec.is_allowed() {
                        return dec;
                    }
                } else if !local_only_verb && check_bare_domains && looks_like_cli_domain_arg(token) {
                    let dec = self.check_target(mode, token);
                    if !dec.is_allowed() {
                        return dec;
                    }
                }
            }
        }
        ScopeDecision::Allowed
    }

    /// Returns all real customer hosts/domains listed in `scope.md` (used by `KbSanitizer`).
    pub fn sensitive_customer_domains(&self) -> Vec<String> {
        let mut out = BTreeSet::new();
        for rule in self
            .config
            .in_scope_hosts
            .iter()
            .chain(self.config.out_of_scope_hosts.iter())
        {
            let clean = rule.trim_start_matches("*.").trim().to_ascii_lowercase();
            if !clean.is_empty() && !is_local_host(&clean) {
                out.insert(clean.clone());
                let root = AssetNormalizer::extract_root_domain(&clean);
                if !root.is_empty() && root.contains('.') {
                    out.insert(root);
                }
            }
        }
        out.into_iter().collect()
    }
}

fn normalize_scope_host_rule(raw: &str) -> Option<String> {
    let trimmed = raw.trim().to_ascii_lowercase();
    if let Some(rest) = trimmed.strip_prefix("*.") {
        let norm = AssetNormalizer::normalize_domain(rest)?;
        Some(format!("*.{norm}"))
    } else {
        AssetNormalizer::normalize_domain(&trimmed)
    }
}

fn host_matches_rule(host: &str, rule: &str) -> bool {
    let h = host.to_ascii_lowercase();
    let r = rule.to_ascii_lowercase();
    if let Some(suffix) = r.strip_prefix("*.") {
        h == suffix || h.ends_with(&format!(".{suffix}"))
    } else {
        h == r
    }
}

fn is_local_host(host: &str) -> bool {
    host == "localhost"
        || host == "127.0.0.1"
        || host == "::1"
        || host.ends_with(".local")
        || host.ends_with(".localhost")
}

fn split_shell_segments(cmd: &str) -> Vec<String> {
    let mut segments = Vec::new();
    let mut cur = String::new();
    let mut chars = cmd.chars().peekable();
    let mut in_single = false;
    let mut in_double = false;
    while let Some(ch) = chars.next() {
        match ch {
            '\'' if !in_double => {
                in_single = !in_single;
                cur.push(ch);
            }
            '"' if !in_single => {
                in_double = !in_double;
                cur.push(ch);
            }
            '\\' if !in_single => {
                cur.push(ch);
                if let Some(next) = chars.next() {
                    cur.push(next);
                }
            }
            ';' | '\n' if !in_single && !in_double => {
                segments.push(std::mem::take(&mut cur));
            }
            '&' if !in_single && !in_double && chars.peek() == Some(&'&') => {
                chars.next();
                segments.push(std::mem::take(&mut cur));
            }
            '|' if !in_single && !in_double => {
                if chars.peek() == Some(&'|') {
                    chars.next();
                }
                segments.push(std::mem::take(&mut cur));
            }
            _ => cur.push(ch),
        }
    }
    if !cur.trim().is_empty() {
        segments.push(cur);
    }
    segments
}

fn leading_command_verb(segment: &str) -> String {
    let mut iter = segment.split_whitespace().peekable();
    while let Some(tok) = iter.next() {
        let clean = tok.trim_matches(|c| matches!(c, '(' | '{' | '!' | '"' | '\''));
        if clean.is_empty() {
            continue;
        }
        // Skip inline env assignments like `FOO=bar`
        if clean.contains('=') && !clean.starts_with('-') && !clean.starts_with("http") {
            continue;
        }
        let base = clean
            .rsplit(|c| c == '/' || c == '\\')
            .next()
            .unwrap_or(clean)
            .to_ascii_lowercase();
        let base = base.strip_suffix(".exe").unwrap_or(&base).to_string();
        if matches!(base.as_str(), "sudo" | "env" | "time" | "nice" | "nohup" | "command") {
            continue;
        }
        if base == "timeout" {
            // Skip duration argument after `timeout`
            let _ = iter.next();
            continue;
        }
        return base;
    }
    String::new()
}

fn is_pure_local_command_verb(verb: &str) -> bool {
    matches!(
        verb,
        "cd" | "pwd"
            | "ls"
            | "ll"
            | "la"
            | "dir"
            | "mkdir"
            | "rmdir"
            | "rm"
            | "cp"
            | "mv"
            | "touch"
            | "cat"
            | "head"
            | "tail"
            | "less"
            | "more"
            | "wc"
            | "sort"
            | "uniq"
            | "cut"
            | "tr"
            | "sed"
            | "awk"
            | "grep"
            | "egrep"
            | "fgrep"
            | "rg"
            | "fd"
            | "find"
            | "tree"
            | "stat"
            | "file"
            | "chmod"
            | "chown"
            | "ln"
            | "readlink"
            | "realpath"
            | "basename"
            | "dirname"
            | "echo"
            | "printf"
            | "export"
            | "unset"
            | "set"
            | "test"
            | "["
            | "true"
            | "false"
            | "jq"
            | "yq"
            | "base64"
            | "xxd"
            | "hexdump"
            | "strings"
            | "sha256sum"
            | "md5sum"
            | "tar"
            | "unzip"
            | "zip"
            | "gzip"
            | "gunzip"
            | "diff"
            | "patch"
            | "which"
            | "whereis"
            | "type"
            | "whoami"
            | "id"
            | "uname"
            | "ps"
            | "kill"
            | "pkill"
            | "printenv"
            | "cargo"
            | "rustc"
    )
}

fn is_network_or_script_command_verb(verb: &str) -> bool {
    matches!(
        verb,
        "curl"
            | "wget"
            | "httpx"
            | "http"
            | "xh"
            | "subfinder"
            | "amass"
            | "assetfinder"
            | "findomain"
            | "bbot"
            | "ffuf"
            | "feroxbuster"
            | "gobuster"
            | "dirsearch"
            | "nuclei"
            | "nmap"
            | "masscan"
            | "naabu"
            | "rustscan"
            | "sqlmap"
            | "nikto"
            | "wpscan"
            | "dalfox"
            | "katana"
            | "gau"
            | "waybackurls"
            | "dig"
            | "nslookup"
            | "host"
            | "whois"
            | "ping"
            | "traceroute"
            | "nc"
            | "ncat"
            | "netcat"
            | "socat"
            | "openssl"
            | "ssh"
            | "scp"
            | "rsync"
            | "ftp"
            | "telnet"
            | "tscanplus"
            | "ksubdomain"
            | "dnsx"
            | "tlsx"
            | "cdncheck"
            | "python"
            | "python3"
            | "node"
            | "deno"
            | "ruby"
            | "perl"
            | "php"
            | "go"
            | "pwsh"
            | "powershell"
            | "invoke-webrequest"
            | "invoke-restmethod"
            | "iwr"
            | "irm"
    )
}

fn looks_like_cli_domain_arg(token: &str) -> bool {
    if token.len() < 4
        || token.len() > 253
        || token.starts_with('-')
        || token.starts_with('/')
        || token.starts_with('.')
        || token.contains('/')
        || token.contains('\\')
        || token.contains('=')
    {
        return false;
    }
    let parts: Vec<&str> = token.split('.').collect();
    if parts.len() < 2 {
        return false;
    }
    let tld = parts.last().copied().unwrap_or("").to_ascii_lowercase();
    // Never misclassify common local source/config filenames as domains when there are only 2 labels
    if parts.len() == 2
        && matches!(
            tld.as_str(),
            "py" | "rs"
                | "ts"
                | "js"
                | "go"
                | "md"
                | "sh"
                | "txt"
                | "log"
                | "json"
                | "toml"
                | "yaml"
                | "yml"
                | "xml"
                | "html"
                | "css"
                | "csv"
                | "sql"
                | "db"
                | "lock"
                | "bak"
                | "tmp"
                | "zip"
                | "tar"
                | "gz"
                | "pdf"
                | "png"
                | "jpg"
                | "svg"
                | "exe"
                | "dll"
                | "so"
                | "elf"
                | "bin"
                | "apk"
                | "jar"
                | "pcap"
                | "cc"
        )
    {
        return false;
    }
    let common_tlds = [
        "com", "net", "org", "io", "cn", "gov", "edu", "co", "ai", "app", "dev", "me", "cc",
        "xyz", "top", "vip", "hk", "tw", "jp", "uk", "de", "fr", "ru", "sg", "cloud", "internal",
        "corp", "lan",
    ];
    common_tlds.contains(&tld.as_str()) && AssetNormalizer::normalize_domain(token).is_some()
}

/// Normalized asset item produced by batch importers (`scope.txt`, `httpx`, Burp XML, HAR).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportedAssetItem {
    pub asset_type: AssetType,
    pub canonical_key: String,
    pub display_name: String,
    pub parent_canonical_key: Option<String>,
    pub metadata_json: String,
}

/// Normalized HTTP traffic item produced by Burp XML / HAR importers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportedTrafficItem {
    pub asset_canonical_key: Option<String>,
    pub method: String,
    pub url: String,
    pub status_code: Option<i64>,
    pub request_raw: String,
    pub response_raw: String,
    pub sha256: String,
    pub source: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportedAssetBatch {
    pub nodes: Vec<ImportedAssetItem>,
    pub traffic: Vec<ImportedTrafficItem>,
}

/// Parses `scope.txt` / newline-delimited domains and URLs into normalized asset nodes.
pub fn parse_scope_txt(content: &str) -> ImportedAssetBatch {
    let mut batch = ImportedAssetBatch::default();
    let mut seen = BTreeSet::new();
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let cleaned = trimmed.trim_start_matches("*.").trim();
        if cleaned.starts_with("http://") || cleaned.starts_with("https://") {
            if let Some((site_url, host, port)) = AssetNormalizer::normalize_site(cleaned) {
                push_host_hierarchy(&mut batch.nodes, &mut seen, &host);
                let site_key = format!("site|{site_url}");
                if seen.insert(site_key.clone()) {
                    batch.nodes.push(ImportedAssetItem {
                        asset_type: AssetType::Site,
                        canonical_key: site_key,
                        display_name: site_url,
                        parent_canonical_key: Some(format!("subdomain|{host}")),
                        metadata_json: serde_json::json!({ "port": port }).to_string(),
                    });
                }
            }
        } else if let Some(host) = AssetNormalizer::normalize_domain(cleaned) {
            push_host_hierarchy(&mut batch.nodes, &mut seen, &host);
        }
    }
    batch
}

/// Parses `httpx -json` JSONL output into domains, sites, and fingerprints.
pub fn parse_httpx_jsonl(content: &str) -> ImportedAssetBatch {
    let mut batch = ImportedAssetBatch::default();
    let mut seen = BTreeSet::new();
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || !trimmed.starts_with('{') {
            continue;
        }
        let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) else {
            continue;
        };
        let url_str = val
            .get("url")
            .and_then(|v| v.as_str())
            .or_else(|| val.get("input").and_then(|v| v.as_str()))
            .unwrap_or("");
        if let Some((site_url, host, port)) = AssetNormalizer::normalize_site(url_str) {
            push_host_hierarchy(&mut batch.nodes, &mut seen, &host);
            let status_code = val.get("status_code").and_then(|v| v.as_i64());
            let title = val.get("title").and_then(|v| v.as_str()).unwrap_or("");
            let techs: Vec<String> = val
                .get("tech")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str().map(|s| s.to_string()))
                        .collect()
                })
                .unwrap_or_default();
            let site_key = format!("site|{site_url}");
            if seen.insert(site_key.clone()) {
                batch.nodes.push(ImportedAssetItem {
                    asset_type: AssetType::Site,
                    canonical_key: site_key.clone(),
                    display_name: site_url,
                    parent_canonical_key: Some(format!("subdomain|{host}")),
                    metadata_json: serde_json::json!({
                        "port": port,
                        "status_code": status_code,
                        "title": title,
                        "tech": techs,
                    })
                    .to_string(),
                });
            }
            for tech in techs {
                if let Some(fp_key) =
                    AssetNormalizer::canonical_key(AssetType::Fingerprint, &host, Some(&tech))
                {
                    if seen.insert(fp_key.clone()) {
                        batch.nodes.push(ImportedAssetItem {
                            asset_type: AssetType::Fingerprint,
                            canonical_key: fp_key,
                            display_name: tech,
                            parent_canonical_key: Some(site_key.clone()),
                            metadata_json: "{}".to_string(),
                        });
                    }
                }
            }
        }
    }
    batch
}

/// Parses Burp Suite exported XML items (`<items><item>...</item></items>`).
pub fn parse_burp_xml(content: &str) -> ImportedAssetBatch {
    let mut batch = ImportedAssetBatch::default();
    let mut seen = BTreeSet::new();
    let mut rest = content;
    while let Some(start) = rest.find("<item>") {
        let after_start = &rest[start + 6..];
        let Some(end) = after_start.find("</item>") else {
            break;
        };
        let item_xml = &after_start[..end];
        rest = &after_start[end + 7..];

        let url = extract_xml_tag_text(item_xml, "url").unwrap_or_default();
        let method = extract_xml_tag_text(item_xml, "method").unwrap_or_else(|| "GET".to_string());
        let status_code = extract_xml_tag_text(item_xml, "status").and_then(|s| s.parse::<i64>().ok());
        let request_raw = extract_xml_tag_maybe_base64(item_xml, "request").unwrap_or_default();
        let response_raw = extract_xml_tag_maybe_base64(item_xml, "response").unwrap_or_default();

        if url.is_empty() {
            continue;
        }
        let ep_key = push_url_hierarchy(&mut batch.nodes, &mut seen, &url, &method, status_code);
        let digest = sha256_hex(format!("{method}|{url}|{request_raw}|{response_raw}").as_bytes());
        batch.traffic.push(ImportedTrafficItem {
            asset_canonical_key: ep_key,
            method: method.to_ascii_uppercase(),
            url,
            status_code,
            request_raw,
            response_raw,
            sha256: digest,
            source: "burp_import".to_string(),
        });
    }
    batch
}

/// Parses standard HAR 1.2 JSON captures (`log.entries[]`).
pub fn parse_har_json(content: &str) -> ImportedAssetBatch {
    let mut batch = ImportedAssetBatch::default();
    let mut seen = BTreeSet::new();
    let Ok(root) = serde_json::from_str::<serde_json::Value>(content) else {
        return batch;
    };
    let Some(entries) = root
        .get("log")
        .and_then(|l| l.get("entries"))
        .and_then(|e| e.as_array())
    else {
        return batch;
    };

    for entry in entries {
        let req = entry.get("request");
        let resp = entry.get("response");
        let url = req
            .and_then(|r| r.get("url"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if url.is_empty() {
            continue;
        }
        let method = req
            .and_then(|r| r.get("method"))
            .and_then(|v| v.as_str())
            .unwrap_or("GET")
            .to_ascii_uppercase();
        let status_code = resp
            .and_then(|r| r.get("status"))
            .and_then(|v| v.as_i64());

        let mut req_raw = format!("{method} {url} HTTP/1.1\r\n");
        if let Some(headers) = req.and_then(|r| r.get("headers")).and_then(|h| h.as_array()) {
            for h in headers {
                if let (Some(n), Some(v)) = (
                    h.get("name").and_then(|x| x.as_str()),
                    h.get("value").and_then(|x| x.as_str()),
                ) {
                    req_raw.push_str(&format!("{n}: {v}\r\n"));
                }
            }
        }
        req_raw.push_str("\r\n");
        if let Some(body) = req
            .and_then(|r| r.get("postData"))
            .and_then(|p| p.get("text"))
            .and_then(|v| v.as_str())
        {
            req_raw.push_str(body);
        }

        let mut resp_raw = format!("HTTP/1.1 {}\r\n", status_code.unwrap_or(0));
        if let Some(headers) = resp.and_then(|r| r.get("headers")).and_then(|h| h.as_array()) {
            for h in headers {
                if let (Some(n), Some(v)) = (
                    h.get("name").and_then(|x| x.as_str()),
                    h.get("value").and_then(|x| x.as_str()),
                ) {
                    resp_raw.push_str(&format!("{n}: {v}\r\n"));
                }
            }
        }
        resp_raw.push_str("\r\n");
        if let Some(text) = resp
            .and_then(|r| r.get("content"))
            .and_then(|c| c.get("text"))
            .and_then(|v| v.as_str())
        {
            resp_raw.push_str(text);
        }

        let ep_key = push_url_hierarchy(&mut batch.nodes, &mut seen, &url, &method, status_code);
        let digest = sha256_hex(format!("{method}|{url}|{req_raw}|{resp_raw}").as_bytes());
        batch.traffic.push(ImportedTrafficItem {
            asset_canonical_key: ep_key,
            method,
            url,
            status_code,
            request_raw: req_raw,
            response_raw: resp_raw,
            sha256: digest,
            source: "har_import".to_string(),
        });
    }
    batch
}

fn push_host_hierarchy(
    nodes: &mut Vec<ImportedAssetItem>,
    seen: &mut BTreeSet<String>,
    host: &str,
) {
    let root = AssetNormalizer::extract_root_domain(host);
    let root_key = format!("root_domain|{root}");
    if seen.insert(root_key.clone()) {
        nodes.push(ImportedAssetItem {
            asset_type: AssetType::RootDomain,
            canonical_key: root_key.clone(),
            display_name: root.clone(),
            parent_canonical_key: None,
            metadata_json: "{}".to_string(),
        });
    }
    let sub_key = format!("subdomain|{host}");
    if seen.insert(sub_key.clone()) {
        nodes.push(ImportedAssetItem {
            asset_type: AssetType::Subdomain,
            canonical_key: sub_key,
            display_name: host.to_string(),
            parent_canonical_key: Some(root_key),
            metadata_json: "{}".to_string(),
        });
    }
}

fn push_url_hierarchy(
    nodes: &mut Vec<ImportedAssetItem>,
    seen: &mut BTreeSet<String>,
    url: &str,
    method: &str,
    status_code: Option<i64>,
) -> Option<String> {
    let (site_url, host, port) = AssetNormalizer::normalize_site(url)?;
    push_host_hierarchy(nodes, seen, &host);
    let site_key = format!("site|{site_url}");
    if seen.insert(site_key.clone()) {
        nodes.push(ImportedAssetItem {
            asset_type: AssetType::Site,
            canonical_key: site_key.clone(),
            display_name: site_url,
            parent_canonical_key: Some(format!("subdomain|{host}")),
            metadata_json: serde_json::json!({ "port": port }).to_string(),
        });
    }
    let (_, path, params) = AssetNormalizer::parse_url_parts(url)?;
    let ep_key = AssetNormalizer::canonical_key(AssetType::Endpoint, url, Some(method))?;
    if seen.insert(ep_key.clone()) {
        nodes.push(ImportedAssetItem {
            asset_type: AssetType::Endpoint,
            canonical_key: ep_key.clone(),
            display_name: format!("{} {}", method.to_ascii_uppercase(), path),
            parent_canonical_key: Some(site_key),
            metadata_json: serde_json::json!({
                "method": method.to_ascii_uppercase(),
                "path": path,
                "status_code": status_code,
            })
            .to_string(),
        });
    }
    for param in params {
        if let Some(p_key) = AssetNormalizer::canonical_key(
            AssetType::Parameter,
            &format!("{host}{path}"),
            Some(&param),
        ) {
            if seen.insert(p_key.clone()) {
                nodes.push(ImportedAssetItem {
                    asset_type: AssetType::Parameter,
                    canonical_key: p_key,
                    display_name: param,
                    parent_canonical_key: Some(ep_key.clone()),
                    metadata_json: "{}".to_string(),
                });
            }
        }
    }
    Some(ep_key)
}

fn extract_xml_tag_text(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let start = xml.find(&open)?;
    let after_open = &xml[start + open.len()..];
    let gt = after_open.find('>')?;
    let content_start = &after_open[gt + 1..];
    let end = content_start.find(&close)?;
    let raw = content_start[..end].trim();
    Some(strip_cdata(raw))
}

fn extract_xml_tag_maybe_base64(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let start = xml.find(&open)?;
    let after_open = &xml[start + open.len()..];
    let gt = after_open.find('>')?;
    let attrs = &after_open[..gt];
    let is_b64 = attrs.contains("base64=\"true\"") || attrs.contains("base64='true'");
    let content_start = &after_open[gt + 1..];
    let end = content_start.find(&close)?;
    let raw = strip_cdata(content_start[..end].trim());
    if is_b64 {
        decode_base64_lossy(&raw)
    } else {
        Some(raw)
    }
}

fn strip_cdata(raw: &str) -> String {
    if let Some(rest) = raw.strip_prefix("<![CDATA[") {
        if let Some(inner) = rest.strip_suffix("]]>") {
            return inner.to_string();
        }
    }
    raw.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
        .replace("&quot;", "\"")
}

fn decode_base64_lossy(input: &str) -> Option<String> {
    fn val(b: u8) -> Option<u8> {
        match b {
            b'A'..=b'Z' => Some(b - b'A'),
            b'a'..=b'z' => Some(b - b'a' + 26),
            b'0'..=b'9' => Some(b - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let clean: Vec<u8> = input
        .bytes()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    let mut out = Vec::with_capacity(clean.len() * 3 / 4);
    let mut buf: u32 = 0;
    let mut bits: u8 = 0;
    for b in clean {
        if b == b'=' {
            break;
        }
        let v = val(b)?;
        buf = (buf << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xff) as u8);
        }
    }
    Some(String::from_utf8_lossy(&out).to_string())
}

#[cfg(test)]
mod v073_scope_guard_tests {
    use super::*;

    #[test]
    fn scope_guard_allows_local_cd_and_files_when_empty_and_blocks_real_egress() {
        let empty = ScopeGuard::from_markdown(ProjectMode::Src.default_scope_template("B站SRC").as_str());
        assert!(empty.config.in_scope_hosts.is_empty());

        // Local directory navigation & local script names must NEVER false-positive
        assert!(empty
            .check_command(ProjectMode::Src, "cd /tmp/handler-test/bsrc && ls -la")
            .is_allowed());
        assert!(empty
            .check_command(ProjectMode::Src, "cd /tmp/handler-test/my.app && cat config.io report.md")
            .is_allowed());
        assert!(empty
            .check_command(ProjectMode::Src, "python3 scripts/audit_helper.py bundle.js")
            .is_allowed());

        // Real outbound URLs and network tool targets MUST still be strictly blocked
        assert!(!empty
            .check_command(ProjectMode::Src, "cd /tmp/handler-test/bsrc && curl -s https://api.bilibili.com/")
            .is_allowed());
        assert!(!empty
            .check_command(ProjectMode::Src, "httpx -u api.bilibili.com")
            .is_allowed());
    }

    #[test]
    fn scope_guard_merges_extra_rules_and_respects_out_of_scope() {
        let md = "# Scope\n## Out-of-Scope\npay.example.com\n";
        let g = ScopeGuard::from_markdown_with_extra_rules(
            md,
            &["*.example.com".to_string(), "pay.example.com".to_string()],
        );
        assert!(g.check_target(ProjectMode::Src, "https://api.example.com/v1").is_allowed());
        assert!(!g.check_target(ProjectMode::Src, "https://pay.example.com/checkout").is_allowed());
    }
}
