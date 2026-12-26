//! M7: ARTEX-style Enterprise `ScopeParser` for `新增企业` auto-attribution & `:6521` ScopeGuard sync.
//! Rules:
//! - Recognizes `domain`, `ip`, `cidr`, `icp`, and `keyword` lines.
//! - `domain`, `ip`, `cidr`, `icp` automatically claim matching assets & sync to `:6521` ScopeGuard.
//! - `keyword` (company name / brand keywords) is STRICTLY agent hint only and NEVER auto-claims assets.

use std::net::IpAddr;

use regex::Regex;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScopeRuleKind {
    Domain,
    Ip,
    Cidr,
    Icp,
    Keyword,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParsedScopeRule {
    pub kind: ScopeRuleKind,
    pub normalized: String,
    pub raw: String,
    pub auto_claim_assets: bool,
    pub sync_egress_guard: bool,
    pub agent_hint_only: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ScopeParseResult {
    pub rules: Vec<ParsedScopeRule>,
    pub auto_claim_rules: Vec<ParsedScopeRule>,
    pub agent_hint_keywords: Vec<String>,
}

fn looks_like_icp(s: &str) -> bool {
    let re = Regex::new(r"(?i)(?:ICP备|网安备|京|沪|粤|浙|苏|川|渝|鲁|鄂|闽|湘|皖|陕|辽|冀|豫|赣|津|吉|黑|晋|桂|琼|贵|云|藏|甘|青|宁|新|蒙)[A-Za-z0-9\-\u{4E00}-\u{9FFF}]*ICP备?\d{6,10}号?(?:-\d+)?").unwrap();
    re.is_match(s) || (s.to_ascii_uppercase().contains("ICP") && s.chars().any(|c| c.is_ascii_digit()))
}

fn looks_like_cidr(s: &str) -> bool {
    let Some((ip_part, prefix_part)) = s.split_once('/') else {
        return false;
    };
    let Ok(ip) = ip_part.trim().parse::<IpAddr>() else {
        return false;
    };
    let Ok(prefix) = prefix_part.trim().parse::<u8>() else {
        return false;
    };
    match ip {
        IpAddr::V4(_) => prefix <= 32,
        IpAddr::V6(_) => prefix <= 128,
    }
}

fn normalize_domain(raw: &str) -> Option<String> {
    let mut s = raw.trim().to_ascii_lowercase();
    if let Some(rest) = s.strip_prefix("http://").or_else(|| s.strip_prefix("https://")) {
        s = rest.split('/').next().unwrap_or("").to_string();
    }
    if let Some((host, _)) = s.split_once(':') {
        s = host.to_string();
    }
    s = s.trim_start_matches("*.").trim_end_matches('.').to_string();
    if s.is_empty() || !s.contains('.') || s.contains(' ') {
        return None;
    }
    let valid = s
        .split('.')
        .all(|lbl| !lbl.is_empty() && lbl.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'));
    let tld_ok = s
        .rsplit('.')
        .next()
        .map(|tld| tld.len() >= 2 && tld.chars().all(|c| c.is_ascii_alphabetic()))
        .unwrap_or(false);
    if valid && tld_ok {
        Some(s)
    } else {
        None
    }
}

pub fn parse_company_scope_lines(raw_text: &str) -> ScopeParseResult {
    let mut out = ScopeParseResult::default();
    for line in raw_text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let rule = if looks_like_cidr(trimmed) {
            ParsedScopeRule {
                kind: ScopeRuleKind::Cidr,
                normalized: trimmed.to_string(),
                raw: trimmed.to_string(),
                auto_claim_assets: true,
                sync_egress_guard: true,
                agent_hint_only: false,
            }
        } else if trimmed.parse::<IpAddr>().is_ok() {
            ParsedScopeRule {
                kind: ScopeRuleKind::Ip,
                normalized: trimmed.to_string(),
                raw: trimmed.to_string(),
                auto_claim_assets: true,
                sync_egress_guard: true,
                agent_hint_only: false,
            }
        } else if looks_like_icp(trimmed) {
            ParsedScopeRule {
                kind: ScopeRuleKind::Icp,
                normalized: trimmed.to_string(),
                raw: trimmed.to_string(),
                auto_claim_assets: true,
                sync_egress_guard: false,
                agent_hint_only: false,
            }
        } else if let Some(dom) = normalize_domain(trimmed) {
            ParsedScopeRule {
                kind: ScopeRuleKind::Domain,
                normalized: dom,
                raw: trimmed.to_string(),
                auto_claim_assets: true,
                sync_egress_guard: true,
                agent_hint_only: false,
            }
        } else {
            ParsedScopeRule {
                kind: ScopeRuleKind::Keyword,
                normalized: trimmed.to_string(),
                raw: trimmed.to_string(),
                auto_claim_assets: false,
                sync_egress_guard: false,
                agent_hint_only: true,
            }
        };

        if rule.agent_hint_only {
            out.agent_hint_keywords.push(rule.normalized.clone());
        } else {
            out.auto_claim_rules.push(rule.clone());
        }
        out.rules.push(rule);
    }
    out
}

/// Checks whether a candidate domain or IP matches any auto-claim rule (ignoring `Keyword` hints).
pub fn rule_claims_target(rule: &ParsedScopeRule, target: &str) -> bool {
    if !rule.auto_claim_assets {
        return false;
    }
    let t = target.trim().to_ascii_lowercase();
    match rule.kind {
        ScopeRuleKind::Domain => t == rule.normalized || t.ends_with(&format!(".{}", rule.normalized)),
        ScopeRuleKind::Ip => t == rule.normalized,
        ScopeRuleKind::Icp => t.contains(&rule.normalized.to_ascii_lowercase()),
        ScopeRuleKind::Cidr => {
            let (Ok(ip), Some((net_s, bits_s))) = (t.parse::<IpAddr>(), rule.normalized.split_once('/')) else {
                return false;
            };
            let (Ok(net_ip), Ok(bits)) = (net_s.parse::<IpAddr>(), bits_s.parse::<u32>()) else {
                return false;
            };
            match (ip, net_ip) {
                (IpAddr::V4(a), IpAddr::V4(b)) => {
                    let mask = if bits == 0 { 0 } else { !0u32 << (32 - bits.min(32)) };
                    (u32::from(a) & mask) == (u32::from(b) & mask)
                }
                (IpAddr::V6(a), IpAddr::V6(b)) => {
                    let mask = if bits == 0 { 0 } else { !0u128 << (128 - bits.min(128)) };
                    (u128::from(a) & mask) == (u128::from(b) & mask)
                }
                _ => false,
            }
        }
        ScopeRuleKind::Keyword => false,
    }
}
