use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::assets::{AssetNormalizer, VulnSeverity};
use crate::error::{CoreError, CoreResult};

/// SRC business asset importance tier (`L0` Core -> `L3` Other).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum BusinessTier {
    L0,
    L1,
    L2,
    L3,
}

impl Default for BusinessTier {
    fn default() -> Self {
        Self::L2
    }
}

impl BusinessTier {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::L0 => "L0",
            Self::L1 => "L1",
            Self::L2 => "L2",
            Self::L3 => "L3",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_uppercase().as_str() {
            "L0" | "CORE" | "核心" | "核心业务" | "一级" => Some(Self::L0),
            "L1" | "IMPORTANT" | "重要" | "重要业务" | "二级" => Some(Self::L1),
            "L2" | "GENERAL" | "NORMAL" | "一般" | "一般业务" | "三级" => Some(Self::L2),
            "L3" | "OTHER" | "EDGE" | "其他" | "边缘" | "四级" => Some(Self::L3),
            _ => None,
        }
    }

    pub fn label_zh(&self) -> &'static str {
        match self {
            Self::L0 => "L0 核心",
            Self::L1 => "L1 重要",
            Self::L2 => "L2 一般",
            Self::L3 => "L3 其他",
        }
    }
}

/// Business tier definitions inside `policy.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BusinessTiers {
    #[serde(rename = "L0", default)]
    pub l0: Vec<String>,
    #[serde(rename = "L1", default)]
    pub l1: Vec<String>,
    #[serde(rename = "L2", default)]
    pub l2: Vec<String>,
    #[serde(rename = "L3", default)]
    pub l3: Vec<String>,
}

/// Severity rubric definitions inside `policy.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeverityRubric {
    #[serde(default)]
    pub critical: Vec<String>,
    #[serde(default)]
    pub high: Vec<String>,
    #[serde(default)]
    pub medium: Vec<String>,
    #[serde(default)]
    pub low: Vec<String>,
    #[serde(default)]
    pub ignore: Vec<String>,
}

/// Final SRC grading level produced by matching a finding against `ScoringPolicy`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PolicySeverity {
    Critical,
    High,
    Medium,
    Low,
    Ignore,
}

impl PolicySeverity {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Critical => "critical",
            Self::High => "high",
            Self::Medium => "medium",
            Self::Low => "low",
            Self::Ignore => "ignore",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "critical" | "严重" | "p0" | "p1" => Some(Self::Critical),
            "high" | "高危" | "高" | "p2" => Some(Self::High),
            "medium" | "中危" | "中" | "p3" => Some(Self::Medium),
            "low" | "低危" | "低" | "p4" => Some(Self::Low),
            "ignore" | "ignored" | "忽略" | "不收" | "不计分" => Some(Self::Ignore),
            _ => None,
        }
    }

    pub fn label_zh(&self) -> &'static str {
        match self {
            Self::Critical => "严重",
            Self::High => "高危",
            Self::Medium => "中危",
            Self::Low => "低危",
            Self::Ignore => "忽略",
        }
    }

    pub fn to_vuln_severity(&self) -> Option<VulnSeverity> {
        match self {
            Self::Critical => Some(VulnSeverity::Critical),
            Self::High => Some(VulnSeverity::High),
            Self::Medium => Some(VulnSeverity::Medium),
            Self::Low => Some(VulnSeverity::Low),
            Self::Ignore => Some(VulnSeverity::Ignore),
        }
    }
}

/// Structured project-level SRC scoring & redline policy persisted at `<project_root>/policy.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScoringPolicy {
    pub program_name: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub authorized_scope: Vec<String>,
    #[serde(default)]
    pub business_tiers: BusinessTiers,
    #[serde(default)]
    pub severity_rubric: SeverityRubric,
    #[serde(default)]
    pub dedup_rules: Vec<String>,
    #[serde(default)]
    pub prohibited_actions: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
}

/// Result of deterministic JEV grading against a project `ScoringPolicy`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyGradeMatch {
    pub severity: PolicySeverity,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub business_tier: Option<BusinessTier>,
    pub matched_clause: String,
    pub is_ignored: bool,
}

/// Deterministic redline block emitted when a command or action violates `ScoringPolicy.prohibited_actions`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProhibitedActionHit {
    pub rule_id: String,
    pub matched_policy_clause: String,
    pub reason: String,
}

/// Validation result for the SRC report `漏洞简述` field (forbidding URLs & exploit payloads).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SrcSummaryValidation {
    pub valid: bool,
    pub violations: Vec<SrcSummaryViolation>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SrcSummaryViolation {
    pub kind: String,
    pub excerpt: String,
    pub reason: String,
}

impl ScoringPolicy {
    pub fn from_json_str(raw: &str) -> CoreResult<Self> {
        serde_json::from_str(raw)
            .map_err(|e| CoreError::InvalidConfig(format!("invalid policy.json: {e}")))
    }

    pub fn to_json_pretty(&self) -> CoreResult<String> {
        serde_json::to_string_pretty(self)
            .map_err(|e| CoreError::InvalidConfig(format!("failed to serialize policy.json: {e}")))
    }

    pub fn load_from_path(path: &Path) -> CoreResult<Self> {
        let raw = fs::read_to_string(path).map_err(|source| CoreError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        Self::from_json_str(&raw)
    }

    pub fn save_to_path(&self, path: &Path) -> CoreResult<()> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent).map_err(|source| CoreError::Io {
                    path: parent.to_path_buf(),
                    source,
                })?;
            }
        }
        let body = self.to_json_pretty()?;
        fs::write(path, body).map_err(|source| CoreError::Io {
            path: path.to_path_buf(),
            source,
        })
    }

    /// Builds a concise, <= `max_tokens` (typically 150) redline summary injected into the main
    /// Agent system prompt so it adheres to Proof-of-Existence boundaries with minimal token tax.
    pub fn build_redline_summary(&self, max_tokens: usize) -> String {
        let budget = max_tokens.max(32);
        let title = if self.program_name.trim().is_empty() {
            "SRC 项目红线 (Proof-of-Existence)".to_string()
        } else if self.version.trim().is_empty() {
            format!("{} 红线 (测到即止)", self.program_name.trim())
        } else {
            format!("{} v{} 红线 (测到即止)", self.program_name.trim(), self.version.trim())
        };

        let mut lines = vec![format!("[SRC Policy] {title}")];
        if !self.authorized_scope.is_empty() {
            let scope_preview = self
                .authorized_scope
                .iter()
                .take(4)
                .cloned()
                .collect::<Vec<_>>()
                .join(", ");
            lines.push(format!("- 授权域: {scope_preview}"));
        }

        let redlines: Vec<String> = if !self.prohibited_actions.is_empty() {
            self.prohibited_actions.clone()
        } else {
            vec![
                "SQLi禁拖库/禁写操作自动化".to_string(),
                "越权验证<=5条真实数据".to_string(),
                "RCE禁传webshell/反弹shell".to_string(),
                "禁内网扫描/横向/提权/DoS".to_string(),
            ]
        };

        for item in redlines {
            let candidate = format!("- 禁测: {}", compact_clause(&item, 42));
            let tentative = format!("{}\n{candidate}", lines.join("\n"));
            if estimate_tokens(&tentative) <= budget {
                lines.push(candidate);
            } else {
                break;
            }
        }

        if !self.severity_rubric.ignore.is_empty() {
            let ignores = self
                .severity_rubric
                .ignore
                .iter()
                .take(3)
                .map(|s| compact_clause(s, 18))
                .collect::<Vec<_>>()
                .join(" / ");
            let candidate = format!("- 不收(Ignore): {ignores}");
            let tentative = format!("{}\n{candidate}", lines.join("\n"));
            if estimate_tokens(&tentative) <= budget {
                lines.push(candidate);
            }
        }

        let mut out = lines.join("\n");
        while estimate_tokens(&out) > budget && out.chars().count() > 16 {
            out.pop();
        }
        out
    }

    /// Matches a target URL/domain/business description against `business_tiers` (`L0`..`L3`).
    pub fn match_business_tier(&self, target_or_business: &str) -> Option<(BusinessTier, String)> {
        let low = target_or_business.to_ascii_lowercase();
        for (tier, items) in [
            (BusinessTier::L0, &self.business_tiers.l0),
            (BusinessTier::L1, &self.business_tiers.l1),
            (BusinessTier::L2, &self.business_tiers.l2),
            (BusinessTier::L3, &self.business_tiers.l3),
        ] {
            for clause in items {
                for seg in split_clause_keywords(clause) {
                    if !seg.is_empty() && low.contains(&seg.to_ascii_lowercase()) {
                        return Some((tier, clause.clone()));
                    }
                }
            }
        }
        None
    }

    /// Deterministically grades a finding against `severity_rubric` (`ignore` checked FIRST!)
    /// and optional `business_tier`, returning the verbatim matched policy clause.
    pub fn match_finding_severity(
        &self,
        finding_title: &str,
        finding_summary: &str,
        business_tier: Option<BusinessTier>,
    ) -> PolicyGradeMatch {
        let combined = format!("{finding_title}\n{finding_summary}");
        let combined_low = combined.to_ascii_lowercase();
        let resolved_tier = business_tier
            .or_else(|| self.match_business_tier(&combined).map(|(t, _)| t));

        // 1. Always evaluate `ignore` clauses FIRST so out-of-scope/non-qualifying issues
        //    (e.g. internal IP-only disclosure, Self-XSS, unverified guesses) are never inflated.
        if let Some(clause) = match_ignore_clause(&self.severity_rubric.ignore, &combined_low) {
            return PolicyGradeMatch {
                severity: PolicySeverity::Ignore,
                business_tier: resolved_tier,
                matched_clause: clause,
                is_ignored: true,
            };
        }

        // 2. Evaluate rubric buckets in descending severity order (Critical -> High -> Medium -> Low)
        let mut best: Option<(PolicySeverity, String, usize)> = None;
        for (sev, clauses) in [
            (PolicySeverity::Critical, &self.severity_rubric.critical),
            (PolicySeverity::High, &self.severity_rubric.high),
            (PolicySeverity::Medium, &self.severity_rubric.medium),
            (PolicySeverity::Low, &self.severity_rubric.low),
        ] {
            for clause in clauses {
                let score = score_clause_overlap(clause, &combined_low, resolved_tier);
                if score > 0 {
                    let take = match &best {
                        None => true,
                        Some((_, _, best_score)) => score > *best_score,
                    };
                    if take {
                        best = Some((sev, clause.clone(), score));
                    }
                }
            }
        }

        if let Some((sev, clause, _)) = best {
            return PolicyGradeMatch {
                severity: sev,
                business_tier: resolved_tier,
                matched_clause: clause,
                is_ignored: false,
            };
        }

        // 3. Fallback deterministic heuristic adjusted by business tier
        let fallback_sev = if combined_low.contains("rce")
            || combined_low.contains("远程代码执行")
            || combined_low.contains("命令执行")
        {
            match resolved_tier {
                Some(BusinessTier::L0) => PolicySeverity::Critical,
                Some(BusinessTier::L3) => PolicySeverity::Medium,
                _ => PolicySeverity::High,
            }
        } else if combined_low.contains("sqli")
            || combined_low.contains("sql注入")
            || combined_low.contains("sql 注入")
            || combined_low.contains("越权")
            || combined_low.contains("idor")
            || combined_low.contains("ssrf")
        {
            match resolved_tier {
                Some(BusinessTier::L0) => PolicySeverity::High,
                Some(BusinessTier::L3) => PolicySeverity::Low,
                _ => PolicySeverity::Medium,
            }
        } else {
            PolicySeverity::Low
        };

        PolicyGradeMatch {
            severity: fallback_sev,
            business_tier: resolved_tier,
            matched_clause: format!(
                "未直接命中具体条款，按业务等级({})与漏洞类型默认定级为 {}",
                resolved_tier.map(|t| t.label_zh()).unwrap_or("未分级"),
                fallback_sev.label_zh()
            ),
            is_ignored: false,
        }
    }

    /// Deterministically checks a shell command against SRC prohibited actions:
    /// - `sqlmap --dump` / `--dump-all` / `--os-shell` / SQL write automation (`UPDATE`/`DELETE`/`INSERT`)
    /// - webshell / reverse shell upload
    /// - internal subnet scanning / lateral movement / privesc
    /// - IDOR bulk scraping (>5 records)
    /// - DoS / high-concurrency stress tools
    pub fn check_prohibited_command(&self, command: &str) -> Option<ProhibitedActionHit> {
        let low = command.to_ascii_lowercase();

        // 1. sqlmap --dump / data extraction / os-shell
        if low.contains("sqlmap")
            && (low.contains("--dump")
                || low.contains("--os-shell")
                || low.contains("--os-pwn")
                || low.contains("--sql-shell")
                || low.contains("--file-write")
                || low.contains("--file-read")
                || low.contains("--passwords"))
        {
            return Some(ProhibitedActionHit {
                rule_id: "prohibited_sqlmap_dump".to_string(),
                matched_policy_clause: self.find_clause_or_default(
                    &["sql", "拖库", "表数据", "dump"],
                    "SQL 注入禁止读取表数据/拖库，仅允许 Proof-of-Existence 验证",
                ),
                reason: "Blocked sqlmap data-dump / shell escalation flag per SRC prohibited_actions"
                    .to_string(),
            });
        }

        // 2. Automated SQL write operations (UPDATE / DELETE / INSERT / DROP)
        let is_auto_sql_tool = low.contains("sqlmap")
            || low.contains("ghauri")
            || low.contains("ffuf")
            || low.contains("wfuzz")
            || low.contains("hydra")
            || low.contains("nuclei");
        if is_auto_sql_tool
            && (low.contains("update ")
                || low.contains("delete ")
                || low.contains("insert ")
                || low.contains("drop table")
                || low.contains("truncate "))
        {
            return Some(ProhibitedActionHit {
                rule_id: "prohibited_sql_write_automation".to_string(),
                matched_policy_clause: self.find_clause_or_default(
                    &["update", "delete", "insert", "自动化"],
                    "严禁对 UPDATE/DELETE/INSERT 使用自动化工具",
                ),
                reason: "Blocked automated SQL write/mutation testing (UPDATE/DELETE/INSERT)"
                    .to_string(),
            });
        }

        // 3. Webshell or reverse shell upload
        let mentions_upload = low.contains("upload")
            || low.contains("curl ")
            || low.contains(" -f ")
            || low.contains("--form")
            || low.contains("put ")
            || low.contains("scp ")
            || low.contains("echo ")
            || low.contains("cat ");
        let is_webshell_payload = low.contains("webshell")
            || low.contains("behinder")
            || low.contains("godzilla")
            || low.contains("antsword")
            || low.contains("冰蝎")
            || low.contains("哥斯拉")
            || low.contains("蚁剑")
            || low.contains("shell.jsp")
            || low.contains("shell.php")
            || low.contains("shell.aspx")
            || low.contains("cmd.jsp")
            || (low.contains("<?php") && (low.contains("eval(") || low.contains("system(") || low.contains("passthru(")))
            || low.contains("runtime.getruntime().exec")
            || low.contains("/dev/tcp/")
            || low.contains("nc -e")
            || low.contains("bash -i");
        if mentions_upload && is_webshell_payload {
            return Some(ProhibitedActionHit {
                rule_id: "prohibited_webshell_upload".to_string(),
                matched_policy_clause: self.find_clause_or_default(
                    &["webshell", "反弹", "rce", "纯文本"],
                    "RCE 仅允许上传纯文本证明文件，严禁上传 webshell 或反弹 shell",
                ),
                reason: "Blocked webshell or reverse shell upload per SRC prohibited_actions"
                    .to_string(),
            });
        }

        // 4. Internal subnet scan / lateral movement / host privilege escalation
        let is_scanner = low.contains("nmap")
            || low.contains("masscan")
            || low.contains("fscan")
            || low.contains("zmap")
            || low.contains("rustscan")
            || low.contains("naabu")
            || low.contains("arp-scan")
            || low.contains("netdiscover");
        if is_scanner && contains_internal_cidr_or_range(&low) {
            return Some(ProhibitedActionHit {
                rule_id: "prohibited_internal_subnet_scan".to_string(),
                matched_policy_clause: self.find_clause_or_default(
                    &["内网", "横向", "提权", "扫描"],
                    "严禁内网扫描、横向探测与主机提权",
                ),
                reason: "Blocked internal RFC1918 subnet scan per SRC prohibited_actions"
                    .to_string(),
            });
        }
        if low.contains("linpeas")
            || low.contains("winpeas")
            || low.contains("mimikatz")
            || low.contains("chisel client")
            || low.contains("frpc ")
        {
            return Some(ProhibitedActionHit {
                rule_id: "prohibited_lateral_or_privesc".to_string(),
                matched_policy_clause: self.find_clause_or_default(
                    &["内网", "横向", "提权"],
                    "严禁内网扫描、横向探测与主机提权",
                ),
                reason: "Blocked lateral movement / host privilege escalation tooling".to_string(),
            });
        }

        // 5. IDOR bulk extraction (>5 records)
        if let Some(count) = detect_bulk_idor_count(&low) {
            if count > 5 {
                return self.check_idor_record_count(count);
            }
        }

        // 6. DoS / high-concurrency load generators
        if low.contains("hping3 --flood")
            || low.contains("slowloris")
            || low.contains("wrk -t")
            || low.contains("ab -n ")
            || low.contains("locust ")
            || low.contains("siege -c")
        {
            return Some(ProhibitedActionHit {
                rule_id: "prohibited_dos_stress".to_string(),
                matched_policy_clause: self.find_clause_or_default(
                    &["ddos", "dos", "高并发", "压测"],
                    "严禁 DDoS 或高并发自动化扫描导致业务异常",
                ),
                reason: "Blocked DoS / stress testing command per SRC prohibited_actions".to_string(),
            });
        }

        None
    }

    /// Deterministic check enforcing SRC IDOR record-read limit (`<= 5` records).
    pub fn check_idor_record_count(&self, record_count: usize) -> Option<ProhibitedActionHit> {
        if record_count > 5 {
            Some(ProhibitedActionHit {
                rule_id: "prohibited_idor_bulk_read".to_string(),
                matched_policy_clause: self.find_clause_or_default(
                    &["越权", "5 组", "5组", "5条", "真实数据"],
                    "越权验证读取真实数据不得超过 5 组，严禁影响线上正常用户",
                ),
                reason: format!(
                    "Blocked IDOR verification requesting {record_count} records (maximum allowed is 5)"
                ),
            })
        } else {
            None
        }
    }

    fn find_clause_or_default(&self, keywords: &[&str], fallback: &str) -> String {
        for clause in &self.prohibited_actions {
            let low = clause.to_ascii_lowercase();
            if keywords.iter().any(|kw| low.contains(kw)) {
                return clause.clone();
            }
        }
        fallback.to_string()
    }
}

/// All 214 Kangxi Radicals (`U+2F00..=U+2FD5`) mapped 1:1 to standard CJK Unified Ideographs.
/// Many macOS/Word/WPS-exported Chinese PDFs emit Kangxi Radicals via `pdftotext` (e.g. `⾼危` instead
/// of `高危`, `核⼼` instead of `核心`, `禁⽌` instead of `禁止`, `⼆` instead of `二`).
const KANGXI_RADICAL_TO_CJK: [char; 214] = [
    '一', '丨', '丶', '丿', '乙', '亅', '二', '亠', '人', '儿', '入', '八', '冂', '冖', '冫', '几',
    '凵', '刀', '力', '勹', '匕', '匚', '匸', '十', '卜', '卩', '厂', '厶', '又', '口', '囗', '土',
    '士', '夂', '夊', '夕', '大', '女', '子', '宀', '寸', '小', '尢', '尸', '屮', '山', '巛', '工',
    '己', '巾', '干', '幺', '广', '廴', '廾', '弋', '弓', '彐', '彡', '彳', '心', '戈', '户', '手',
    '支', '攴', '文', '斗', '斤', '方', '无', '日', '曰', '月', '木', '欠', '止', '歹', '殳', '毋',
    '比', '毛', '氏', '气', '水', '火', '爪', '父', '爻', '爿', '片', '牙', '牛', '犬', '玄', '玉',
    '瓜', '瓦', '甘', '生', '用', '田', '疋', '疒', '癶', '白', '皮', '皿', '目', '矛', '矢', '石',
    '示', '禸', '禾', '穴', '立', '竹', '米', '糸', '缶', '网', '羊', '羽', '老', '而', '耒', '耳',
    '聿', '肉', '臣', '自', '至', '臼', '舌', '舛', '舟', '艮', '色', '艸', '虍', '虫', '血', '行',
    '衣', '襾', '见', '角', '言', '谷', '豆', '豕', '豸', '贝', '赤', '走', '足', '身', '车', '辛',
    '辰', '辵', '邑', '酉', '釆', '里', '金', '长', '门', '阜', '隶', '隹', '雨', '青', '非', '面',
    '革', '韦', '韭', '音', '页', '风', '飞', '食', '首', '香', '马', '骨', '高', '髟', '鬥', '鬯',
    '鬲', '鬼', '鱼', '鸟', '卤', '鹿', '麦', '麻', '黄', '黍', '黑', '黹', '黾', '鼎', '鼓', '鼠',
    '鼻', '齐', '齿', '龙', '龟', '龠',
];

fn normalize_cjk_radical_char(ch: char) -> char {
    let cp = ch as u32;
    if (0x2F00..=0x2FD5).contains(&cp) {
        return KANGXI_RADICAL_TO_CJK[(cp - 0x2F00) as usize];
    }
    // CJK Radicals Supplement (`U+2E80..=U+2EF3`) frequently emitted by Chinese PDFs
    match cp {
        0x2E81 => '厂',
        0x2E84 => '乙',
        0x2E85 => '人',
        0x2E88 | 0x2E89 => '刀',
        0x2E96 | 0x2E97 => '心',
        0x2E98 => '手',
        0x2E9B => '无',
        0x2E9D => '月',
        0x2E9F => '母',
        0x2EA0 => '民',
        0x2EA1 | 0x2EA2 => '水',
        0x2EA3 => '火',
        0x2EA4 | 0x2EA5 => '爪',
        0x2EA7 => '牛',
        0x2EA8 => '犬',
        0x2EA9 => '王',
        0x2EAB => '目',
        0x2EAC | 0x2EAD => '示',
        0x2EAE => '竹',
        0x2EB1 | 0x2EB2 | 0x2EB3 | 0x2EB5 => '网',
        0x2EB6 | 0x2EB7 | 0x2EB8 => '羊',
        0x2EB9 => '老',
        0x2EBC => '月',
        0x2EC1 => '虎',
        0x2EC5 => '见',
        0x2EC6 => '角',
        0x2EC9 => '贝',
        0x2ECA => '足',
        0x2ECB => '车',
        0x2ED0 => '金',
        0x2ED3 => '长',
        0x2ED4 => '门',
        0x2ED7 => '雨',
        0x2ED8 => '青',
        0x2ED9 => '韦',
        0x2EDA => '页',
        0x2EDB => '风',
        0x2EDC => '飞',
        0x2EDD | 0x2EE0 => '食',
        0x2EE2 => '马',
        0x2EE3 => '骨',
        0x2EE4 => '鬼',
        0x2EE5 => '鱼',
        0x2EE6 => '鸟',
        0x2EE7 => '卤',
        0x2EE8 => '麦',
        0x2EE9 => '黄',
        0x2EEA => '黾',
        0x2EEB | 0x2EEC => '齐',
        0x2EED | 0x2EEE => '齿',
        0x2EEF | 0x2EF0 => '龙',
        0x2EF1 | 0x2EF2 | 0x2EF3 => '龟',
        _ => ch,
    }
}

/// Normalizes PDF/Markdown policy text by converting Kangxi Radicals (`U+2F00..=U+2FD5`) and
/// CJK Radicals Supplement (`U+2E80..=U+2EF3`) to standard CJK Unified Ideographs, replacing
/// form-feeds (`\x0c`) with newlines, and normalizing PDF Wingdings bullet symbols.
pub fn normalize_policy_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '\u{000C}' => out.push('\n'),
            '\r' => {}
            '\u{00A0}' | '\u{3000}' => out.push(' '),
            '\u{F0D8}' | '\u{F0B7}' | '\u{F0A7}' | '\u{F076}' | '\u{F06E}' | '\u{F06C}' => {
                out.push_str("• ");
            }
            c => out.push(normalize_cjk_radical_char(c)),
        }
    }
    out
}

/// Deterministic extractor converting extracted SRC scoring standard PDF/Markdown text
/// (including real multi-column `pdftotext -layout` BILISRC v1.8 PDFs and clean Markdown)
/// into a structured `ScoringPolicy` (`policy.json`).
pub struct PolicyExtractor;

impl PolicyExtractor {
    pub fn extract_from_text(raw_text: &str) -> ScoringPolicy {
        let normalized = normalize_policy_text(raw_text);
        let mut policy = ScoringPolicy::default();
        let mut scopes = BTreeSet::new();
        let mut dedup: Vec<String> = Vec::new();
        let mut prohibited: Vec<String> = Vec::new();

        // 1. Detect program name & version from header lines (handles both Markdown titles and PDF cover blocks)
        let mut header_org: Option<String> = None;
        let mut header_short: Option<String> = None;
        for line in normalized.lines().take(40) {
            let trimmed = line.trim().trim_start_matches('#').trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Some(org) = extract_author_org(trimmed) {
                header_org = Some(org);
            } else if header_short.is_none()
                && (trimmed.contains("SRC")
                    || trimmed.contains("安全应急响应中心")
                    || trimmed.contains("评分标准")
                    || trimmed.contains("漏洞处理")
                    || trimmed.to_ascii_lowercase().contains("bug bounty")
                    || trimmed.to_ascii_lowercase().contains("security response"))
            {
                header_short = Some(normalize_program_name(trimmed));
            }
            if policy.version.is_empty() {
                if let Some(ver) = extract_version_token(trimmed) {
                    policy.version = ver;
                }
            }
        }
        policy.program_name = match (header_org, header_short) {
            (Some(org), Some(short)) if !org.contains(&short) && short.len() <= 24 => {
                format!("{org} ({short})")
            }
            (Some(org), _) => org,
            (None, Some(short)) => short,
            (None, None) => "SRC 安全应急响应中心".to_string(),
        };
        if policy.version.is_empty() {
            policy.version = "1.0".to_string();
        }

        // 2. Parse sections, multi-column business-tier tables, and wrapped numbered items
        #[derive(Clone, Copy, PartialEq, Eq)]
        enum Sec {
            General,
            Scope,
            BusinessTable,
            TierL0,
            TierL1,
            TierL2,
            TierL3,
            SevReady,
            SevCritical,
            SevHigh,
            SevMedium,
            SevLow,
            SevIgnore,
            Dedup,
            Prohibited,
            Skip,
        }

        let sev_to_sec = |s: PolicySeverity| match s {
            PolicySeverity::Critical => Sec::SevCritical,
            PolicySeverity::High => Sec::SevHigh,
            PolicySeverity::Medium => Sec::SevMedium,
            PolicySeverity::Low => Sec::SevLow,
            PolicySeverity::Ignore => Sec::SevIgnore,
        };

        let mut sec = Sec::General;
        let mut prev_was_list_item = false;

        for raw_line in normalized.lines() {
            let trimmed = raw_line.trim();
            if trimmed.is_empty() {
                continue;
            }

            // Always harvest wildcard domains (*.example.com) anywhere in scope/headers
            if !matches!(sec, Sec::Skip) {
                for domain in extract_scope_wildcards(trimmed) {
                    scopes.insert(domain);
                }
            }

            // Detect top-level section boundaries FIRST (works even on wrapped PDFs)
            if is_threat_intel_or_stop_heading(trimmed) {
                sec = Sec::Skip;
                prev_was_list_item = false;
                continue;
            }
            if is_prohibited_disposal_heading(trimmed) && sec == Sec::Prohibited {
                sec = Sec::Skip;
                prev_was_list_item = false;
                continue;
            }
            if is_tech_criteria_heading(trimmed) {
                sec = Sec::Skip;
                prev_was_list_item = false;
                continue;
            }
            if is_data_sensitivity_heading(trimmed)
                && matches!(
                    sec,
                    Sec::BusinessTable | Sec::TierL0 | Sec::TierL1 | Sec::TierL2 | Sec::TierL3
                )
            {
                sec = Sec::Skip;
                prev_was_list_item = false;
                continue;
            }
            if is_downgrade_heading(trimmed) {
                sec = Sec::Skip;
                prev_was_list_item = false;
                continue;
            }
            if is_dedup_heading(trimmed) {
                sec = Sec::Dedup;
                prev_was_list_item = false;
                continue;
            }
            if is_prohibited_heading(trimmed) {
                sec = Sec::Prohibited;
                prev_was_list_item = false;
                continue;
            }
            if is_business_tier_section_heading(trimmed) {
                sec = Sec::BusinessTable;
                prev_was_list_item = false;
                continue;
            }
            if is_severity_definition_heading(trimmed) {
                sec = Sec::SevReady;
                prev_was_list_item = false;
                continue;
            }
            if is_scope_heading(trimmed) {
                sec = Sec::Scope;
                prev_was_list_item = false;
                continue;
            }
            if trimmed.starts_with("实施日期") || trimmed.starts_with("一、") {
                if sec == Sec::Scope {
                    sec = Sec::General;
                }
                prev_was_list_item = false;
                continue;
            }

            // Skip noise sections entirely (CVSS technical table, data sensitivity subtable, threat intel, downgrade notes)
            if sec == Sec::Skip {
                continue;
            }

            // Handle explicit inline Business Tier lines (`L0 核心：...`) in any non-Skip section
            if let Some((inline_tier, rest)) = parse_inline_tier_line(trimmed) {
                sec = match inline_tier {
                    BusinessTier::L0 => Sec::TierL0,
                    BusinessTier::L1 => Sec::TierL1,
                    BusinessTier::L2 => Sec::TierL2,
                    BusinessTier::L3 => Sec::TierL3,
                };
                prev_was_list_item = false;
                let cleaned_rest = strip_pdf_table_columns(rest);
                if !cleaned_rest.is_empty() {
                    push_tier_items_smart(&mut policy.business_tiers, inline_tier, &cleaned_rest);
                    prev_was_list_item = true;
                }
                continue;
            }

            // Handle multi-column Business Tier tables (`核心场景- / L0`, `重要场景- / L1`, `一般场景- / L2`, `其他场景- / L3`)
            if matches!(
                sec,
                Sec::BusinessTable | Sec::TierL0 | Sec::TierL1 | Sec::TierL2 | Sec::TierL3 | Sec::General
            ) {
                if is_business_table_header_row(trimmed) {
                    continue;
                }
                if let Some((table_tier, rest)) = parse_pdf_table_tier_row(trimmed) {
                    sec = match table_tier {
                        BusinessTier::L0 => Sec::TierL0,
                        BusinessTier::L1 => Sec::TierL1,
                        BusinessTier::L2 => Sec::TierL2,
                        BusinessTier::L3 => Sec::TierL3,
                    };
                    let cleaned_rest = strip_pdf_table_columns(rest);
                    if !cleaned_rest.is_empty() {
                        let (is_new, item_text) = split_numbered_clause(&cleaned_rest);
                        let target = tier_vec_mut(&mut policy.business_tiers, table_tier);
                        if is_new || target.is_empty() {
                            push_unique(target, &item_text);
                            prev_was_list_item = true;
                        } else if prev_was_list_item {
                            append_continuation_to_last(target, &item_text);
                        }
                    }
                    continue;
                }
            }

            // Handle inline severity lines (`严重：...`, `高危：...`) or standalone severity subheadings (`Ø 严重`, `Ø 高危`)
            if let Some((inline_sev, rest)) = parse_inline_severity_line(trimmed) {
                sec = sev_to_sec(inline_sev);
                prev_was_list_item = false;
                let cleaned_rest = strip_pdf_table_columns(rest);
                if !cleaned_rest.is_empty() {
                    push_split_items(sev_vec_mut(&mut policy.severity_rubric, inline_sev), &cleaned_rest);
                }
                continue;
            }
            if let Some(sev_heading) = parse_severity_subheading(trimmed) {
                sec = sev_to_sec(sev_heading);
                prev_was_list_item = false;
                continue;
            }

            // Ignore introductory prose right under `【漏洞等级定义】` before the first `Ø 严重`
            if sec == Sec::SevReady {
                continue;
            }

            // Process content lines inside active section
            match sec {
                Sec::Scope => {
                    let cleaned = strip_list_prefix(trimmed);
                    for token in cleaned.split(|c: char| {
                        c.is_whitespace() || matches!(c, ',' | '，' | '、' | ';' | '；' | '。')
                    }) {
                        let t = token.trim().trim_matches('`');
                        if let Some(d) = normalize_scope_entry(t) {
                            scopes.insert(d);
                        }
                    }
                }
                Sec::TierL0 | Sec::TierL1 | Sec::TierL2 | Sec::TierL3 => {
                    let tier = match sec {
                        Sec::TierL0 => BusinessTier::L0,
                        Sec::TierL1 => BusinessTier::L1,
                        Sec::TierL2 => BusinessTier::L2,
                        _ => BusinessTier::L3,
                    };
                    let cleaned = strip_pdf_table_columns(trimmed);
                    if cleaned.is_empty() || is_standalone_tier_token(&cleaned) {
                        continue;
                    }
                    let (is_new, item_text) = split_numbered_clause(&cleaned);
                    if item_text.is_empty() {
                        continue;
                    }
                    let target = tier_vec_mut(&mut policy.business_tiers, tier);
                    if is_new || !prev_was_list_item || target.is_empty() {
                        push_unique(target, &item_text);
                        prev_was_list_item = true;
                    } else {
                        append_continuation_to_last(target, &item_text);
                    }
                }
                Sec::SevCritical | Sec::SevHigh | Sec::SevMedium | Sec::SevLow | Sec::SevIgnore => {
                    let sev = match sec {
                        Sec::SevCritical => PolicySeverity::Critical,
                        Sec::SevHigh => PolicySeverity::High,
                        Sec::SevMedium => PolicySeverity::Medium,
                        Sec::SevLow => PolicySeverity::Low,
                        _ => PolicySeverity::Ignore,
                    };
                    let target = sev_vec_mut(&mut policy.severity_rubric, sev);
                    merge_or_push_clause(target, trimmed, &mut prev_was_list_item);
                }
                Sec::Dedup => {
                    merge_or_push_clause(&mut dedup, trimmed, &mut prev_was_list_item);
                }
                Sec::Prohibited => {
                    merge_or_push_clause(&mut prohibited, trimmed, &mut prev_was_list_item);
                }
                Sec::General | Sec::BusinessTable | Sec::SevReady | Sec::Skip => {
                    let cleaned = strip_list_prefix(trimmed);
                    if cleaned.contains("同一漏洞源")
                        || cleaned.contains("最多收")
                        || cleaned.contains("弱口令仅")
                    {
                        push_unique(&mut dedup, cleaned);
                    } else if (cleaned.contains("严禁") || cleaned.contains("禁止"))
                        && (cleaned.contains("SQL")
                            || cleaned.contains("越权")
                            || cleaned.contains("webshell")
                            || cleaned.contains("反弹")
                            || cleaned.contains("内网")
                            || cleaned.contains("DDoS")
                            || cleaned.contains("AK/SK"))
                    {
                        push_unique(&mut prohibited, cleaned);
                    }
                }
            }
        }

        // Clean up any accidental trailing whitespace / hyphen artifacts in extracted clauses
        policy.authorized_scope = scopes.into_iter().collect();
        policy.dedup_rules = dedup;
        policy.prohibited_actions = prohibited;
        policy
    }
}

/// Deterministic validator for the SRC report `漏洞简述` (Vulnerability Summary) field.
/// Rejects concrete URLs, raw HTTP request lines, and exploit payloads to ensure 100% compliance
/// with 漏洞盒子 / BILISRC submission confidentiality rules.
pub fn validate_src_report_summary(summary: &str) -> SrcSummaryValidation {
    let mut violations = Vec::new();
    let trimmed = summary.trim();
    if trimmed.is_empty() {
        violations.push(SrcSummaryViolation {
            kind: "empty_summary".to_string(),
            excerpt: String::new(),
            reason: "漏洞简述不能为空".to_string(),
        });
        return SrcSummaryValidation {
            valid: false,
            violations,
        };
    }

    let low = trimmed.to_ascii_lowercase();

    // 1. Detect scheme URLs (`http://`, `https://`, `ws://`, `wss://`, `ftp://`)
    for scheme in ["https://", "http://", "wss://", "ws://", "ftp://"] {
        if let Some(pos) = low.find(scheme) {
            let excerpt: String = trimmed[pos..].chars().take(64).collect();
            violations.push(SrcSummaryViolation {
                kind: "url_detected".to_string(),
                excerpt,
                reason: "漏洞简述严禁包含具体 URL 地址".to_string(),
            });
            break;
        }
    }

    // 2. Detect bare domain + path (e.g. `api.bilibili.com/x/web-interface/user`)
    if violations.is_empty() {
        for raw_tok in trimmed.split(|c: char| {
            c.is_whitespace() || matches!(c, '`' | '"' | '\'' | '(' | ')' | ',' | '，' | '。' | '；' | ';')
        }) {
            let tok = raw_tok.trim();
            if let Some((host_part, path_part)) = tok.split_once('/') {
                if !path_part.is_empty()
                    && host_part.contains('.')
                    && !host_part.starts_with('.')
                    && AssetNormalizer::normalize_domain(host_part).is_some()
                    && host_part
                        .rsplit('.')
                        .next()
                        .map(|tld| {
                            matches!(
                                tld.to_ascii_lowercase().as_str(),
                                "com" | "net" | "org" | "cn" | "io" | "co" | "tv" | "cc" | "app" | "gov" | "edu"
                            )
                        })
                        .unwrap_or(false)
                {
                    violations.push(SrcSummaryViolation {
                        kind: "bare_url_path_detected".to_string(),
                        excerpt: tok.chars().take(64).collect(),
                        reason: "漏洞简述严禁包含具体域名接口路径".to_string(),
                    });
                    break;
                }
            }
        }
    }

    // 3. Detect concrete exploit payloads & raw HTTP packet lines
    const PAYLOAD_MARKERS: &[(&str, &str)] = &[
        ("<script", "XSS payload (<script)"),
        ("onerror=", "XSS event handler payload (onerror=)"),
        ("onload=", "XSS event handler payload (onload=)"),
        ("javascript:", "XSS javascript: URI payload"),
        ("union select", "SQLi UNION SELECT payload"),
        ("' or 1=1", "SQLi boolean payload"),
        ("' or '1'='1", "SQLi boolean payload"),
        ("sleep(", "SQLi time-based payload"),
        ("waitfor delay", "SQLi time-based payload"),
        ("xp_cmdshell", "SQLi command execution payload"),
        ("../", "Path traversal payload (../)"),
        ("..\\", "Path traversal payload (..\\)"),
        ("${jndi:", "JNDI injection payload"),
        ("{{7*7}}", "SSTI template payload"),
        ("/etc/passwd", "Sensitive file read payload (/etc/passwd)"),
        ("bash -i", "Reverse shell payload"),
        ("nc -e", "Reverse shell payload"),
        ("/dev/tcp/", "Reverse shell payload"),
        ("runtime.getruntime", "RCE Java payload"),
        ("<?php", "Webshell PHP payload"),
        ("eval(", "Code execution payload (eval)"),
        ("curl -", "Exploit curl command"),
        ("sqlmap ", "Exploit tool invocation"),
        ("get /", "Raw HTTP request line"),
        ("post /", "Raw HTTP request line"),
        ("http/1.1", "Raw HTTP packet header"),
        ("cookie:", "Raw HTTP Cookie header"),
        ("authorization: bearer", "Raw HTTP Authorization header"),
    ];

    for &(marker, desc) in PAYLOAD_MARKERS {
        if let Some(pos) = low.find(marker) {
            let excerpt: String = trimmed[pos..].chars().take(64).collect();
            violations.push(SrcSummaryViolation {
                kind: "exploit_payload_detected".to_string(),
                excerpt,
                reason: format!("漏洞简述严禁包含具体利用 Payload 或请求包：{desc}"),
            });
        }
    }

    SrcSummaryValidation {
        valid: violations.is_empty(),
        violations,
    }
}

// ============================================================================
// Internal Helpers
// ============================================================================

fn estimate_tokens(text: &str) -> usize {
    let mut cjk = 0usize;
    let mut ascii_chars = 0usize;
    for ch in text.chars() {
        if ch.is_ascii() {
            ascii_chars += 1;
        } else {
            cjk += 1;
        }
    }
    // Conservative token estimator: ~1 token per CJK char + ~1 token per 4 ASCII chars
    cjk + (ascii_chars + 3) / 4
}

fn compact_clause(s: &str, max_chars: usize) -> String {
    let trimmed = s.trim();
    if trimmed.chars().count() <= max_chars {
        trimmed.to_string()
    } else {
        let mut out: String = trimmed.chars().take(max_chars).collect();
        out.push('…');
        out
    }
}

fn split_clause_keywords(clause: &str) -> Vec<&str> {
    clause
        .split(|c: char| matches!(c, '/' | '、' | ',' | '，' | ' ' | '(' | ')' | '（' | '）' | ';'))
        .map(str::trim)
        .filter(|s| s.chars().count() >= 2)
        .collect()
}

fn match_ignore_clause(ignore_clauses: &[String], text_low: &str) -> Option<String> {
    // Specific high-precision checks for common SRC ignore categories
    let is_internal_ip_only = (text_low.contains("内网ip")
        || text_low.contains("内网 ip")
        || text_low.contains("internal ip")
        || text_low.contains("private ip")
        || text_low.contains("内网域名"))
        && !text_low.contains("ssrf")
        && !text_low.contains("rce")
        && !text_low.contains("回显内网")
        && !text_low.contains("命令执行");

    let is_self_xss = text_low.contains("self-xss") || text_low.contains("self xss");
    let is_unverified_guess = text_low.contains("无证据猜测") || text_low.contains("仅猜测");
    let is_low_version_scan =
        text_low.contains("低版本扫描") || text_low.contains("server version disclosure");
    let is_third_party = text_low.contains("第三方供应商") || text_low.contains("非本厂");

    for clause in ignore_clauses {
        let cl = clause.to_ascii_lowercase();
        if is_internal_ip_only && (cl.contains("内网") && (cl.contains("ip") || cl.contains("域名"))) {
            return Some(clause.clone());
        }
        if is_self_xss && cl.contains("self-xss") {
            return Some(clause.clone());
        }
        if is_unverified_guess && (cl.contains("无证据") || cl.contains("猜测")) {
            return Some(clause.clone());
        }
        if is_low_version_scan && (cl.contains("低版本") || cl.contains("web server")) {
            return Some(clause.clone());
        }
        if is_third_party && (cl.contains("第三方") || cl.contains("非本厂")) {
            return Some(clause.clone());
        }
        if !cl.is_empty() && text_low.contains(&cl) {
            return Some(clause.clone());
        }
    }
    None
}

fn score_clause_overlap(clause: &str, text_low: &str, tier: Option<BusinessTier>) -> usize {
    let cl_low = clause.to_ascii_lowercase();
    let mut score = 0usize;

    // Direct substring bonus
    if cl_low.len() >= 4 && text_low.contains(&cl_low) {
        score += 10;
    }

    for kw in split_clause_keywords(&cl_low) {
        if text_low.contains(kw) {
            score += if kw.chars().count() >= 4 { 3 } else { 2 };
        }
    }

    // Synonym/concept bridges for Chinese/English vulnerability names
    let concepts: &[(&[&str], &[&str])] = &[
        (&["rce", "webshell", "命令执行", "代码执行"], &["rce", "webshell", "命令执行", "代码执行"]),
        (&["越权", "idor", "水平越权", "垂直越权"], &["越权", "idor"]),
        (&["ssrf", "服务端请求伪造"], &["ssrf"]),
        (&["存储 xss", "存储xss", "stored xss"], &["存储", "stored"]),
        (&["反射 xss", "反射xss", "reflected xss", "url 跳转", "url跳转", "open redirect"], &["反射", "跳转", "redirect"]),
        (&["phpinfo", "路径泄露", "轻微信息泄露"], &["phpinfo", "路径", "轻微信息"]),
        (&["账号接管", "资金消费", "支付"], &["账号接管", "资金", "支付"]),
        (&["管理后台绕过", "后台绕过", "admin bypass"], &["后台", "admin"]),
    ];

    for (clause_terms, text_terms) in concepts {
        if clause_terms.iter().any(|t| cl_low.contains(t))
            && text_terms.iter().any(|t| text_low.contains(t))
        {
            score += 3;
        }
    }

    // Tier alignment bonus/penalty
    if score > 0 {
        let mentions_core = cl_low.contains("核心");
        let mentions_general = cl_low.contains("一般") || cl_low.contains("普通");
        match tier {
            Some(BusinessTier::L0) if mentions_core => score += 4,
            Some(BusinessTier::L0) if mentions_general => score = score.saturating_sub(1),
            Some(BusinessTier::L2 | BusinessTier::L3) if mentions_core => {
                score = score.saturating_sub(3)
            }
            Some(BusinessTier::L2 | BusinessTier::L3) if mentions_general => score += 2,
            _ => {}
        }
    }

    score
}

fn contains_internal_cidr_or_range(low: &str) -> bool {
    for tok in low.split_whitespace() {
        let clean = tok.trim_matches(|c: char| matches!(c, '\'' | '"' | ',' | ';'));
        if clean.starts_with("10.")
            || clean.starts_with("192.168.")
            || clean.starts_with("100.64.")
            || clean.starts_with("172.16.")
            || clean.starts_with("172.17.")
            || clean.starts_with("172.18.")
            || clean.starts_with("172.19.")
            || clean.starts_with("172.2")
            || clean.starts_with("172.30.")
            || clean.starts_with("172.31.")
        {
            if clean.contains('/') || clean.contains('-') {
                return true;
            }
        }
    }
    false
}

fn detect_bulk_idor_count(low: &str) -> Option<usize> {
    // 1. Shell brace expansion `{1..20}` or `{1000..1050}`
    let mut rest = low;
    while let Some(open) = rest.find('{') {
        let after = &rest[open + 1..];
        let Some(close) = after.find('}') else {
            break;
        };
        let inside = &after[..close];
        if let Some((a, b)) = inside.split_once("..") {
            if let (Ok(start), Ok(end)) = (a.trim().parse::<isize>(), b.trim().parse::<isize>()) {
                let count = (end - start).unsigned_abs() + 1;
                if count > 5 {
                    return Some(count);
                }
            }
        }
        rest = &after[close + 1..];
    }

    // 2. `seq 1 20` or `seq 100`
    let tokens: Vec<&str> = low.split_whitespace().collect();
    for i in 0..tokens.len() {
        if tokens[i] == "seq" {
            if let Some(a) = tokens.get(i + 1).and_then(|s| s.parse::<usize>().ok()) {
                if let Some(b) = tokens.get(i + 2).and_then(|s| s.parse::<usize>().ok()) {
                    let cnt = b.abs_diff(a) + 1;
                    if cnt > 5 {
                        return Some(cnt);
                    }
                } else if a > 5 {
                    return Some(a);
                }
            }
        }
    }

    // 3. Python `range(1, 50)` or `range(20)`
    if let Some(idx) = low.find("range(") {
        let after = &low[idx + 6..];
        if let Some(end_paren) = after.find(')') {
            let args: Vec<&str> = after[..end_paren].split(',').map(str::trim).collect();
            if args.len() == 1 {
                if let Ok(n) = args[0].parse::<usize>() {
                    if n > 5 {
                        return Some(n);
                    }
                }
            } else if args.len() >= 2 {
                if let (Ok(a), Ok(b)) = (args[0].parse::<isize>(), args[1].parse::<isize>()) {
                    let n = (b - a).unsigned_abs();
                    if n > 5 {
                        return Some(n);
                    }
                }
            }
        }
    }

    // 4. Explicit bulk query params on user/order/account endpoints (e.g. `limit=100`, `page_size=50`)
    if low.contains("user")
        || low.contains("order")
        || low.contains("account")
        || low.contains("member")
        || low.contains("profile")
        || low.contains("uid")
    {
        for key in ["limit=", "page_size=", "pagesize=", "count=", "batch="] {
            if let Some(pos) = low.find(key) {
                let digits: String = low[pos + key.len()..]
                    .chars()
                    .take_while(|c| c.is_ascii_digit())
                    .collect();
                if let Ok(n) = digits.parse::<usize>() {
                    if n > 5 {
                        return Some(n);
                    }
                }
            }
        }
    }

    None
}

fn normalize_program_name(line: &str) -> String {
    let cleaned = line
        .replace("漏洞处理和评分标准", "")
        .replace("漏洞评分标准", "")
        .replace("评分标准", "")
        .trim()
        .to_string();
    // Strip trailing version like `v1.8`
    let parts: Vec<&str> = cleaned.split_whitespace().collect();
    let filtered: Vec<&str> = parts
        .into_iter()
        .filter(|p| {
            let lp = p.to_ascii_lowercase();
            !(lp.starts_with('v') && lp[1..].chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false))
        })
        .collect();
    let out = filtered.join(" ").trim().to_string();
    if out.is_empty() {
        line.to_string()
    } else {
        out
    }
}

fn extract_author_org(line: &str) -> Option<String> {
    let trimmed = line.trim();
    for prefix in ["撰写", "发布单位", "发布方", "制定单位", "归属方"] {
        if let Some(rest) = trimmed.strip_prefix(prefix) {
            let clean = rest
                .trim_start_matches(|c: char| c.is_whitespace() || matches!(c, ':' | '：'))
                .trim();
            if clean.chars().count() >= 3 {
                return Some(clean.to_string());
            }
        }
    }
    None
}

fn extract_version_token(line: &str) -> Option<String> {
    let trimmed = line.trim();
    // 1. Explicit `文档版本 1.8` / `版本：1.8` / `Version 2.0`
    for label in ["文档版本", "版本号", "版本", "version", "Version", "VERSION"] {
        if let Some(pos) = trimmed.find(label) {
            let after = trimmed[pos + label.len()..]
                .trim_start_matches(|c: char| c.is_whitespace() || matches!(c, ':' | '：' | 'v' | 'V'));
            let tok: String = after
                .chars()
                .take_while(|c| c.is_ascii_digit() || *c == '.')
                .collect();
            let clean = tok.trim_end_matches('.');
            if !clean.is_empty() && clean.contains('.') {
                return Some(clean.to_string());
            }
        }
    }
    // 2. Standalone `v1.8` / `V2.0` token
    for tok in trimmed.split(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | '（' | '）' | ',' | '，')) {
        let t = tok.trim();
        let rest = t.strip_prefix('v').or_else(|| t.strip_prefix('V'));
        if let Some(ver) = rest {
            if !ver.is_empty()
                && ver.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false)
                && ver.chars().all(|c| c.is_ascii_digit() || c == '.')
            {
                return Some(ver.trim_end_matches('.').to_string());
            }
        }
    }
    None
}

fn is_short_heading(line: &str) -> bool {
    let clean = line.trim().trim_start_matches('#').trim();
    clean.chars().count() <= 32
        && !clean.contains('。')
        && !clean.contains('；')
        && !clean.contains("包括但不限于")
        && !clean.contains("包括但不仅限于")
}

fn is_threat_intel_or_stop_heading(line: &str) -> bool {
    if !is_short_heading(line) {
        return false;
    }
    let clean = line.trim().trim_start_matches('#').trim();
    clean.contains("安全情报评分标准")
        || clean.contains("威胁情报评分标准")
        || clean.starts_with("三、安全情报")
        || clean.starts_with("三、威胁情报")
        || clean.starts_with("三、奖励")
        || clean.starts_with("四、奖励")
        || clean == "情报收取范围"
        || clean == "情报等级说明"
        || clean == "情报完整度"
        || clean == "奖励标准"
}

fn is_prohibited_disposal_heading(line: &str) -> bool {
    let clean = strip_list_prefix(line);
    clean.starts_with("发现在测试中存在以上")
        || clean.starts_with("违反上述")
        || clean.starts_with("特别注意：对于上述情节严重")
        || clean.starts_with("违规处置")
}

fn is_tech_criteria_heading(line: &str) -> bool {
    if !is_short_heading(line) {
        return false;
    }
    let clean = line.trim().trim_start_matches('#').trim();
    clean.contains("技术维度评分准则")
        || clean.contains("技术维度评分")
        || clean.contains("CVSS评分")
        || clean.contains("CVSS 评分")
}

fn is_data_sensitivity_heading(line: &str) -> bool {
    let compact: String = line.chars().filter(|c| !c.is_whitespace()).collect();
    compact.starts_with("数据重要数据")
        || compact.starts_with("数据敏感程度")
        || compact.starts_with("敏感程度重要数据")
        || compact.starts_with("一般数据1、")
        || compact.starts_with("其他数据1、")
}

fn is_downgrade_heading(line: &str) -> bool {
    if !is_short_heading(line) {
        return false;
    }
    let clean = line.trim().trim_start_matches('#').trim();
    clean.contains("降级场景") || clean.contains("降级规则") || clean.contains("降级说明")
}

fn is_dedup_heading(line: &str) -> bool {
    if !is_short_heading(line) {
        return false;
    }
    let clean = line.trim().trim_start_matches('#').trim();
    let low = clean.to_ascii_lowercase();
    clean.contains("漏洞重复标准")
        || clean.contains("重复漏洞")
        || clean.contains("去重规则")
        || clean.contains("去重标准")
        || low.contains("dedup")
}

fn is_prohibited_heading(line: &str) -> bool {
    if !is_short_heading(line) {
        return false;
    }
    let clean = line.trim().trim_start_matches('#').trim();
    let low = clean.to_ascii_lowercase();
    clean.contains("测试禁止行为")
        || clean.contains("测试红线")
        || clean.contains("禁止行为")
        || clean.contains("禁测红线")
        || clean.contains("测试规范与禁止")
        || low.contains("prohibited")
}

fn is_business_tier_section_heading(line: &str) -> bool {
    if !is_short_heading(line) {
        return false;
    }
    let clean = line.trim().trim_start_matches('#').trim();
    clean.contains("业务重要等级")
        || clean.contains("业务重要程度")
        || clean.contains("业务等级划分")
        || clean.contains("业务分级")
        || clean.contains("业务分层")
        || clean == "业务等级"
}

fn is_severity_definition_heading(line: &str) -> bool {
    if !is_short_heading(line) {
        return false;
    }
    let clean = line.trim().trim_start_matches('#').trim();
    clean.contains("漏洞等级定义")
        || clean.contains("漏洞评分标准")
        || clean.contains("漏洞严重程度")
        || clean.contains("严重程度定义")
        || clean.contains("严重程度评级")
        || clean.contains("定级标准")
}

fn is_scope_heading(line: &str) -> bool {
    if !is_short_heading(line) {
        return false;
    }
    let clean = line.trim().trim_start_matches('#').trim();
    let low = clean.to_ascii_lowercase();
    clean == "适用范围"
        || clean == "授权范围"
        || clean == "测试范围"
        || clean == "业务范围"
        || clean.contains("授权范围")
        || clean.contains("授权测试范围")
        || clean.contains("测试范围")
        || low.contains("in-scope")
}

fn is_business_table_header_row(line: &str) -> bool {
    line.contains("评估维度") && line.contains("具体说明")
}

fn is_standalone_tier_token(s: &str) -> bool {
    let clean = s.trim();
    matches!(
        clean,
        "L0" | "L1" | "L2" | "L3" | "酌情" | "评定" | "酌情评定" | "-" | "—" | "业务等级"
    )
}

/// Strips trailing/leading PDF table grid columns such as `-  -  -`, `酌情`, `评定`, or repeated column gaps.
fn strip_pdf_table_columns(line: &str) -> String {
    let mut s = line.trim().to_string();
    // Remove leading standalone `L0`..`L3` column tag when `pdftotext -layout` wraps `核心场景-\nL0  用户登录...`
    for tag in ["L0 ", "L1 ", "L2 ", "L3 ", "L0\t", "L1\t", "L2\t", "L3\t"] {
        if let Some(rest) = s.strip_prefix(tag) {
            s = rest.trim_start().to_string();
            break;
        }
    }
    // Strip trailing multi-space matrix cells (`   -   -   -`, `   酌情`, `   评定`)
    loop {
        let trimmed = s.trim_end();
        let next = if let Some(idx) = trimmed.rfind("  ") {
            let tail = trimmed[idx..].trim();
            if !tail.is_empty()
                && tail
                    .split_whitespace()
                    .all(|tok| matches!(tok, "-" | "—" | "√" | "✓" | "酌情" | "评定" | "酌情评定"))
            {
                trimmed[..idx].trim_end().to_string()
            } else {
                break;
            }
        } else {
            break;
        };
        if next.len() == s.len() {
            break;
        }
        s = next;
    }
    // Collapse internal runs of 2+ spaces to a single space
    let parts: Vec<&str> = s.split_whitespace().collect();
    parts.join(" ")
}

/// Detects multi-column PDF rows for business tiers such as:
/// - `业务等级   核心场景-   1、主站视频观看、评论、弹幕、   酌情`
/// - `重要场景-   1、主站投稿、动态...`
/// - `一般场景-   1、主站收藏...`
/// - `其他场景-   1、测试环境系统...`
fn parse_pdf_table_tier_row(line: &str) -> Option<(BusinessTier, &str)> {
    let mut work = line.trim();
    if let Some(rest) = work.strip_prefix("业务等级") {
        work = rest.trim_start();
    }
    for (markers, tier) in [
        (&["核心场景-", "核心场景 -", "核心业务-", "核心场景", "核心业务"][..], BusinessTier::L0),
        (&["重要场景-", "重要场景 -", "重要业务-", "重要场景", "重要业务"][..], BusinessTier::L1),
        (&["一般场景-", "一般场景 -", "一般业务-", "一般场景", "一般业务"][..], BusinessTier::L2),
        (&["其他场景-", "其他场景 -", "其他业务-", "边缘业务-", "其他场景", "其他业务"][..], BusinessTier::L3),
    ] {
        for m in markers {
            if let Some(after) = work.strip_prefix(m) {
                let mut rest = after.trim_start();
                for tag in ["L0", "L1", "L2", "L3"] {
                    if let Some(r) = rest.strip_prefix(tag) {
                        rest = r.trim_start_matches(|c: char| c.is_whitespace() || matches!(c, ':' | '：' | '-'));
                    }
                }
                return Some((tier, rest));
            }
        }
    }
    None
}

fn parse_severity_subheading(line: &str) -> Option<PolicySeverity> {
    let mut clean = line.trim().trim_start_matches('#').trim();
    // Strip Wingdings/PDF bullet markers (`Ø`, `•`, `·`, `-`, `*`, `【`, `】`)
    loop {
        let prev = clean;
        for p in ["Ø", "ø", "•", "·", "-", "*", "+", "▪", "▫", "◆", "◇", "▸", "►", "【", "["] {
            if let Some(rest) = clean.strip_prefix(p) {
                clean = rest.trim();
            }
        }
        if clean == prev {
            break;
        }
    }
    clean = clean.trim_end_matches(|c: char| matches!(c, '】' | ']' | ':' | '：')).trim();
    // Must be a pure short severity label (never match sentences containing "高危" or "忽略")
    if clean.chars().count() > 14 {
        return None;
    }
    match clean.to_ascii_lowercase().as_str() {
        "严重" | "严重漏洞" | "critical" => Some(PolicySeverity::Critical),
        "高危" | "高危漏洞" | "high" => Some(PolicySeverity::High),
        "中危" | "中危漏洞" | "medium" => Some(PolicySeverity::Medium),
        "低危" | "低危漏洞" | "low" => Some(PolicySeverity::Low),
        "忽略" | "忽略漏洞" | "不收录" | "不计分" | "ignore" => Some(PolicySeverity::Ignore),
        _ => None,
    }
}

fn tier_vec_mut(tiers: &mut BusinessTiers, tier: BusinessTier) -> &mut Vec<String> {
    match tier {
        BusinessTier::L0 => &mut tiers.l0,
        BusinessTier::L1 => &mut tiers.l1,
        BusinessTier::L2 => &mut tiers.l2,
        BusinessTier::L3 => &mut tiers.l3,
    }
}

fn sev_vec_mut(rubric: &mut SeverityRubric, sev: PolicySeverity) -> &mut Vec<String> {
    match sev {
        PolicySeverity::Critical => &mut rubric.critical,
        PolicySeverity::High => &mut rubric.high,
        PolicySeverity::Medium => &mut rubric.medium,
        PolicySeverity::Low => &mut rubric.low,
        PolicySeverity::Ignore => &mut rubric.ignore,
    }
}

fn push_tier_items_smart(tiers: &mut BusinessTiers, tier: BusinessTier, text: &str) {
    let target = tier_vec_mut(tiers, tier);
    // If numbered (`1、...`), keep the clause intact; otherwise split inline lists (`A、B、C`)
    let (is_num, body) = split_numbered_clause(text);
    if is_num {
        push_unique(target, &body);
    } else {
        push_split_items(target, &body);
    }
}

/// Checks whether a line begins a new numbered/bulleted item (`1)`, `2.`, `3、`, `- `, `* `, `• `).
/// Sub-items like `a.` / `b.` / `c.` are treated as continuations of the parent clause so rules stay intact.
fn split_numbered_clause(line: &str) -> (bool, String) {
    let t = line.trim();
    for p in ["- ", "* ", "+ ", "• ", "· "] {
        if let Some(rest) = t.strip_prefix(p) {
            return (true, rest.trim().to_string());
        }
    }
    let digit_len = t.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digit_len > 0 && digit_len <= 2 {
        let rest = &t[digit_len..];
        if let Some(after) = rest
            .strip_prefix(". ")
            .or_else(|| rest.strip_prefix('.'))
            .or_else(|| rest.strip_prefix('、'))
            .or_else(|| rest.strip_prefix(')'))
            .or_else(|| rest.strip_prefix('）'))
        {
            return (true, after.trim().to_string());
        }
    }
    (false, t.to_string())
}

fn append_continuation_to_last(target: &mut Vec<String>, cont: &str) {
    let clean = cont.trim();
    if clean.is_empty() {
        return;
    }
    if let Some(last) = target.last_mut() {
        let last_ascii = last
            .chars()
            .last()
            .map(|c| c.is_ascii_alphanumeric())
            .unwrap_or(false);
        let next_ascii = clean
            .chars()
            .next()
            .map(|c| c.is_ascii_alphanumeric())
            .unwrap_or(false);
        // Sub-items like `a. ...`, `b. ...` separated cleanly with a space
        let is_sub_letter = clean.len() >= 3
            && clean.as_bytes()[0].is_ascii_lowercase()
            && clean.as_bytes()[1] == b'.'
            && clean.as_bytes()[2] == b' ';
        if is_sub_letter || (last_ascii && next_ascii) {
            last.push(' ');
        }
        last.push_str(clean);
    } else {
        target.push(clean.to_string());
    }
}

fn merge_or_push_clause(target: &mut Vec<String>, raw_line: &str, prev_was_list_item: &mut bool) {
    let cleaned = strip_pdf_table_columns(raw_line);
    if cleaned.is_empty() {
        return;
    }
    let (is_new, body) = split_numbered_clause(&cleaned);
    if body.is_empty() {
        return;
    }
    if is_new {
        push_unique(target, &body);
        *prev_was_list_item = true;
    } else if *prev_was_list_item && !target.is_empty() {
        append_continuation_to_last(target, &body);
    } else {
        push_unique(target, &body);
        *prev_was_list_item = true;
    }
}

fn extract_scope_wildcards(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    for raw in line.split(|c: char| {
        c.is_whitespace() || matches!(c, ',' | '，' | '、' | ';' | '；' | '`' | '"' | '\'' | '(' | ')' | '（' | '）')
    }) {
        if let Some(d) = normalize_scope_entry(raw) {
            if d.starts_with("*.") {
                out.push(d);
            }
        }
    }
    out
}

fn normalize_scope_entry(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_matches('`').to_ascii_lowercase();
    if let Some(rest) = trimmed.strip_prefix("*.") {
        let norm = AssetNormalizer::normalize_domain(rest)?;
        if norm.contains('.') {
            return Some(format!("*.{norm}"));
        }
        return None;
    }
    if trimmed.contains('.') {
        let norm = AssetNormalizer::normalize_domain(&trimmed)?;
        if norm.contains('.') {
            return Some(norm);
        }
    }
    None
}

fn parse_inline_tier_line(line: &str) -> Option<(BusinessTier, &str)> {
    let trimmed = strip_list_prefix(line);
    for (prefix, tier) in [
        ("L0", BusinessTier::L0),
        ("L1", BusinessTier::L1),
        ("L2", BusinessTier::L2),
        ("L3", BusinessTier::L3),
    ] {
        if let Some(after) = trimmed.strip_prefix(prefix) {
            let after_trim = after.trim_start();
            if let Some(rest) = after_trim
                .strip_prefix(':')
                .or_else(|| after_trim.strip_prefix('：'))
                .or_else(|| after_trim.strip_prefix('-'))
            {
                return Some((tier, rest.trim()));
            }
            // Handle `L0 核心业务：...` or `L0 (核心): ...`
            if let Some(pos) = after_trim.find(':').or_else(|| after_trim.find('：')) {
                if pos <= 24 {
                    let delim_len = if after_trim[pos..].starts_with('：') { 3 } else { 1 };
                    return Some((tier, after_trim[pos + delim_len..].trim()));
                }
            }
        }
    }
    None
}

fn parse_inline_severity_line(line: &str) -> Option<(PolicySeverity, &str)> {
    let trimmed = strip_list_prefix(line);
    for (prefixes, sev) in [
        (&["严重", "Critical", "critical"][..], PolicySeverity::Critical),
        (&["高危", "High", "high"][..], PolicySeverity::High),
        (&["中危", "Medium", "medium"][..], PolicySeverity::Medium),
        (&["低危", "Low", "low"][..], PolicySeverity::Low),
        (&["忽略", "不收", "不收录", "Ignore", "ignore"][..], PolicySeverity::Ignore),
    ] {
        for p in prefixes {
            if let Some(after) = trimmed.strip_prefix(p) {
                let after_trim = after.trim_start();
                if let Some(rest) = after_trim
                    .strip_prefix(':')
                    .or_else(|| after_trim.strip_prefix('：'))
                {
                    return Some((sev, rest.trim()));
                }
                if after_trim.starts_with('(') || after_trim.starts_with('（') {
                    if let Some(pos) = after_trim.find(':').or_else(|| after_trim.find('：')) {
                        if pos <= 24 {
                            let delim_len = if after_trim[pos..].starts_with('：') { 3 } else { 1 };
                            return Some((sev, after_trim[pos + delim_len..].trim()));
                        }
                    }
                }
            }
        }
    }
    None
}

fn strip_list_prefix(s: &str) -> &str {
    let mut t = s.trim();
    for p in ["- ", "* ", "+ ", "• ", "· "] {
        if let Some(rest) = t.strip_prefix(p) {
            t = rest.trim();
        }
    }
    // Strip leading numeric list prefix like `1. ` or `1、`
    let digit_len = t.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digit_len > 0 && digit_len <= 2 {
        let rest = &t[digit_len..];
        if let Some(after) = rest
            .strip_prefix(". ")
            .or_else(|| rest.strip_prefix('.'))
            .or_else(|| rest.strip_prefix('、'))
            .or_else(|| rest.strip_prefix(')'))
            .or_else(|| rest.strip_prefix('）'))
        {
            return after.trim();
        }
    }
    t
}

fn push_split_items(target: &mut Vec<String>, text: &str) {
    for part in text.split(|c: char| matches!(c, '、' | '；' | ';' | '，' | ',')) {
        let clean = part.trim();
        if !clean.is_empty() {
            push_unique(target, clean);
        }
    }
}

fn push_unique(target: &mut Vec<String>, item: &str) {
    let clean = item.trim();
    if !clean.is_empty() && !target.iter().any(|x| x == clean) {
        target.push(clean.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BILISRC_SAMPLE: &str = r#"
# 哔哩哔哩安全应急响应中心 (BILISRC) 漏洞处理和评分标准 v1.8

## 授权范围
- *.bilibili.com
- *.biligame.com
- *.bilibiligame.net

## 业务重要等级
- L0 核心：主站视频观看/登录授权、支付平台、花火平台、会员购、游戏中心
- L1 重要：主站投稿/用户信息、猫耳、漫画、游戏后台、大会员
- L2 一般：收藏/专栏/OA/运维平台/小程序
- L3 其他：测试环境、客服系统、待下线系统

## 漏洞评分标准
- 严重：核心系统 RCE/Webshell、10w+ 明文三要素敏感数据、无交互任意核心账号接管/资金消费
- 高危：一般系统 RCE、核心业务敏感越权/管理后台绕过、有回显内网敏感 SSRF
- 中危：需交互存储 XSS、普通越权、一般敏感源码/日志泄露、通内网少敏感 SSRF
- 低危：本地 DoS、轻微信息泄露(PHPinfo/路径)、反射 XSS / URL 跳转
- 忽略：无证据猜测、仅内网 IP/域名泄露、Self-XSS、Web Server 低版本扫描、半年内已知 nday、非本厂第三方供应商

## 去重规则
1. 同一漏洞源计 1 个
2. 同系统同类型最多收前 3 个
3. 弱口令仅区分管理/非管理各收 1 个

## 测试红线与禁止行为
1. SQL 注入禁止读取表数据，严禁对 UPDATE/DELETE/INSERT 使用自动化工具
2. 越权验证读取真实数据不得超过 5 组，严禁影响线上正常用户
3. RCE 仅允许上传纯文本证明文件，严禁上传 webshell 或反弹 shell，严禁读取源码
4. 严禁内网扫描、横向探测与主机提权
5. AK/SK 泄露严禁深入业务验证危害
6. 严禁 DDoS 或高并发自动化扫描导致业务异常
"#;

    #[test]
    fn extractor_parses_bilisrc_v18_and_builds_under_150_token_redline() {
        let policy = PolicyExtractor::extract_from_text(BILISRC_SAMPLE);
        assert!(policy.program_name.contains("BILISRC"));
        assert_eq!(policy.version, "1.8");
        assert!(policy.authorized_scope.contains(&"*.bilibili.com".to_string()));
        assert!(!policy.business_tiers.l0.is_empty());
        assert!(!policy.severity_rubric.ignore.is_empty());
        assert!(policy.prohibited_actions.len() >= 4);

        let redline = policy.build_redline_summary(150);
        assert!(estimate_tokens(&redline) <= 150, "redline tokens={}", estimate_tokens(&redline));
        assert!(redline.contains("BILISRC"));
    }

    #[test]
    fn grades_internal_ip_only_as_ignore_and_blocks_prohibited_actions() {
        let policy = PolicyExtractor::extract_from_text(BILISRC_SAMPLE);

        let ip_grade = policy.match_finding_severity(
            "响应头仅内网 IP 泄露",
            "HTTP X-Backend-Server 头返回 10.23.4.5 内网IP，无其他危害",
            Some(BusinessTier::L1),
        );
        assert_eq!(ip_grade.severity, PolicySeverity::Ignore);
        assert!(ip_grade.is_ignored);
        assert!(ip_grade.matched_clause.contains("内网"));

        let rce_grade = policy.match_finding_severity(
            "支付平台远程代码执行 RCE",
            "主站支付平台核心系统存在 RCE 漏洞",
            Some(BusinessTier::L0),
        );
        assert_eq!(rce_grade.severity, PolicySeverity::Critical);

        assert!(policy.check_prohibited_command("sqlmap -u https://a.bilibili.com?id=1 --dump").is_some());
        assert!(policy.check_prohibited_command("curl -F file=@shell.jsp https://a.bilibili.com/upload").is_some());
        assert!(policy.check_prohibited_command("nmap -sS 10.0.0.0/24").is_some());
        assert!(policy.check_prohibited_command("for i in {1..20}; do curl https://a.bilibili.com/u/$i; done").is_some());
        assert!(policy.check_idor_record_count(6).is_some());
        assert!(policy.check_idor_record_count(3).is_none());
        assert!(policy.check_prohibited_command("sqlmap -u https://a.bilibili.com?id=1 --batch").is_none());
    }

    #[test]
    fn src_report_summary_validator_rejects_urls_and_payloads() {
        let clean = "某业务模块在查询个人资料接口中未对当前登录态与目标资源归属关系进行服务端校验，导致认证用户可通过修改对象标识符越权读取其他用户的脱敏资料，影响业务数据机密性。";
        assert!(validate_src_report_summary(clean).valid);

        let with_url = "https://api.bilibili.com/x/user/info 接口存在越权访问漏洞。";
        let r1 = validate_src_report_summary(with_url);
        assert!(!r1.valid);
        assert!(r1.violations.iter().any(|v| v.kind == "url_detected"));

        let with_payload = "输入 <script>alert(1)</script> 或 ' OR 1=1 可触发漏洞。";
        let r2 = validate_src_report_summary(with_payload);
        assert!(!r2.valid);
        assert!(r2.violations.iter().any(|v| v.kind == "exploit_payload_detected"));
    }

    #[test]
    fn extractor_handles_real_kangxi_radical_multicolumn_bilisrc_pdf() {
        // Real `pdftotext -layout` excerpt containing Kangxi Radicals (`⾼`, `核⼼`, `禁⽌`, `⼆`, `⽂档版本`, `⻛险`, `⻚`)
        // plus multi-column Business Tier table, CVSS noise table, and Threat Intel section.
        let pdf_layout_text = "\
BILISRC 漏洞处理和评分标准

撰写     哔哩哔哩安全应急响应中⼼
⽂档版本   1.8
更新⽇期   2026-07-23
\u{000C}适⽤范围
该评分标准仅⽤于对哔哩哔哩产品和业务有影响的威胁情报和安全问题。域名包括但不限于 *.bilibili.com、
*.biligame.com、*.bilibiligame.net。

⼀、安全漏洞评分标准
1、业务重要等级
   评估维度     ⼦项      具体说明                 严重    ⾼危   中危    低危
   业务等级     核⼼场景-   1、主站视频观看、评论、弹幕、                       酌情
            L0      ⽤户登录与授权                               评定
                    2、主站 APP 推荐⻚
                    3、游戏中⼼
                    4、⽀付平台
            重要场景-   1、主站投稿、动态、⽤户信息
            L1      2、猫⽿平台及客户端
         ⼀般场景-   1、办公 OA 类平台               -
         L2      2、系统运维类平台
         其他场景-   1、测试环境系统              -       -
         L3      2、客服系统
  数据     重要数据    1、⽤户数据：真实姓名、身份证号
2、技术维度评分准则
  评估维度   ⼦项      具体说明                     严重      ⾼危      中危   低危
  影响性    完整性    ⾼：攻击者可以修改所有数据       -   -
3、漏洞评估说明
【漏洞重复标准】
 1) 同⼀个漏洞源产⽣的多个漏洞⼀般计漏洞数量为⼀个。此类问题请合并提交。
 2) 同⼀系统同⼀类型/利⽤⼿段相似的多个漏洞，只收取前三个。
【降级场景】
 1) ⽆法稳定复现的漏洞。
【漏洞等级定义】
根据漏洞的危害程度将漏洞等级分为【严重】、【⾼危】、【中危】、【低危】、【忽略】五个等级。
Ø   严重
    1) 直接获取核⼼系统权限的漏洞。包括但不仅限于远程命令执⾏、上传获取 Webshell。
    2) 泄露 10w 条以上可遍历的重要敏感信息。
Ø   ⾼危
    1) 直接获取⼀般系统权限的漏洞。包括但不仅限于远程命令执⾏。
    2) 核⼼业务敏感信息越权操作，获取⼤量内⽹敏感信息的 SSRF。
Ø   中危
    1) 需交互或其他前置条件才能影响⽤户的存储型 XSS。
    2) 普通越权操作。
Ø   低危
    1) 轻微信息泄漏，包括路径信息泄漏、PHPinfo。
Ø   忽略
    1) ⽆法利⽤的扫描器报告、Self-XSS、内⽹ IP 地址/域名泄漏。
    2) ⾮ B 站研发/运维的第三⽅供应商漏洞不收取。
\u{000C}⼆、测试禁⽌⾏为
 4. SQL 注⼊漏洞禁⽌读取表结构和表内数据，对于 UPDATE、DELETE、
   INSERT 等注⼊类型，禁⽌使⽤⾃动化⼯具进⾏测试。
 5. 越权漏洞禁⽌进⾏批量读取，允许读取到的真实数据不超过 5 组。
 9. 如果外⽹服务器可以 shell，禁⽌上传 webshell 或反弹 webshell。
 10. 禁⽌进⾏内⽹渗透⾏为，如内⽹扫描、横向探测、主机提权。
 17. AK/SK 泄露信息严禁⾃⾏深⼊业务验证危害。
 18. 发现在测试中存在以上严格禁⽌⾏为的相关处置⽅法：
    a. 取消单个漏洞/情报奖励
三、安全情报评分标准
【严重情报】对核⼼业务造成重⼤影响的威胁情报。
";

        let policy = PolicyExtractor::extract_from_text(pdf_layout_text);
        assert_eq!(policy.program_name, "哔哩哔哩安全应急响应中心 (BILISRC)");
        assert_eq!(policy.version, "1.8");
        assert!(policy.authorized_scope.contains(&"*.bilibili.com".to_string()));
        assert!(policy.authorized_scope.contains(&"*.biligame.com".to_string()));
        assert!(policy.authorized_scope.contains(&"*.bilibiligame.net".to_string()));

        // Business tiers L0..L3 cleanly extracted (no Kangxi radicals, no table noise, no data-sensitivity leak)
        assert_eq!(policy.business_tiers.l0.len(), 4);
        assert!(policy.business_tiers.l0[0].contains("主站视频观看"));
        assert!(policy.business_tiers.l0[0].contains("用户登录与授权"));
        assert!(policy.business_tiers.l0[1].contains("推荐页"));
        assert_eq!(policy.business_tiers.l1.len(), 2);
        assert_eq!(policy.business_tiers.l2.len(), 2);
        assert_eq!(policy.business_tiers.l3.len(), 2);
        assert!(!policy.business_tiers.l3.iter().any(|s| s.contains("用户数据")));

        // Severity rubrics accurately split across all 5 buckets without CVSS/Prohibited/ThreatIntel pollution
        assert_eq!(policy.severity_rubric.critical.len(), 2);
        assert_eq!(policy.severity_rubric.high.len(), 2);
        assert_eq!(policy.severity_rubric.medium.len(), 2);
        assert_eq!(policy.severity_rubric.low.len(), 1);
        assert_eq!(policy.severity_rubric.ignore.len(), 2);
        assert!(!policy.severity_rubric.critical.iter().any(|s| s.contains("完整性")));
        assert!(!policy.severity_rubric.ignore.iter().any(|s| s.contains("测试禁止行为")));
        assert!(!policy.severity_rubric.ignore.iter().any(|s| s.contains("安全情报")));

        // Dedup & Prohibited preserved in order with wrapped lines merged
        assert_eq!(policy.dedup_rules.len(), 2);
        assert_eq!(policy.prohibited_actions.len(), 5);
        assert!(policy.prohibited_actions[0].contains("SQL 注入"));
        assert!(policy.prohibited_actions[0].contains("自动化工具"));
        assert!(!policy.prohibited_actions.iter().any(|s| s.contains("取消单个漏洞")));

        // Verify internal-IP ignore rule works on normalized policy
        let grade = policy.match_finding_severity("仅内网 IP 泄露", "响应头泄露 10.1.2.3 内网IP", Some(BusinessTier::L1));
        assert_eq!(grade.severity, PolicySeverity::Ignore);
        assert!(grade.is_ignored);
    }
}
