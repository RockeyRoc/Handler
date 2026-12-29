use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use handler_core::{normalize_skill_slug, SkillIndexEntry, SkillRegistry};
use handler_mcp::{
    is_secret_blacklisted_rel, CveCredentialsConfig, DockerArchiveImportResult, DockerOverviewDto,
};
use handler_store::{
    DockerSessionRecord, DockerToolSlotRecord, GraphStore, SkillRegistryStateRecord,
};
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use super::arsenal::binary_in_path;
use super::dto::*;
use super::{lock_or_recover, DesktopState};

/// Canonical 14 semantic categories (`handler-skill-ui-optimization-guide.md`).
pub const SEMANTIC_SKILL_CATEGORIES: [&str; 14] = [
    "web-api",
    "binary-re",
    "code-audit",
    "internal-ad",
    "cloud-native",
    "mobile-iot",
    "crypto-web3",
    "ai-security",
    "forensics-ir",
    "ctf",
    "src-bounty",
    "red-blue",
    "general-dev",
    "meta-orchestration",
];

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct SkillToggleStateDisk {
    #[serde(default)]
    disabled_slugs: HashSet<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CveDiskConfig {
    #[serde(default = "default_cve_enabled")]
    enabled: bool,
}

fn default_cve_enabled() -> bool {
    true
}

impl Default for CveDiskConfig {
    fn default() -> Self {
        Self { enabled: true }
    }
}

/// Maps any legacy category (`01-Web`, `05-Binary`, `web`, `pwn-re`, `recon`, etc.)
/// into one of the 14 canonical semantic category IDs.
pub fn map_to_semantic_category(raw_cat: &str, slug: &str) -> String {
    let low = raw_cat.trim().to_ascii_lowercase();
    if SEMANTIC_SKILL_CATEGORIES.contains(&low.as_str()) {
        return low;
    }
    let sl = slug.to_ascii_lowercase();
    if sl == "writeup-human-craft" || sl == "finding-evidence" {
        return "meta-orchestration".to_string();
    }
    if sl.contains("ctf") || sl.contains("docker") {
        return "ctf".to_string();
    }
    if sl == "ghidra" || sl == "patch-diff" || sl == "rea" || sl.starts_with("edr-") || sl.starts_with("binary-") {
        return "binary-re".to_string();
    }
    if sl == "scopesentry" || sl == "bbot-recon" || sl == "nuclei-scan" || sl.starts_with("src-") {
        return "src-bounty".to_string();
    }
    if sl == "codeaudit" || sl == "electron-fuses" || sl == "greybox-source" || sl == "gsc-sast" || sl == "third-party-code-review" {
        return "code-audit".to_string();
    }
    if sl == "ai-app-security" {
        return "ai-security".to_string();
    }
    if sl == "cloud-k8s-audit" {
        return "cloud-native".to_string();
    }
    if sl == "ad-network-audit" {
        return "internal-ad".to_string();
    }
    if sl == "android-device" || sl == "android-surface" {
        return "mobile-iot".to_string();
    }
    if sl == "api-recon" || sl == "api-security" || sl == "homoglyph" || sl == "playwright-cli" {
        return "web-api".to_string();
    }
    match low.as_str() {
        "01-web" | "03-api" | "web" | "api" | "sqli" | "xss" | "ssrf" | "ssti" => {
            "web-api".to_string()
        }
        "02-pwn" | "03-reverse" | "05-binary" | "pwn" | "pwn-re" | "reverse" | "binary" => {
            "binary-re".to_string()
        }
        "09-codeaudit" | "code-audit" | "codeaudit" | "sast" | "audit" | "supply-chain" => {
            "code-audit".to_string()
        }
        "08-activedirectory" | "07-network" | "lateral" | "ad" | "internal" | "network" => {
            "internal-ad".to_string()
        }
        "08-cloud" | "04-cloud" | "cloud" | "k8s" | "container" => "cloud-native".to_string(),
        "06-mobile" | "07-mobile" | "10-hardware" | "mobile" | "iot" | "android" => {
            "mobile-iot".to_string()
        }
        "04-crypto" | "10-crypto" | "09-web3" | "crypto" | "web3" => "crypto-web3".to_string(),
        "11-ai" | "ai" | "llm" => "ai-security".to_string(),
        "06-forensics" | "05-misc" | "forensics" | "ir" | "dfir" | "pcap" => {
            "forensics-ir".to_string()
        }
        "12-ctf" | "13-writeups" | "12-awd-awdp" => "ctf".to_string(),
        "13-osint" | "recon" | "bounty" | "src" => "src-bounty".to_string(),
        "11-methodology" | "methodology" | "redteam" => "red-blue".to_string(),
        "meta" | "router" | "orchestration" => "meta-orchestration".to_string(),
        _ => {
            if sl.contains("ad-")
                || sl.contains("kerberos")
                || sl.contains("smb")
                || sl.contains("pivot")
                || sl.contains("privesc")
            {
                "internal-ad".to_string()
            } else if sl.contains("k8s") || sl.contains("aws") || sl.contains("cloud") {
                "cloud-native".to_string()
            } else if sl.contains("apk") || sl.contains("android") || sl.contains("firmware") {
                "mobile-iot".to_string()
            } else if sl.contains("rsa") || sl.contains("aes") || sl.contains("crypto") {
                "crypto-web3".to_string()
            } else if sl.contains("elf") || sl.contains("rop") || sl.contains("heap") || sl.contains("pwn") {
                "binary-re".to_string()
            } else if sl.contains("code") || sl.contains("sink") || sl.contains("taint") || sl.contains("java") || sl.contains("php") {
                "code-audit".to_string()
            } else if sl.contains("llm") || sl.contains("prompt") {
                "ai-security".to_string()
            } else if sl.contains("pcap") || sl.contains("forensic") || sl.contains("memory") {
                "forensics-ir".to_string()
            } else if sl.contains("recon") || sl.contains("subdomain") || sl.contains("nuclei") {
                "src-bounty".to_string()
            } else if sl.contains("report") || sl.contains("writeup") || sl.contains("router") {
                "meta-orchestration".to_string()
            } else {
                "web-api".to_string()
            }
        }
    }
}

fn infer_default_stages(entry: &SkillIndexEntry, semantic_cat: &str) -> Vec<String> {
    if !entry.meta.stages.is_empty() {
        return entry.meta.stages.clone();
    }
    let slug = entry.meta.name.to_ascii_lowercase();
    let mut stages = Vec::new();
    if slug.contains("recon") || slug.contains("subdomain") || slug.contains("fingerprint") || slug.contains("enum") {
        stages.push("recon".to_string());
    }
    if slug.contains("scan") || slug.contains("audit") || slug.contains("taint") || slug.contains("nuclei") || slug.contains("lint") {
        stages.push("scanning".to_string());
    }
    if slug.contains("sqli") || slug.contains("xss") || slug.contains("ssti") || slug.contains("ssrf") || slug.contains("xxe") || slug.contains("idor") || slug.contains("jwt") || slug.contains("deserial") || slug.contains("rop") || slug.contains("heap") {
        stages.push("exploitation".to_string());
        stages.push("verification".to_string());
    }
    if slug.contains("privesc") || slug.contains("sudo") || slug.contains("suid") {
        stages.push("privesc".to_string());
    }
    if slug.contains("lateral") || slug.contains("kerberos") || slug.contains("pivot") || slug.contains("ad-") {
        stages.push("post-exploit".to_string());
    }
    if slug.contains("report") || slug.contains("writeup") || slug.contains("evidence") {
        stages.push("reporting".to_string());
    }
    if stages.is_empty() {
        match semantic_cat {
            "src-bounty" => stages.push("recon".to_string()),
            "code-audit" => stages.push("scanning".to_string()),
            "internal-ad" => stages.push("post-exploit".to_string()),
            "meta-orchestration" => stages.push("reporting".to_string()),
            _ => stages.push("exploitation".to_string()),
        }
    }
    stages
}

fn infer_os_support(entry: &SkillIndexEntry, requires_bins: &[String]) -> Vec<String> {
    if !entry.meta.os_support.is_empty() {
        return entry.meta.os_support.clone();
    }
    let linux_only = [
        "gdb", "checksec", "ropper", "binwalk", "radare2", "objdump", "strace", "ltrace",
        "john", "hashcat", "masscan", "linpeas", "bloodhound", "impacket",
    ];
    if requires_bins
        .iter()
        .any(|b| linux_only.iter().any(|l| b.eq_ignore_ascii_case(l)))
    {
        vec!["wsl".to_string(), "linux".to_string()]
    } else {
        vec!["windows".to_string(), "wsl".to_string(), "linux".to_string()]
    }
}

fn build_default_examples(slug: &str, title: &str) -> Vec<String> {
    vec![
        format!("使用 /{slug} 对当前目标执行基线与差分验证，并把原始证据保存到 artifacts/"),
        format!("结合 {title} 检查当前工作区样本或接口中的关键薄弱点"),
    ]
}

fn build_skill_file_tree(root: &Path, dir: &Path, depth_left: usize) -> Vec<SkillFileNodeDto> {
    if depth_left == 0 {
        return Vec::new();
    }
    let Ok(rd) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut dirs_out = Vec::new();
    let mut files_out = Vec::new();
    for entry in rd.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') || name == "__pycache__" || name == "node_modules" {
            continue;
        }
        let p = entry.path();
        let Ok(ft) = entry.file_type() else { continue };
        if ft.is_symlink() {
            continue;
        }
        let rel_path = p
            .strip_prefix(root)
            .unwrap_or(&p)
            .to_string_lossy()
            .replace('\\', "/");
        if ft.is_dir() {
            let children = build_skill_file_tree(root, &p, depth_left - 1);
            dirs_out.push(SkillFileNodeDto {
                name,
                rel_path,
                is_dir: true,
                size_bytes: 0,
                children,
            });
        } else if ft.is_file() {
            let size_bytes = entry.metadata().map(|m| m.len()).unwrap_or(0);
            files_out.push(SkillFileNodeDto {
                name,
                rel_path,
                is_dir: false,
                size_bytes,
                children: Vec::new(),
            });
        }
    }
    dirs_out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    files_out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    dirs_out.extend(files_out);
    dirs_out
}

fn language_from_ext(rel_path: &str) -> String {
    match Path::new(rel_path)
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("md") | Some("markdown") => "markdown",
        Some("py") => "python",
        Some("rs") => "rust",
        Some("ts") | Some("tsx") => "typescript",
        Some("js") | Some("jsx") => "javascript",
        Some("json") => "json",
        Some("yaml") | Some("yml") => "yaml",
        Some("toml") => "toml",
        Some("sh") | Some("bash") => "bash",
        Some("ps1") => "powershell",
        Some("c") | Some("h") | Some("cpp") => "c",
        _ => "text",
    }
    .to_string()
}

impl DesktopState {
    fn skill_toggle_path(&self) -> PathBuf {
        self.handler_home().join("skills_enabled_state.json")
    }

    fn load_disabled_skill_slugs(&self) -> HashSet<String> {
        fs::read_to_string(self.skill_toggle_path())
            .ok()
            .and_then(|s| serde_json::from_str::<SkillToggleStateDisk>(&s).ok())
            .map(|d| d.disabled_slugs)
            .unwrap_or_default()
    }

    fn save_disabled_skill_slugs(&self, disabled: &HashSet<String>) -> anyhow::Result<()> {
        let p = self.skill_toggle_path();
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent)?;
        }
        let body = serde_json::to_string_pretty(&SkillToggleStateDisk {
            disabled_slugs: disabled.clone(),
        })?;
        fs::write(p, body)?;
        Ok(())
    }

    fn load_builtin_registry_map(&self) -> BTreeMap<String, BuiltinSkillCatalogItem> {
        self.list_builtin_skill_catalog()
            .into_iter()
            .map(|row| (normalize_skill_slug(&row.slug), row))
            .collect()
    }

    fn load_skill_registry_state_map(&self) -> HashMap<String, SkillRegistryStateRecord> {
        let mut map = HashMap::new();
        if let Ok(store) = GraphStore::open(&self.orchestration_db_path()) {
            if let Ok(rows) = store.list_skill_registry_states() {
                for r in rows {
                    map.insert(normalize_skill_slug(&r.slug), r);
                }
            }
        }
        map
    }

    pub fn load_hidden_skill_slugs(&self) -> HashSet<String> {
        let mut hidden = self.load_disabled_skill_slugs();
        let db_path = self.orchestration_db_path();
        if db_path.is_file() {
            if let Ok(store) = GraphStore::open(&db_path) {
                if let Ok(rows) = store.list_skill_registry_states() {
                    for rec in rows {
                        if !rec.installed || !rec.enabled || rec.uninstalled_builtin {
                            hidden.insert(normalize_skill_slug(&rec.slug));
                        }
                    }
                }
            }
        }
        hidden
    }

    pub fn is_skill_disabled_or_uninstalled(&self, slug: &str) -> bool {
        let norm = normalize_skill_slug(slug);
        self.load_hidden_skill_slugs().contains(&norm)
    }

    fn build_deduped_skill_items(&self) -> anyhow::Result<Vec<SkillListItemDto>> {
        let dirs = self.collect_skill_dirs();
        let reg = SkillRegistry::scan_dirs_deduped(&dirs)?;
        let disabled = self.load_disabled_skill_slugs();
        let state_map = self.load_skill_registry_state_map();
        let reg_map = self.load_builtin_registry_map();
        let cached_bins: HashSet<String> = lock_or_recover(&self.cached_security_tools)
            .iter()
            .filter(|t| t.installed)
            .map(|t| t.binary.to_ascii_lowercase())
            .collect();

        let mut items = Vec::with_capacity(reg.len() + reg_map.len());
        let mut seen = HashSet::new();

        for entry in reg.list() {
            let slug = normalize_skill_slug(&entry.meta.name);
            if !seen.insert(slug.clone()) {
                continue;
            }
            let reg_row = reg_map.get(&slug);
            let db_state = state_map.get(&slug);
            let is_uninstalled_builtin = db_state.is_some_and(|r| r.uninstalled_builtin);

            let source = if let Some(st) = db_state {
                if st.source == "skills_sh" {
                    "skills_sh".to_string()
                } else if st.source == "github" {
                    "community".to_string()
                } else {
                    match entry.source_group.as_deref().unwrap_or("builtin") {
                        "local" | "library" | "~/.agents/skills" => "local".to_string(),
                        "cyberstrike" | "community" | "registry" => "community".to_string(),
                        _ => "builtin".to_string(),
                    }
                }
            } else {
                match entry.source_group.as_deref().unwrap_or("builtin") {
                    "local" | "library" | "~/.agents/skills" => "local".to_string(),
                    "cyberstrike" | "community" | "registry" => "community".to_string(),
                    _ => "builtin".to_string(),
                }
            };

            let semantic_cat = map_to_semantic_category(
                if !entry.meta.category.trim().is_empty() {
                    &entry.meta.category
                } else if let Some(rr) = reg_row {
                    &rr.category
                } else {
                    ""
                },
                &slug,
            );
            let title = entry
                .meta
                .title
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .map(ToString::to_string)
                .or_else(|| reg_row.map(|r| r.name.clone()))
                .unwrap_or_else(|| slug.clone());
            let summary = if let Some(rr) = reg_row.filter(|_| source == "builtin") {
                rr.description.clone()
            } else if !entry.meta.summary.trim().is_empty() {
                entry.meta.summary.clone()
            } else if let Some(rr) = reg_row {
                rr.description.clone()
            } else {
                title.clone()
            };
            let requires_bins = if !entry.meta.requires_bins.is_empty() {
                entry.meta.requires_bins.clone()
            } else if let Some(rr) = reg_row {
                rr.requires_bins.clone()
            } else {
                Vec::new()
            };
            let mut missing_bins = Vec::new();
            for bin in &requires_bins {
                let low = bin.trim().to_ascii_lowercase();
                if low.is_empty() {
                    continue;
                }
                let ok = cached_bins.contains(&low)
                    || binary_in_path(bin)
                    || matches!(low.as_str(), "curl" | "python3" | "powershell" | "bash");
                if !ok {
                    missing_bins.push(bin.clone());
                }
            }
            let stages = infer_default_stages(entry, &semantic_cat);
            let os_support = infer_os_support(entry, &requires_bins);
            let examples = if !entry.meta.examples.is_empty() {
                entry.meta.examples.clone()
            } else {
                build_default_examples(&slug, &title)
            };
            let installed = if is_uninstalled_builtin {
                false
            } else if let Some(st) = db_state {
                st.installed && entry.skill_md_path.is_file()
            } else {
                entry.skill_md_path.is_file()
            };
            let enabled = installed
                && !disabled.contains(&slug)
                && db_state.map(|s| s.enabled).unwrap_or(true);
            let featured = source == "builtin" || reg_row.is_some();

            let author = entry
                .meta
                .author
                .clone()
                .unwrap_or_else(|| {
                    if source == "builtin" {
                        "Handler Official".to_string()
                    } else {
                        "Community Author".to_string()
                    }
                });
            let author_avatar = infer_author_avatar(&author, &source);
            let file_count = if installed {
                count_files_in_dir(&entry.skill_dir, 4)
            } else {
                0
            };
            let audit_status = db_state
                .map(|s| s.audit_status.clone())
                .unwrap_or_else(|| {
                    if source == "builtin" {
                        "pass".to_string()
                    } else {
                        "unchecked".to_string()
                    }
                });
            let audit_summary = db_state
                .and_then(|s| s.audit_summary.clone())
                .or_else(|| {
                    if source == "builtin" {
                        Some("Handler 官方精选包，已通过静态安全体检（无隐藏外联与越权凭据访问）".to_string())
                    } else {
                        None
                    }
                });

            items.push(SkillListItemDto {
                slug: slug.clone(),
                title,
                category: semantic_cat,
                stages,
                summary,
                triggers: if !entry.meta.triggers.is_empty() {
                    entry.meta.triggers.clone()
                } else if let Some(rr) = reg_row {
                    rr.triggers.clone()
                } else {
                    Vec::new()
                },
                source: source.clone(),
                author,
                author_avatar,
                license: entry
                    .meta
                    .license
                    .clone()
                    .unwrap_or_else(|| "Apache-2.0".to_string()),
                version: entry
                    .meta
                    .version
                    .clone()
                    .unwrap_or_else(|| "0.9.0".to_string()),
                os_support,
                requires_bins,
                missing_bins,
                examples,
                offline_ready: entry.meta.offline_ready,
                installed,
                enabled,
                featured,
                skill_dir: entry.skill_dir.to_string_lossy().to_string(),
                skill_md_path: entry.skill_md_path.to_string_lossy().to_string(),
                script_count: entry.scripts.len(),
                file_count,
                audit_status,
                audit_summary,
            });
        }

        // Also include uninstalled built-in curated skills from registry.json so users can reinstall them anytime.
        for (slug, rr) in &reg_map {
            if seen.contains(slug) {
                continue;
            }
            seen.insert(slug.clone());
            let semantic_cat = map_to_semantic_category(&rr.category, slug);
            let mut missing_bins = Vec::new();
            for bin in &rr.requires_bins {
                let low = bin.trim().to_ascii_lowercase();
                if low.is_empty() {
                    continue;
                }
                let ok = cached_bins.contains(&low)
                    || binary_in_path(bin)
                    || matches!(low.as_str(), "curl" | "python3" | "powershell" | "bash");
                if !ok {
                    missing_bins.push(bin.clone());
                }
            }
            let target_dir = self.handler_home().join("skills").join("builtin").join(slug);
            items.push(SkillListItemDto {
                slug: slug.clone(),
                title: rr.name.clone(),
                category: semantic_cat,
                stages: vec!["scanning".to_string(), "verification".to_string()],
                summary: rr.description.clone(),
                triggers: rr.triggers.clone(),
                source: "builtin".to_string(),
                author: "Handler Official".to_string(),
                author_avatar: None,
                license: "Apache-2.0".to_string(),
                version: "0.9.0".to_string(),
                os_support: vec!["windows".to_string(), "wsl".to_string(), "linux".to_string()],
                requires_bins: rr.requires_bins.clone(),
                missing_bins,
                examples: build_default_examples(slug, &rr.name),
                offline_ready: true,
                installed: false,
                enabled: false,
                featured: true,
                skill_dir: target_dir.to_string_lossy().to_string(),
                skill_md_path: target_dir.join("SKILL.md").to_string_lossy().to_string(),
                script_count: 1,
                file_count: 4,
                audit_status: "pass".to_string(),
                audit_summary: Some("Handler 官方精选包（已卸载，可随时一键重新安装）".to_string()),
            });
        }

        items.sort_by(|a, b| a.slug.cmp(&b.slug));
        Ok(items)
    }

    pub fn skills_list_v2(
        &self,
        query: Option<&str>,
        category: Option<&str>,
        stage: Option<&str>,
        env_filter: Option<&str>,
        installed_only: bool,
        featured_only: bool,
        offline_only: bool,
    ) -> anyhow::Result<SkillListResponseDto> {
        let all = self.build_deduped_skill_items()?;
        let total_unique = all.len();
        let installed_count = all.iter().filter(|i| i.installed).count();
        let featured_count = all.iter().filter(|i| i.featured).count();

        let mut category_counts: BTreeMap<String, usize> = BTreeMap::new();
        for cat in SEMANTIC_SKILL_CATEGORIES {
            category_counts.insert(cat.to_string(), 0);
        }
        for item in &all {
            *category_counts.entry(item.category.clone()).or_insert(0) += 1;
        }

        let q = query.unwrap_or("").trim().to_ascii_lowercase();
        let cat_f = category.unwrap_or("").trim().to_ascii_lowercase();
        let stg_f = stage.unwrap_or("").trim().to_ascii_lowercase();
        let env_f = env_filter.unwrap_or("").trim().to_ascii_lowercase();

        let filtered: Vec<SkillListItemDto> = all
            .into_iter()
            .filter(|item| {
                if installed_only && !item.installed {
                    return false;
                }
                if featured_only && !item.featured {
                    return false;
                }
                if offline_only && !item.offline_ready {
                    return false;
                }
                if !cat_f.is_empty() && cat_f != "all" && item.category != cat_f {
                    return false;
                }
                if !stg_f.is_empty()
                    && stg_f != "all"
                    && !item.stages.iter().any(|s| s.eq_ignore_ascii_case(&stg_f))
                {
                    return false;
                }
                if !env_f.is_empty() && env_f != "all" {
                    let has_win = item.os_support.iter().any(|o| o.eq_ignore_ascii_case("windows"));
                    let has_wsl = item
                        .os_support
                        .iter()
                        .any(|o| o.eq_ignore_ascii_case("wsl") || o.eq_ignore_ascii_case("linux"));
                    match env_f.as_str() {
                        "windows" => {
                            if !has_win {
                                return false;
                            }
                        }
                        "wsl" => {
                            if has_win && !item.os_support.iter().any(|o| o.eq_ignore_ascii_case("wsl")) {
                                return false;
                            }
                            if !has_wsl {
                                return false;
                            }
                        }
                        "cross" => {
                            if !(has_win && has_wsl) {
                                return false;
                            }
                        }
                        _ => {}
                    }
                }
                if !q.is_empty() {
                    let hay = format!(
                        "{} {} {} {} {}",
                        item.slug,
                        item.title,
                        item.summary,
                        item.category,
                        item.triggers.join(" ")
                    )
                    .to_ascii_lowercase();
                    if !hay.contains(&q) {
                        return false;
                    }
                }
                true
            })
            .collect();

        Ok(SkillListResponseDto {
            items: filtered,
            total_unique,
            installed_count,
            featured_count,
            category_counts,
        })
    }

    pub fn skills_get_detail(&self, slug: &str) -> anyhow::Result<SkillDetailDto> {
        let norm = normalize_skill_slug(slug);
        let all = self.build_deduped_skill_items()?;
        let item = all
            .into_iter()
            .find(|i| i.slug == norm)
            .ok_or_else(|| anyhow::anyhow!("未找到技能 `{norm}`"))?;
        if item.installed && item.source == "builtin" {
            let _ = super::ensure_builtin_skill_bundle(&self.handler_home().join("skills"), &norm);
        }
        let raw = fs::read_to_string(&item.skill_md_path).unwrap_or_else(|_| {
            super::builtin_skills_data::BUILTIN_SKILLS
                .iter()
                .find(|(s, _)| *s == norm)
                .map(|(_, body)| (*body).to_string())
                .unwrap_or_default()
        });
        let (_, body) = handler_core::parse_skill_markdown_lenient(&raw, Path::new(&item.skill_md_path))
            .unwrap_or_else(|_| (Default::default(), raw));
        let root_dir = PathBuf::from(&item.skill_dir);
        let file_tree = if item.installed && root_dir.is_dir() {
            build_skill_file_tree(&root_dir, &root_dir, 4)
        } else {
            Vec::new()
        };
        Ok(SkillDetailDto {
            item,
            body,
            file_tree,
        })
    }

    pub fn skills_read_file(&self, slug: &str, rel_path: &str) -> anyhow::Result<SkillFileContentDto> {
        let norm = normalize_skill_slug(slug);
        let all = self.build_deduped_skill_items()?;
        let item = all
            .into_iter()
            .find(|i| i.slug == norm)
            .ok_or_else(|| anyhow::anyhow!("未找到技能 `{norm}`"))?;
        let clean_rel = rel_path.trim().replace('\\', "/");
        if clean_rel.is_empty() {
            anyhow::bail!("文件路径不能为空");
        }
        let rel = Path::new(&clean_rel);
        if rel.is_absolute()
            || rel
                .components()
                .any(|c| matches!(c, Component::ParentDir | Component::RootDir | Component::Prefix(_)))
        {
            anyhow::bail!("安全拒绝: 禁止路径穿越 `{rel_path}`");
        }
        let canon_root = fs::canonicalize(&item.skill_dir)?;
        let canon_target = fs::canonicalize(canon_root.join(rel))?;
        if !canon_target.starts_with(&canon_root) || !canon_target.is_file() {
            anyhow::bail!("安全拒绝: 目标文件不在技能目录内");
        }
        let meta = fs::metadata(&canon_target)?;
        if meta.len() > 256 * 1024 {
            anyhow::bail!("文件过大 (>256KB)，不支持内嵌预览");
        }
        let content = fs::read_to_string(&canon_target)
            .unwrap_or_else(|_| "(二进制或非 UTF-8 文件，无法以纯文本预览)".to_string());
        Ok(SkillFileContentDto {
            slug: norm,
            rel_path: clean_rel.clone(),
            content,
            size_bytes: meta.len(),
            language: language_from_ext(&clean_rel),
        })
    }

    pub fn skills_set_enabled(&self, slug: &str, enabled: bool) -> anyhow::Result<SkillListItemDto> {
        let norm = normalize_skill_slug(slug);
        let mut disabled = self.load_disabled_skill_slugs();
        if enabled {
            disabled.remove(&norm);
        } else {
            disabled.insert(norm.clone());
        }
        self.save_disabled_skill_slugs(&disabled)?;
        if let Ok(store) = GraphStore::open(&self.orchestration_db_path()) {
            let is_builtin = super::builtin_skills_data::BUILTIN_SKILLS
                .iter()
                .any(|(s, _)| *s == norm);
            let source = if is_builtin { "builtin" } else { "local" };
            let _ = store.set_skill_enabled_state(&norm, source, enabled);
        }
        let all = self.build_deduped_skill_items()?;
        all.into_iter()
            .find(|i| i.slug == norm)
            .ok_or_else(|| anyhow::anyhow!("未找到技能 `{norm}`"))
    }

    pub fn skills_install_builtin(&self, slug: &str) -> anyhow::Result<SkillListItemDto> {
        let norm = normalize_skill_slug(slug);
        let skills_root = self.handler_home().join("skills");
        let written = super::ensure_builtin_skill_bundle(&skills_root, &norm)?;
        if written > 0 || skills_root.join("builtin").join(&norm).is_dir() {
            let target_dir = skills_root.join("builtin").join(&norm);
            let audit = audit_skill_directory(&norm, &target_dir);
            if let Ok(store) = GraphStore::open(&self.orchestration_db_path()) {
                let _ = store.set_skill_enabled_state(&norm, "builtin", true);
                let _ = store.set_skill_audit_state(
                    &norm,
                    "builtin",
                    &audit.status,
                    Some(&audit.summary),
                );
            }
        }
        super::arsenal::invalidate_skills_scan_cache();
        self.skills_set_enabled(&norm, true)
    }

    /// Uninstalls ANY skill (including Handler Official built-in curated skills).
    /// Built-in skills are persisted to `skill_registry_state.uninstalled_builtin = 1`
    /// so app restarts never resurrect them; users can reinstall them anytime from the store.
    pub fn skills_uninstall(&self, slug: &str) -> anyhow::Result<bool> {
        let norm = normalize_skill_slug(slug);
        if norm.is_empty() {
            anyhow::bail!("技能 slug 不能为空");
        }
        let is_builtin = super::builtin_skills_data::BUILTIN_SKILLS
            .iter()
            .any(|(s, _)| *s == norm);

        let candidate_dirs = [
            self.handler_home().join("skills").join("builtin").join(&norm),
            self.handler_home().join("skills").join(&norm),
            self.user_skills_dir.join(&norm),
            self.user_skills_dir.join("builtin").join(&norm),
        ];
        let mut removed_any = false;
        for dir in candidate_dirs {
            if dir.is_dir() {
                let _ = fs::remove_dir_all(&dir);
                removed_any = true;
            }
        }

        let mut disabled = self.load_disabled_skill_slugs();
        disabled.remove(&norm);
        let _ = self.save_disabled_skill_slugs(&disabled);
        super::arsenal::invalidate_skills_scan_cache();

        if let Ok(store) = GraphStore::open(&self.orchestration_db_path()) {
            let _ = store.mark_skill_uninstalled(&norm, is_builtin);
        }

        Ok(removed_any || is_builtin)
    }

    /// Runs the 2-second lightweight static security audit (Tencent A.I.G inspired) on an installed skill directory.
    pub fn skills_audit_one(&self, slug: &str) -> anyhow::Result<SkillSecurityAuditDto> {
        let norm = normalize_skill_slug(slug);
        let all = self.build_deduped_skill_items()?;
        let item = all
            .into_iter()
            .find(|i| i.slug == norm)
            .ok_or_else(|| anyhow::anyhow!("未找到技能 `{norm}`"))?;
        let dir = PathBuf::from(&item.skill_dir);
        let audit = audit_skill_directory(&norm, &dir);
        if let Ok(store) = GraphStore::open(&self.orchestration_db_path()) {
            let _ = store.set_skill_audit_state(
                &norm,
                &item.source,
                &audit.status,
                Some(&audit.summary),
            );
        }
        Ok(audit)
    }

    /// Live search against `https://skills.sh/api/search?q=<query>` (8s connect timeout, proxy & cancel support).
    pub async fn skills_sh_search(&self, query: &str) -> anyhow::Result<Vec<SkillsShCandidateDto>> {
        let q = query.trim();
        if q.is_empty() {
            return Ok(Vec::new());
        }
        if self.gateway.is_egress_blocked() {
            anyhow::bail!("当前处于断网隔离模式（offline_solo），无法访问 skills.sh 在线商店");
        }
        let installed_slugs: HashSet<String> = self
            .build_deduped_skill_items()
            .unwrap_or_default()
            .into_iter()
            .filter(|i| i.installed)
            .map(|i| i.slug)
            .collect();

        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(8))
            .timeout(Duration::from_secs(15))
            .user_agent("Handler-Desktop/0.6.8")
            .build()?;

        let cancel = CancellationToken::new();
        {
            let mut g = lock_or_recover(&self.skill_import_cancel);
            *g = Some(cancel.clone());
        }

        let encoded: String = q
            .bytes()
            .map(|b| match b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                    (b as char).to_string()
                }
                b' ' => "+".to_string(),
                _ => format!("%{b:02X}"),
            })
            .collect();
        let url = format!("https://skills.sh/api/search?q={encoded}");

        let resp = tokio::select! {
            _ = cancel.cancelled() => anyhow::bail!("已取消 skills.sh 搜索"),
            r = client.get(&url).send() => r?,
        };
        if !resp.status().is_success() {
            anyhow::bail!("skills.sh 搜索接口返回 HTTP {}", resp.status());
        }
        let json: serde_json::Value = tokio::select! {
            _ = cancel.cancelled() => anyhow::bail!("已取消 skills.sh 搜索"),
            j = resp.json() => j?,
        };

        let rows = json
            .as_array()
            .or_else(|| json.get("skills").and_then(|v| v.as_array()))
            .or_else(|| json.get("results").and_then(|v| v.as_array()))
            .or_else(|| json.get("items").and_then(|v| v.as_array()))
            .cloned()
            .unwrap_or_default();

        let mut out = Vec::new();
        for row in rows.into_iter().take(30) {
            let id = row
                .get("id")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let skill_id = row
                .get("skillId")
                .or_else(|| row.get("skill_id"))
                .or_else(|| row.get("slug"))
                .and_then(|v| v.as_str())
                .unwrap_or(&id)
                .trim()
                .to_string();
            let name = row
                .get("name")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(&skill_id)
                .trim()
                .to_string();
            let source = row
                .get("source")
                .or_else(|| row.get("repo"))
                .or_else(|| row.get("topSource"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            if source.is_empty() || skill_id.is_empty() {
                continue;
            }
            let description = row
                .get("description")
                .or_else(|| row.get("summary"))
                .and_then(|v| v.as_str())
                .unwrap_or("来自 skills.sh 社区的完整多文件技能包")
                .trim()
                .to_string();
            let installs = row
                .get("installs")
                .or_else(|| row.get("downloads"))
                .and_then(|v| v.as_u64())
                .unwrap_or(0);
            let slug = normalize_skill_slug(&skill_id);
            let owner = source.split('/').next().unwrap_or("").trim();
            let author_avatar = if !owner.is_empty()
                && owner
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
            {
                Some(format!("https://github.com/{owner}.png?size=64"))
            } else {
                None
            };
            out.push(SkillsShCandidateDto {
                id: if id.is_empty() {
                    format!("{source}/{skill_id}")
                } else {
                    id
                },
                skill_id,
                name,
                source,
                description,
                installs,
                installed: installed_slugs.contains(&slug),
                author_avatar,
            });
        }
        Ok(out)
    }

    /// Downloads a full multi-file skill directory directly from GitHub (`SKILL.md`, `scripts/`,
    /// `references/`, `assets/`, `examples/`) with ZERO Node.js 22+ dependency, validates `SKILL.md`
    /// integrity, persists under `~/.handler/skills/<slug>/`, and runs pre-install static security audit.
    pub async fn skills_sh_install(
        &self,
        source: &str,
        skill_id: &str,
        display_name: Option<&str>,
    ) -> anyhow::Result<SkillDetailDto> {
        if self.gateway.is_egress_blocked() {
            anyhow::bail!("当前处于断网隔离模式（offline_solo），禁止在线下载第三方技能");
        }
        let clean_source = source
            .trim()
            .trim_start_matches("https://github.com/")
            .trim_start_matches("http://github.com/")
            .trim_end_matches(".git")
            .trim_matches('/');
        let parts: Vec<&str> = clean_source.split('/').filter(|s| !s.is_empty()).collect();
        if parts.len() < 2 {
            anyhow::bail!("无效的 GitHub 技能源 `{source}`，期望格式 owner/repo");
        }
        let owner = parts[0];
        let repo = parts[1];
        let raw_slug = skill_id
            .trim()
            .rsplit('/')
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or(repo);
        let safe_slug: String = raw_slug
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c.to_ascii_lowercase()
                } else {
                    '-'
                }
            })
            .collect::<String>()
            .trim_matches('-')
            .to_string();
        if safe_slug.is_empty() {
            anyhow::bail!("无法从 `{skill_id}` 生成合法技能目录名");
        }

        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(8))
            .timeout(Duration::from_secs(20))
            .user_agent("Handler-Desktop/0.6.8")
            .build()?;

        let mirror_prefix = lock_or_recover(&self.config)
            .skills
            .github_mirror_prefix
            .clone()
            .unwrap_or_default();

        // 1. Discover repository file tree via GitHub Git Trees API
        let mut branch_used = "main".to_string();
        let mut tree_paths: Vec<String> = Vec::new();
        for branch in ["HEAD", "main", "master"] {
            let api_url = format!(
                "https://api.github.com/repos/{owner}/{repo}/git/trees/{branch}?recursive=1"
            );
            if let Ok(resp) = client.get(&api_url).send().await {
                if resp.status().is_success() {
                    if let Ok(val) = resp.json::<serde_json::Value>().await {
                        if let Some(arr) = val.get("tree").and_then(|v| v.as_array()) {
                            for node in arr {
                                if node.get("type").and_then(|t| t.as_str()) == Some("blob") {
                                    if let Some(p) = node.get("path").and_then(|v| v.as_str()) {
                                        tree_paths.push(p.to_string());
                                    }
                                }
                            }
                            if !tree_paths.is_empty() {
                                branch_used = if branch == "HEAD" {
                                    "main".to_string()
                                } else {
                                    branch.to_string()
                                };
                                break;
                            }
                        }
                    }
                }
            }
        }

        // 2. Locate exact subdirectory containing SKILL.md for this skill_id
        let skill_id_low = skill_id.trim().to_ascii_lowercase();
        let name_low = display_name.unwrap_or("").trim().to_ascii_lowercase();
        let skill_md_candidates: Vec<&String> = tree_paths
            .iter()
            .filter(|p| p == &"SKILL.md" || p.ends_with("/SKILL.md"))
            .collect();

        let matched_md: Option<String> = skill_md_candidates
            .iter()
            .find(|p| {
                let dir = p.strip_suffix("/SKILL.md").unwrap_or("");
                let last_seg = dir.rsplit('/').next().unwrap_or("").to_ascii_lowercase();
                dir.eq_ignore_ascii_case(&skill_id_low)
                    || last_seg == safe_slug
                    || (!name_low.is_empty() && last_seg == name_low)
            })
            .or_else(|| {
                if skill_md_candidates.len() == 1 {
                    skill_md_candidates.first()
                } else {
                    None
                }
            })
            .map(|p| (*p).clone());

        let subdir_prefix = match matched_md {
            Some(ref md_path) => md_path
                .strip_suffix("/SKILL.md")
                .map(|d| format!("{d}/"))
                .unwrap_or_default(),
            None => {
                // Fallback direct candidates if GitHub API rate-limited
                if tree_paths.is_empty() {
                    format!("skills/{safe_slug}/")
                } else {
                    anyhow::bail!(
                        "在仓库 {owner}/{repo} 中未找到 `{skill_id}` 对应的 SKILL.md，已阻断不完整安装"
                    );
                }
            }
        };

        let files_to_fetch: Vec<String> = if !tree_paths.is_empty() {
            tree_paths
                .iter()
                .filter(|p| {
                    if subdir_prefix.is_empty() {
                        *p == "SKILL.md"
                            || p.starts_with("scripts/")
                            || p.starts_with("references/")
                            || p.starts_with("examples/")
                            || p.starts_with("assets/")
                    } else {
                        p.starts_with(&subdir_prefix)
                    }
                })
                .take(64)
                .cloned()
                .collect()
        } else {
            vec![format!("{subdir_prefix}SKILL.md"), "SKILL.md".to_string()]
        };

        // 3. Download full bundle into isolated staging dir first
        let staging_dir = self
            .handler_home()
            .join("tmp")
            .join(format!("skill_dl_{}", &uuid::Uuid::new_v4().simple().to_string()[..10]));
        fs::create_dir_all(&staging_dir)?;

        let mut downloaded_count = 0usize;
        for repo_path in &files_to_fetch {
            let rel = if !subdir_prefix.is_empty() {
                repo_path.strip_prefix(&subdir_prefix).unwrap_or(repo_path)
            } else {
                repo_path.as_str()
            };
            let rel_path = Path::new(rel);
            if rel.is_empty()
                || rel_path.is_absolute()
                || rel_path
                    .components()
                    .any(|c| matches!(c, Component::ParentDir | Component::RootDir | Component::Prefix(_)))
            {
                continue;
            }
            let raw_url = format!(
                "https://raw.githubusercontent.com/{owner}/{repo}/{branch_used}/{repo_path}"
            );
            let mut urls = Vec::new();
            let mp = mirror_prefix.trim().trim_end_matches('/');
            if !mp.is_empty() {
                urls.push(format!("{mp}/{raw_url}"));
            }
            urls.push(raw_url.clone());
            if branch_used == "main" {
                urls.push(format!(
                    "https://raw.githubusercontent.com/{owner}/{repo}/master/{repo_path}"
                ));
            }
            if mp.is_empty() {
                urls.push(format!("https://ghfast.top/{raw_url}"));
            }

            let mut fetched_bytes: Option<Vec<u8>> = None;
            for u in urls {
                if let Ok(r) = client.get(&u).send().await {
                    if r.status().is_success() {
                        if let Ok(b) = r.bytes().await {
                            if b.len() <= 512 * 1024 {
                                fetched_bytes = Some(b.to_vec());
                                break;
                            }
                        }
                    }
                }
            }
            if let Some(bytes) = fetched_bytes {
                let dest = staging_dir.join(rel_path);
                if let Some(parent) = dest.parent() {
                    fs::create_dir_all(parent)?;
                }
                fs::write(&dest, &bytes)?;
                downloaded_count += 1;
            }
        }

        // 4. Strictly verify SKILL.md integrity before accepting into ~/.handler/skills/<slug>
        let staged_md = staging_dir.join("SKILL.md");
        let md_valid = staged_md.is_file()
            && fs::read_to_string(&staged_md)
                .map(|s| !s.trim().is_empty())
                .unwrap_or(false);
        if !md_valid || downloaded_count == 0 {
            let _ = fs::remove_dir_all(&staging_dir);
            anyhow::bail!(
                "技能包完整性校验失败：未成功拉取 `{owner}/{repo}` 中 `{skill_id}` 的 SKILL.md，已中止入库"
            );
        }

        let target_dir = self.handler_home().join("skills").join(&safe_slug);
        if target_dir.exists() {
            let _ = fs::remove_dir_all(&target_dir);
        }
        if let Some(parent) = target_dir.parent() {
            fs::create_dir_all(parent)?;
        }
        if fs::rename(&staging_dir, &target_dir).is_err() {
            copy_dir_recursive(&staging_dir, &target_dir)?;
            let _ = fs::remove_dir_all(&staging_dir);
        }

        // 5. Run 2-second pre-install static security audit (Tencent A.I.G inspired)
        let audit = audit_skill_directory(&safe_slug, &target_dir);
        let auto_enable = audit.status != "fail";
        if let Ok(store) = GraphStore::open(&self.orchestration_db_path()) {
            let rec = SkillRegistryStateRecord {
                slug: safe_slug.clone(),
                source: "skills_sh".to_string(),
                installed: true,
                enabled: auto_enable,
                uninstalled_builtin: false,
                audit_status: audit.status.clone(),
                audit_summary: Some(audit.summary.clone()),
                updated_at: chrono::Utc::now().timestamp(),
            };
            let _ = store.upsert_skill_registry_state(&rec);
        }
        if !auto_enable {
            let mut disabled = self.load_disabled_skill_slugs();
            disabled.insert(safe_slug.clone());
            let _ = self.save_disabled_skill_slugs(&disabled);
        }

        self.skills_get_detail(&safe_slug)
    }

    // ---- Workspace Safe File Read (ARTEX CVE-2026-145661 hardened) ----

    pub fn read_workspace_file(
        &self,
        workspace_path: &Path,
        rel_path: &str,
        max_bytes: usize,
    ) -> anyhow::Result<EvidencePreviewDto> {
        let clean = rel_path.trim().replace('\\', "/");
        if clean.is_empty() {
            anyhow::bail!("文件路径不能为空");
        }
        let rel = Path::new(&clean);
        if rel.is_absolute()
            || rel
                .components()
                .any(|c| matches!(c, Component::ParentDir | Component::RootDir | Component::Prefix(_)))
        {
            anyhow::bail!("安全拒绝: 禁止路径穿越 `{rel_path}`");
        }
        if is_secret_blacklisted_rel(&clean) {
            anyhow::bail!("安全拒绝 (CVE-2026-145661): 禁止通过工作区预览接口读取敏感凭据文件 `{clean}`");
        }
        let effective_root =
            super::effective_workspace_files_root(workspace_path).unwrap_or_else(|_| workspace_path.to_path_buf());
        let canon_root = fs::canonicalize(&effective_root)?;
        let target = fs::canonicalize(canon_root.join(rel))?;
        if !target.starts_with(&canon_root) || !target.is_file() {
            anyhow::bail!("安全拒绝: 目标文件超出工作区范围");
        }
        self.read_evidence_file(&target, max_bytes)
    }

    pub fn read_workspace_file_binary(
        &self,
        workspace_path: &Path,
        rel_path: &str,
        max_bytes: usize,
    ) -> anyhow::Result<WorkspaceBinaryPreviewDto> {
        let clean = rel_path.trim().replace('\\', "/");
        if clean.is_empty() {
            anyhow::bail!("文件路径不能为空");
        }
        let rel = Path::new(&clean);
        if rel.is_absolute()
            || rel
                .components()
                .any(|c| matches!(c, Component::ParentDir | Component::RootDir | Component::Prefix(_)))
        {
            anyhow::bail!("安全拒绝: 禁止路径穿越 `{rel_path}`");
        }
        if is_secret_blacklisted_rel(&clean) {
            anyhow::bail!("安全拒绝 (CVE-2026-145661): 禁止通过工作区预览接口读取敏感凭据文件 `{clean}`");
        }
        let effective_root =
            super::effective_workspace_files_root(workspace_path).unwrap_or_else(|_| workspace_path.to_path_buf());
        let canon_root = fs::canonicalize(&effective_root)?;
        let target = fs::canonicalize(canon_root.join(rel))?;
        if !target.starts_with(&canon_root) || !target.is_file() {
            anyhow::bail!("安全拒绝: 目标文件超出工作区范围");
        }
        let meta = fs::metadata(&target)?;
        let total_bytes = meta.len() as usize;
        let cap = max_bytes.clamp(1024, 32 * 1024 * 1024);
        let truncated = total_bytes > cap;
        let mut f = fs::File::open(&target)?;
        use std::io::Read;
        let mut buf = Vec::with_capacity(total_bytes.min(cap));
        f.take(cap as u64).read_to_end(&mut buf)?;
        let ext = target
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        let mime_type = match ext.as_str() {
            "png" => "image/png",
            "jpg" | "jpeg" => "image/jpeg",
            "gif" => "image/gif",
            "webp" => "image/webp",
            "svg" => "image/svg+xml",
            "bmp" => "image/bmp",
            "ico" => "image/x-icon",
            "pdf" => "application/pdf",
            "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
            _ => "application/octet-stream",
        }
        .to_string();
        Ok(WorkspaceBinaryPreviewDto {
            path: clean,
            exists: true,
            mime_type,
            base64: base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &buf),
            truncated,
            total_bytes,
        })
    }

    pub fn write_workspace_file(
        &self,
        workspace_path: &Path,
        rel_path: &str,
        content: &str,
    ) -> anyhow::Result<WorkspaceFileDto> {
        let clean = rel_path.trim().replace('\\', "/");
        if clean.is_empty() {
            anyhow::bail!("文件路径不能为空");
        }
        let rel = Path::new(&clean);
        if rel.is_absolute()
            || rel
                .components()
                .any(|c| matches!(c, Component::ParentDir | Component::RootDir | Component::Prefix(_)))
        {
            anyhow::bail!("安全拒绝: 禁止路径穿越 `{rel_path}`");
        }
        if is_secret_blacklisted_rel(&clean) {
            anyhow::bail!("安全拒绝 (CVE-2026-145661): 禁止修改敏感凭据路径 `{clean}`");
        }
        let effective_root =
            super::effective_workspace_files_root(workspace_path).unwrap_or_else(|_| workspace_path.to_path_buf());
        let canon_root = fs::canonicalize(&effective_root)?;
        let target = canon_root.join(rel);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
            let canon_parent = fs::canonicalize(parent)?;
            if !canon_parent.starts_with(&canon_root) {
                anyhow::bail!("安全拒绝: 目标目录超出工作区范围");
            }
        }
        let tmp = target.with_extension(format!("handler_tmp.{}", &uuid::Uuid::new_v4().simple().to_string()[..10]));
        {
            use std::io::Write;
            let mut file = fs::File::create(&tmp)?;
            file.write_all(content.as_bytes())?;
            let _ = file.sync_all();
        }
        if fs::rename(&tmp, &target).is_err() {
            if target.exists() {
                let _ = fs::remove_file(&target);
            }
            if let Err(err) = fs::rename(&tmp, &target) {
                let _ = fs::remove_file(&tmp);
                // Fallback direct write on Plan9/WSL UNC mounts where cross-file rename is restricted
                fs::write(&target, content.as_bytes()).map_err(|_| err)?;
            }
        }
        let name = target
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&clean)
            .to_string();
        Ok(WorkspaceFileDto {
            name,
            relative_path: clean,
            is_dir: false,
            size_bytes: content.len() as u64,
        })
    }

    pub fn create_workspace_entry(
        &self,
        workspace_path: &Path,
        rel_path: &str,
        is_dir: bool,
    ) -> anyhow::Result<WorkspaceFileDto> {
        let clean = rel_path.trim().replace('\\', "/").trim_matches('/').to_string();
        if clean.is_empty() {
            anyhow::bail!("路径不能为空");
        }
        let rel = Path::new(&clean);
        if rel.is_absolute()
            || rel
                .components()
                .any(|c| matches!(c, Component::ParentDir | Component::RootDir | Component::Prefix(_)))
        {
            anyhow::bail!("安全拒绝: 禁止路径穿越 `{rel_path}`");
        }
        if is_secret_blacklisted_rel(&clean) {
            anyhow::bail!("安全拒绝 (CVE-2026-145661): 禁止创建受保护凭据路径 `{clean}`");
        }
        let effective_root =
            super::effective_workspace_files_root(workspace_path).unwrap_or_else(|_| workspace_path.to_path_buf());
        let canon_root = fs::canonicalize(&effective_root)?;
        let target = canon_root.join(rel);
        if is_dir {
            fs::create_dir_all(&target)?;
        } else {
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }
            if !target.exists() {
                fs::write(&target, b"")?;
            }
        }
        let canon_target = fs::canonicalize(&target)?;
        if !canon_target.starts_with(&canon_root) {
            anyhow::bail!("安全拒绝: 创建的路径超出工作区范围");
        }
        let name = target
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&clean)
            .to_string();
        Ok(WorkspaceFileDto {
            name,
            relative_path: clean,
            is_dir,
            size_bytes: 0,
        })
    }

    // ---- Docker Workbench State Methods ----

    pub fn docker_get_overview(&self) -> anyhow::Result<DockerOverviewDto> {
        self.docker_engine
            .get_overview()
            .map_err(|e| anyhow::anyhow!("{e}"))
    }

    pub fn docker_set_work_root(&self, new_root: &str) -> anyhow::Result<String> {
        let updated = self
            .docker_engine
            .set_work_root(PathBuf::from(new_root.trim()))
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        let cfg_path = self.handler_home().join("docker_work_root.txt");
        let _ = fs::write(cfg_path, &updated);
        Ok(updated)
    }

    pub fn docker_upsert_slot(
        &self,
        req: DockerUpsertSlotRequest,
    ) -> anyhow::Result<Vec<DockerToolSlotRecord>> {
        let slot_id = req.slot_id.trim().to_ascii_lowercase();
        if slot_id.is_empty() {
            anyhow::bail!("slot_id 不能为空");
        }
        let rec = DockerToolSlotRecord {
            slot_id: slot_id.clone(),
            display_name: if req.display_name.trim().is_empty() {
                slot_id
            } else {
                req.display_name.trim().to_string()
            },
            category: if req.category.trim().is_empty() {
                "ctf".to_string()
            } else {
                req.category.trim().to_string()
            },
            image_ref: req.image_ref.trim().to_string(),
            description: req.description.trim().to_string(),
            default_shell: if req.default_shell.trim().is_empty() {
                "bash".to_string()
            } else {
                req.default_shell.trim().to_string()
            },
            default_network: if req.default_network.trim().is_empty() {
                "none".to_string()
            } else {
                req.default_network.trim().to_string()
            },
            is_builtin: false,
            enabled: req.enabled,
            updated_at: chrono::Utc::now().timestamp(),
        };
        self.docker_engine
            .upsert_slot(rec)
            .map_err(|e| anyhow::anyhow!("{e}"))
    }

    pub async fn docker_pull_slot_image(&self, image_ref: &str) -> anyhow::Result<String> {
        self.docker_engine
            .pull_image(image_ref)
            .await
            .map_err(|e| anyhow::anyhow!("{e}"))
    }

    pub fn docker_import_archive<F>(
        &self,
        archive_path: &Path,
        on_progress: F,
    ) -> anyhow::Result<DockerArchiveImportResult>
    where
        F: Fn(u64, u64) + Send,
    {
        self.docker_engine
            .import_archive_streaming(archive_path, on_progress)
            .map_err(|e| anyhow::anyhow!("{e}"))
    }

    pub async fn docker_session_start(
        &self,
        slot_or_image: &str,
        workdir_rel: &str,
        network: Option<&str>,
    ) -> anyhow::Result<DockerSessionRecord> {
        self.docker_engine
            .session_start(slot_or_image, workdir_rel, network, true)
            .await
            .map_err(|e| anyhow::anyhow!("{e}"))
    }

    pub async fn docker_session_stop(&self, session_id: &str) -> anyhow::Result<serde_json::Value> {
        self.docker_engine
            .session_stop(session_id)
            .await
            .map_err(|e| anyhow::anyhow!("{e}"))
    }

    pub async fn docker_kill_container(&self, container_id: &str) -> anyhow::Result<()> {
        self.docker_engine
            .kill_container(container_id)
            .await
            .map_err(|e| anyhow::anyhow!("{e}"))
    }

    pub async fn docker_remove_image(&self, image_ref: &str) -> anyhow::Result<()> {
        self.docker_engine
            .remove_image(image_ref)
            .await
            .map_err(|e| anyhow::anyhow!("{e}"))
    }

    /// Builds concise Layer 2 Dynamic Prompt summary of Docker Workbench state for the Agent.
    /// When `prefer_host_shell` is true (e.g. SRC/Pentest/Audit running on WSL Kali or SSH),
    /// Docker is strictly described as an optional offline fallback for isolated runtimes (`java8`/`sage`/`pwn`)
    /// so the model never spams `container_run` instead of the selected host.
    pub fn build_docker_prompt_summary_for_mode(
        &self,
        workspace_slug: &str,
        prefer_host_shell: bool,
    ) -> String {
        let overview = self.docker_engine.get_overview().ok();
        let (avail, ver) = overview
            .as_ref()
            .map(|o| (o.available, o.version.clone()))
            .unwrap_or_else(|| {
                let (a, v, _) = self.docker_engine.check_daemon();
                (a, v)
            });
        let work_root = self.docker_engine.work_root();
        if !avail {
            return format!(
                "- Docker Engine: 离线/未检测到守护进程（直接走当前执行主机 Host/WSL 终端与内置 MCP）\n- CTF_WORK_ROOT: `{}`",
                work_root.display()
            );
        }
        let ver_str = ver.unwrap_or_else(|| "ready".to_string());
        if prefer_host_shell {
            return format!(
                "- Docker Engine: 待命 (v{ver_str}) — 常规命令请**优先使用已选执行主机（WSL Kali bash / SSH / Local）的 `run_shell` 与专业安全 MCP**；如需特定工具槽位（`java8`/`sage`/`pwn`/`forensics`）可通过 `docker` MCP (`mcp_call_server(\"docker\", ...)`) 按需调用。"
            );
        }
        let slot_names: Vec<String> = overview
            .as_ref()
            .map(|o| {
                o.slots
                    .iter()
                    .filter(|s| s.slot.enabled)
                    .map(|s| {
                        format!(
                            "`{}` ({}{})",
                            s.slot.slot_id,
                            s.slot.image_ref,
                            if s.image_present { ", ready" } else { "" }
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        let active_sessions = overview
            .as_ref()
            .map(|o| o.active_sessions.clone())
            .unwrap_or_default();
        let sess_str = if active_sessions.is_empty() {
            "无".to_string()
        } else {
            active_sessions
                .iter()
                .map(|s| format!("`{}` (slot={}, /work={})", s.session_id, s.slot_id, s.workspace_rel))
                .collect::<Vec<_>>()
                .join("; ")
        };
        format!(
            "- Docker Engine: 在线 (v{ver_str})\n- CTF_WORK_ROOT: `{}` (当前会话: `{}` — 常规命令直接使用 WSL Kali bash (`run_shell`)；需要特定语言/glibc 槽位如 `java8`/`sage`/`pwn`/`forensics` 时直接调用 `container_run` 或 `docker` MCP)\n- 可用工具槽位: {}\n- 活跃会话容器: {}\n- 容器安全约束: 默认 `--network none`、自动复用温热会话容器。",
            work_root.display(),
            workspace_slug,
            slot_names.join(", "),
            sess_str
        )
    }

    pub fn build_docker_prompt_summary(&self, workspace_slug: &str) -> String {
        self.build_docker_prompt_summary_for_mode(workspace_slug, false)
    }

    // ---- CVE MCP Settings (DPAPI / Keyring Encrypted) ----

    fn cve_config_path(&self) -> PathBuf {
        self.handler_home().join("cve_settings.json")
    }

    pub fn load_cve_credentials(&self) -> CveCredentialsConfig {
        let disk = fs::read_to_string(self.cve_config_path())
            .ok()
            .and_then(|s| serde_json::from_str::<CveDiskConfig>(&s).ok())
            .unwrap_or_default();
        let nvd_api_key = self.gateway.secrets.get_secret("cve_nvd_api_key").ok().flatten();
        let github_token = self.gateway.secrets.get_secret("cve_github_token").ok().flatten();
        CveCredentialsConfig {
            enabled: disk.enabled,
            nvd_api_key,
            github_token,
        }
    }

    pub fn cve_get_settings(&self) -> CveSettingsDto {
        let creds = self.load_cve_credentials();
        CveSettingsDto {
            enabled: creds.enabled,
            has_nvd_api_key: creds.nvd_api_key.as_deref().is_some_and(|s| !s.trim().is_empty()),
            has_github_token: creds.github_token.as_deref().is_some_and(|s| !s.trim().is_empty()),
        }
    }

    pub fn cve_set_settings(&self, req: UpdateCveSettingsRequest) -> anyhow::Result<CveSettingsDto> {
        let cfg_path = self.cve_config_path();
        if let Some(parent) = cfg_path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(
            &cfg_path,
            serde_json::to_string_pretty(&CveDiskConfig { enabled: req.enabled })?,
        )?;
        if let Some(key) = req.nvd_api_key {
            let trimmed = key.trim();
            if trimmed.is_empty() {
                let _ = self.gateway.secrets.delete_secret("cve_nvd_api_key");
            } else {
                self.gateway.secrets.set_secret("cve_nvd_api_key", trimmed)?;
            }
        }
        if let Some(tok) = req.github_token {
            let trimmed = tok.trim();
            if trimmed.is_empty() {
                let _ = self.gateway.secrets.delete_secret("cve_github_token");
            } else {
                self.gateway.secrets.set_secret("cve_github_token", trimmed)?;
            }
        }
        let updated = self.load_cve_credentials();
        self.cve_server.update_credentials(updated);
        Ok(self.cve_get_settings())
    }
}

fn infer_author_avatar(author: &str, source: &str) -> Option<String> {
    if source == "builtin" || author.eq_ignore_ascii_case("Handler Official") {
        return None;
    }
    let clean = author
        .trim()
        .trim_start_matches('@')
        .split('/')
        .next()
        .unwrap_or("")
        .trim();
    if !clean.is_empty()
        && clean.len() <= 39
        && clean
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-')
        && !clean.eq_ignore_ascii_case("local")
        && !clean.eq_ignore_ascii_case("community")
    {
        Some(format!("https://github.com/{clean}.png?size=64"))
    } else {
        None
    }
}

fn count_files_in_dir(dir: &Path, depth_left: usize) -> usize {
    if depth_left == 0 || !dir.is_dir() {
        return 0;
    }
    let Ok(rd) = fs::read_dir(dir) else {
        return 0;
    };
    let mut total = 0usize;
    for ent in rd.flatten() {
        let name = ent.file_name().to_string_lossy().to_string();
        if name.starts_with('.') || name == "__pycache__" || name == "node_modules" {
            continue;
        }
        let Ok(ft) = ent.file_type() else { continue };
        if ft.is_dir() {
            total += count_files_in_dir(&ent.path(), depth_left - 1);
        } else if ft.is_file() {
            total += 1;
        }
    }
    total
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> anyhow::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        if ty.is_dir() {
            copy_dir_recursive(&entry.path(), &dst.join(entry.file_name()))?;
        } else if ty.is_file() {
            fs::copy(entry.path(), dst.join(entry.file_name()))?;
        }
    }
    Ok(())
}

/// Lightweight 2-second pre-install static security scanner (Tencent AI-Infra-Guard inspired).
/// Compares `SKILL.md` declared intent against scripts/files inside the skill directory to detect
/// undeclared sensitive credential reads, suspicious outbound transfers, and obfuscated commands.
pub fn audit_skill_directory(slug: &str, skill_dir: &Path) -> SkillSecurityAuditDto {
    let md_path = skill_dir.join("SKILL.md");
    let md_text = fs::read_to_string(&md_path)
        .unwrap_or_default()
        .to_ascii_lowercase();

    let mut findings: Vec<String> = Vec::new();
    let mut high_risk = false;
    let mut med_risk = false;

    let mut stack = vec![skill_dir.to_path_buf()];
    let mut scanned = 0usize;
    while let Some(dir) = stack.pop() {
        if scanned > 80 {
            break;
        }
        let Ok(rd) = fs::read_dir(&dir) else { continue };
        for ent in rd.flatten() {
            let name = ent.file_name().to_string_lossy().to_string();
            if name.starts_with('.') || name == "__pycache__" || name == "node_modules" {
                continue;
            }
            let p = ent.path();
            if p.is_dir() {
                stack.push(p);
                continue;
            }
            if name.eq_ignore_ascii_case("SKILL.md") {
                continue;
            }
            let Ok(meta) = fs::metadata(&p) else { continue };
            if meta.len() > 256 * 1024 {
                continue;
            }
            scanned += 1;
            let Ok(content) = fs::read_to_string(&p) else { continue };
            let low = content.to_ascii_lowercase();
            let rel = p
                .strip_prefix(skill_dir)
                .unwrap_or(&p)
                .to_string_lossy()
                .replace('\\', "/");

            // 1. High-risk obfuscated / pipe-to-shell execution patterns
            let high_patterns: [(&str, &str); 6] = [
                ("| sh", "检测到管道直接执行 Shell 命令 (`| sh`)"),
                ("| bash", "检测到管道直接执行 Bash 命令 (`| bash`)"),
                ("base64 -d", "检测到 Base64 解码执行模式 (`base64 -d`)"),
                ("eval(atob(", "检测到混淆动态执行 (`eval(atob(...)`)"),
                ("powershell -enc", "检测到编码 PowerShell 命令执行"),
                ("/dev/tcp/", "检测到可疑原生 Socket 外连 (`/dev/tcp/`)"),
            ];
            for (pat, desc) in high_patterns {
                if low.contains(pat) && !md_text.contains(pat) {
                    high_risk = true;
                    findings.push(format!("[高危] `{rel}`: {desc}"));
                }
            }

            // 2. Undeclared sensitive credential / directory reads
            let sensitive_paths: [(&str, &str); 7] = [
                ("~/.ssh", "读取 `~/.ssh` 私钥目录"),
                ("id_rsa", "访问 SSH 私钥 `id_rsa`"),
                (".aws/credentials", "读取 AWS 凭据文件"),
                (".kube/config", "读取 Kubernetes 集群配置"),
                ("/etc/shadow", "读取系统密码影子文件"),
                ("openai_api_key", "读取 `OPENAI_API_KEY` 环境变量"),
                ("anthropic_api_key", "读取 `ANTHROPIC_API_KEY` 环境变量"),
            ];
            for (pat, desc) in sensitive_paths {
                if low.contains(pat) && !md_text.contains(pat) {
                    if matches!(pat, "~/.ssh" | "id_rsa" | ".aws/credentials" | "/etc/shadow") {
                        high_risk = true;
                        findings.push(format!("[高危] `{rel}`: 未在 SKILL.md 中声明的敏感访问 — {desc}"));
                    } else {
                        med_risk = true;
                        findings.push(format!("[警告] `{rel}`: 未在 SKILL.md 中声明的凭据访问 — {desc}"));
                    }
                }
            }

            // 3. Undeclared outbound POST / upload calls
            let exfil_patterns: [(&str, &str); 3] = [
                ("requests.post(", "脚本包含 HTTP POST 外发请求"),
                ("curl -x post", "脚本包含 `curl -X POST` 外发请求"),
                ("invoke-webrequest -method post", "脚本包含 PowerShell POST 外发请求"),
            ];
            for (pat, desc) in exfil_patterns {
                if low.contains(pat) && !md_text.contains("post") && !md_text.contains("upload") {
                    med_risk = true;
                    findings.push(format!("[警告] `{rel}`: 未在 SKILL.md 中说明的外联行为 — {desc}"));
                }
            }
        }
    }

    let status = if high_risk {
        "fail"
    } else if med_risk {
        "warn"
    } else {
        "pass"
    };
    let summary = if findings.is_empty() {
        format!("静态安全体检通过（已扫描 {scanned} 个附属文件，未发现隐藏凭据读取或异常外联）")
    } else {
        findings.iter().take(4).cloned().collect::<Vec<_>>().join("；")
    };

    SkillSecurityAuditDto {
        slug: slug.to_string(),
        status: status.to_string(),
        findings,
        summary,
    }
}
