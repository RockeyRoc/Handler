//! L3: Zero-Turn Deterministic Enrichers (<5ms), Agentic Plan Caching & Zombie Asset Demotion (v0.8.0).
//!
//! Appends concise `[AUTO-HINT]` lines to tool observations in 0 extra LLM turns:
//! 1. `BannerCveEnricher`: software version banners -> CVE/default-credential advisory hints
//! 2. `HttpArtifactEnricher`: auto-decodes JWT tokens (`alg`, `sub`, `role`, `alg:none` warning) &
//!    fingerprints web frameworks (Flask/Werkzeug, Spring, Express, Next.js, Django)
//! 3. `BinaryQuickTriageEnricher`: detects ELF/PE binary paths & security protection cues (`NX`/`PIE`/`Canary`)
//! Plus:
//! - `AgenticPlanCache`: memoizes JEV-verified script templates as parameterized Macro-Tools
//! - `AssetHitTracker`: tracks skill & MCP hit rates and auto-demotes chronic zero-hit zombie assets to cold index

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use base64::Engine as _;
use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::cve_auto_hint::global_cve_auto_hint;

/// Output of running the full `< 5ms` L3 Zero-Turn Enricher chain.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EnrichmentResult {
    pub hints: Vec<String>,
    pub elapsed_us: u64,
}

impl EnrichmentResult {
    pub fn format_block(&self) -> Option<String> {
        if self.hints.is_empty() {
            return None;
        }
        Some(self.hints.join("\n"))
    }
}

/// Deterministic `< 5ms` zero-turn post-observation enricher chain.
pub struct ZeroTurnEnricherChain;

impl ZeroTurnEnricherChain {
    /// Runs `BannerCveEnricher`, `HttpArtifactEnricher`, and `BinaryQuickTriageEnricher` on `observation`.
    pub fn enrich(observation: &str) -> EnrichmentResult {
        let t0 = Instant::now();
        let mut hints: Vec<String> = Vec::new();

        // Cap scan window to 32 KB to guarantee < 5ms latency unconditionally.
        let window = if observation.len() > 32 * 1024 {
            let mut cut = 32 * 1024;
            while cut > 0 && !observation.is_char_boundary(cut) {
                cut -= 1;
            }
            &observation[..cut]
        } else {
            observation
        };

        // 1. BannerCveEnricher
        let cve_lines = global_cve_auto_hint().build_hint_lines(window, |banner| {
            vec![format!(
                "[AUTO-HINT][CVE] 检测到 {} — 建议核查已知漏洞公告与默认配置基线 (`cve_search_latest(\"{}\")`)。",
                banner.display_label(),
                banner.display_label()
            )]
        });
        for ln in cve_lines {
            if hints.len() < 6 {
                hints.push(ln);
            }
        }

        // 2. HttpArtifactEnricher (JWT auto-decode + web framework cues)
        if let Some(jwt_hint) = decode_first_jwt_hint(window) {
            hints.push(jwt_hint);
        }
        if let Some(fw_hint) = detect_http_framework_hint(window) {
            hints.push(fw_hint);
        }

        // 3. BinaryQuickTriageEnricher (ELF / PE paths + protection cues)
        if let Some(bin_hint) = detect_binary_triage_hint(window) {
            hints.push(bin_hint);
        }

        // 4. SrcSurfaceEnricher (zero-turn passive surface & header security cues)
        for src_hint in detect_src_surface_hints(window) {
            if hints.len() < 9 {
                hints.push(src_hint);
            }
        }

        EnrichmentResult {
            hints,
            elapsed_us: t0.elapsed().as_micros() as u64,
        }
    }
}

fn decode_first_jwt_hint(text: &str) -> Option<String> {
    static JWT_RE: OnceLock<Regex> = OnceLock::new();
    let re = JWT_RE.get_or_init(|| {
        Regex::new(r"\b(eyJ[A-Za-z0-9_-]{6,})\.(eyJ[A-Za-z0-9_-]{6,})\.([A-Za-z0-9_-]*)")
            .expect("valid jwt regex")
    });
    let caps = re.captures(text)?;
    let header_b64 = caps.get(1)?.as_str();
    let payload_b64 = caps.get(2)?.as_str();
    let sig = caps.get(3).map(|m| m.as_str()).unwrap_or("");

    let header_bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(header_b64)
        .ok()?;
    let payload_bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(payload_b64)
        .ok()?;
    let header_str = String::from_utf8(header_bytes).ok()?;
    let payload_str = String::from_utf8(payload_bytes).ok()?;

    let mut flags = Vec::new();
    if header_str.to_ascii_lowercase().contains("\"none\"") || sig.is_empty() {
        flags.push("EMPTY_OR_NONE_ALG");
    }
    if header_str.contains("HS256") {
        flags.push("HS256_WEAK_SECRET_CANDIDATE");
    }
    let tag = if flags.is_empty() {
        String::new()
    } else {
        format!(" [{}]", flags.join(","))
    };
    let h_trim: String = header_str.chars().take(100).collect();
    let p_trim: String = payload_str.chars().take(160).collect();
    Some(format!(
        "[AUTO-HINT][JWT] 自动解码 header={h_trim} payload={p_trim}{tag}"
    ))
}

fn detect_http_framework_hint(text: &str) -> Option<String> {
    let low = text.to_ascii_lowercase();
    if low.contains("werkzeug") || low.contains("flask") {
        return Some(
            "[AUTO-HINT][HTTP] 识别到 Flask/Werkzeug 栈 — 优先检查 `/console` 调试器、Jinja2 SSTI 与弱 `SECRET_KEY` cookie 伪造。".to_string(),
        );
    }
    if low.contains("x-powered-by: express") || low.contains("x-powered-by: next.js") {
        return Some(
            "[AUTO-HINT][HTTP] 识别到 Node/Express/Next.js 栈 — 关注原型链污染、中间件鉴权绕过与 SSRF。".to_string(),
        );
    }
    if low.contains("whitelabel error page") || low.contains("spring") {
        return Some(
            "[AUTO-HINT][HTTP] 识别到 Spring Boot 栈 — 优先排查 `/actuator/*` 端点、SpEL 注入与反序列化入口。".to_string(),
        );
    }
    None
}

fn detect_binary_triage_hint(text: &str) -> Option<String> {
    static ELF_RE: OnceLock<Regex> = OnceLock::new();
    let elf_re = ELF_RE.get_or_init(|| {
        Regex::new(
            r"(?i)(ELF\s+(?:64|32)-bit|[\w./\\-]+\.(?:elf|bin|so)|checksec|RELRO|No canary|NX disabled|No PIE)",
        )
        .expect("valid binary triage regex")
    });
    if !elf_re.is_match(text) {
        return None;
    }
    let mut cues = Vec::new();
    let low = text.to_ascii_lowercase();
    if low.contains("no canary") {
        cues.push("No Canary(栈溢出友好)");
    }
    if low.contains("nx disabled") {
        cues.push("NX Disabled(可写可执行栈)");
    }
    if low.contains("no pie") {
        cues.push("No PIE(固定代码段地址)");
    }
    if cues.is_empty() {
        cues.push("建议使用 `h.re.info()` / `h.re.strings()` / `h.re.symbols()` 快速定位主校验逻辑");
    }
    Some(format!(
        "[AUTO-HINT][BINARY] 检测到二进制目标 — {}",
        cues.join(" · ")
    ))
}

fn detect_src_surface_hints(text: &str) -> Vec<String> {
    let low = text.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut cues: Vec<&str> = Vec::new();

    if low.contains("access-control-allow-credentials: true")
        && (low.contains("access-control-allow-origin: *")
            || low.contains("access-control-allow-origin: null")
            || low.contains("access-control-allow-origin: http"))
    {
        cues.push("CORS 带凭证跨域配置（建议核查 Origin 白名单校验与 Vary: Origin）");
    }
    if low.contains(".js.map") || low.contains("sourcemap") || low.contains("source-map") {
        cues.push("发现 SourceMap 线索（建议用 `h.src.harvest_js` 还原源码路由与参数）");
    }
    if low.contains("/graphql") || low.contains("__schema") || low.contains("introspection") {
        cues.push("发现 GraphQL 端点线索（建议核查 Schema Introspection 与字段级权限）");
    }
    if low.contains("swagger") || low.contains("openapi") || low.contains("/v3/api-docs") || low.contains("/v2/api-docs") {
        cues.push("发现 OpenAPI/Swagger 文档端点（建议批量导入覆盖前沿 `src_frontier_record`）");
    }
    if low.contains("set-cookie:") && !low.contains("httponly") {
        cues.push("响应 Cookie 缺少 HttpOnly 属性");
    }
    if low.contains("cache-control: public") && (low.contains("email") || low.contains("phone") || low.contains("token") || low.contains("uid")) {
        cues.push("含用户字段响应标记了 `Cache-Control: public`（建议核查缓存隔离策略）");
    }

    if !cues.is_empty() {
        out.push(format!(
            "[AUTO-HINT][SRC] 攻击面线索: {}",
            cues.into_iter().take(3).collect::<Vec<_>>().join(" | ")
        ));
    }
    out
}

/// Parameterized Macro-Tool cached from a JEV-verified exploitation/probe script.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CachedMacroTool {
    pub id: String,
    pub paradigm: String,
    pub signature: String,
    pub template_code: String,
    pub hit_count: u64,
    pub verified_by_jev: bool,
}

/// L3 Agentic Plan Cache storing JEV-verified macro-tools for instant reuse.
#[derive(Default)]
pub struct AgenticPlanCache {
    entries: Mutex<HashMap<String, CachedMacroTool>>,
}

impl AgenticPlanCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a macro-tool ONLY if verified by JEV (`verified_by_jev == true`).
    pub fn register_verified(
        &self,
        paradigm: &str,
        signature: &str,
        template_code: &str,
        verified_by_jev: bool,
    ) -> Option<CachedMacroTool> {
        if !verified_by_jev {
            return None;
        }
        let key = format!(
            "{}:{}",
            paradigm.trim().to_ascii_lowercase(),
            signature.trim().to_ascii_lowercase()
        );
        let item = CachedMacroTool {
            id: format!("macro_{}", key.replace(':', "_")),
            paradigm: paradigm.to_string(),
            signature: signature.to_string(),
            template_code: template_code.to_string(),
            hit_count: 0,
            verified_by_jev: true,
        };
        if let Ok(mut guard) = self.entries.lock() {
            guard.insert(key, item.clone());
        }
        Some(item)
    }

    pub fn lookup(&self, paradigm: &str, signature: &str) -> Option<CachedMacroTool> {
        let key = format!(
            "{}:{}",
            paradigm.trim().to_ascii_lowercase(),
            signature.trim().to_ascii_lowercase()
        );
        let mut guard = self.entries.lock().ok()?;
        let entry = guard.get_mut(&key)?;
        entry.hit_count += 1;
        Some(entry.clone())
    }
}

/// Tracks Skill & MCP asset hit rate and evidence conversion, auto-demoting zero-hit zombies.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssetUsageRecord {
    pub asset_id: String,
    pub kind: String, // "skill" | "mcp_tool"
    pub invocations: u64,
    pub evidence_conversions: u64,
    pub cold_demoted: bool,
}

#[derive(Default)]
pub struct AssetHitTracker {
    records: Mutex<HashMap<String, AssetUsageRecord>>,
}

impl AssetHitTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register_asset(&self, asset_id: &str, kind: &str) {
        if let Ok(mut guard) = self.records.lock() {
            guard
                .entry(asset_id.to_string())
                .or_insert_with(|| AssetUsageRecord {
                    asset_id: asset_id.to_string(),
                    kind: kind.to_string(),
                    invocations: 0,
                    evidence_conversions: 0,
                    cold_demoted: false,
                });
        }
    }

    pub fn record_hit(&self, asset_id: &str, produced_evidence: bool) {
        if let Ok(mut guard) = self.records.lock() {
            if let Some(rec) = guard.get_mut(asset_id) {
                rec.invocations += 1;
                if produced_evidence {
                    rec.evidence_conversions += 1;
                }
                rec.cold_demoted = false;
            }
        }
    }

    /// Demotes all assets with `0` invocations to cold index to reduce routing noise.
    pub fn demote_zombies(&self) -> Vec<String> {
        let mut demoted = Vec::new();
        if let Ok(mut guard) = self.records.lock() {
            for rec in guard.values_mut() {
                if rec.invocations == 0 {
                    rec.cold_demoted = true;
                    demoted.push(rec.asset_id.clone());
                }
            }
        }
        demoted.sort();
        demoted
    }
}
