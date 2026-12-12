use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Component, Path, PathBuf};

use handler_core::{normalize_skill_slug, SkillIndexEntry, SkillRegistry};
use handler_mcp::{
    is_secret_blacklisted_rel, CveCredentialsConfig, DockerArchiveImportResult, DockerOverviewDto,
};
use handler_store::{DockerSessionRecord, DockerToolSlotRecord};
use serde::{Deserialize, Serialize};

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
    if sl.contains("ctf") || sl.contains("writeup") || sl.contains("docker") {
        return "ctf".to_string();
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

    fn build_deduped_skill_items(&self) -> anyhow::Result<Vec<SkillListItemDto>> {
        let dirs = self.collect_skill_dirs();
        let reg = SkillRegistry::scan_dirs_deduped(&dirs)?;
        let disabled = self.load_disabled_skill_slugs();
        let reg_map = self.load_builtin_registry_map();
        let cached_bins: HashSet<String> = lock_or_recover(&self.cached_security_tools)
            .iter()
            .filter(|t| t.installed)
            .map(|t| t.binary.to_ascii_lowercase())
            .collect();

        let mut items = Vec::with_capacity(reg.len());
        let mut seen = HashSet::new();

        for entry in reg.list() {
            let slug = normalize_skill_slug(&entry.meta.name);
            if !seen.insert(slug.clone()) {
                continue;
            }
            let reg_row = reg_map.get(&slug);
            let source = match entry.source_group.as_deref().unwrap_or("builtin") {
                "local" | "library" | "~/.agents/skills" => "local".to_string(),
                "cyberstrike" | "community" | "registry" => "community".to_string(),
                _ => "builtin".to_string(),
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
            let summary = if !entry.meta.summary.trim().is_empty() {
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
            let installed = entry.skill_md_path.is_file();
            let enabled = installed && !disabled.contains(&slug);
            let featured = source == "builtin" || reg_row.is_some();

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
                author: entry
                    .meta
                    .author
                    .clone()
                    .unwrap_or_else(|| {
                        if source == "builtin" {
                            "Handler Official".to_string()
                        } else {
                            "Local Author".to_string()
                        }
                    }),
                license: entry
                    .meta
                    .license
                    .clone()
                    .unwrap_or_else(|| "Apache-2.0".to_string()),
                version: entry
                    .meta
                    .version
                    .clone()
                    .unwrap_or_else(|| "0.6.0".to_string()),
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
        let raw = fs::read_to_string(&item.skill_md_path).unwrap_or_default();
        let (_, body) = handler_core::parse_skill_markdown_lenient(&raw, Path::new(&item.skill_md_path))
            .unwrap_or_else(|_| (Default::default(), raw));
        let root_dir = PathBuf::from(&item.skill_dir);
        let file_tree = build_skill_file_tree(&root_dir, &root_dir, 4);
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
        let all = self.build_deduped_skill_items()?;
        all.into_iter()
            .find(|i| i.slug == norm)
            .ok_or_else(|| anyhow::anyhow!("未找到技能 `{norm}`"))
    }

    pub fn skills_install_builtin(&self, slug: &str) -> anyhow::Result<SkillListItemDto> {
        let norm = normalize_skill_slug(slug);
        if let Some((_, body)) = super::builtin_skills_data::BUILTIN_SKILLS
            .iter()
            .find(|(s, _)| *s == norm)
        {
            let target_dir = self.handler_home().join("skills").join("builtin").join(&norm);
            fs::create_dir_all(&target_dir)?;
            fs::write(target_dir.join("SKILL.md"), body)?;
        }
        self.skills_set_enabled(&norm, true)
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
        let tmp = target.with_extension(format!("tmp.{}", uuid::Uuid::new_v4().simple()));
        fs::write(&tmp, content.as_bytes())?;
        if let Err(err) = fs::rename(&tmp, &target) {
            let _ = fs::remove_file(&tmp);
            return Err(err.into());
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
    pub fn build_docker_prompt_summary(&self, workspace_slug: &str) -> String {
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
                "- Docker Engine: 离线/未检测到守护进程（当前可直接走 Host/WSL 终端）\n- CTF_WORK_ROOT: `{}`",
                work_root.display()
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
            "- Docker Engine: 在线 (v{})\n- CTF_WORK_ROOT: `{}` (当前会话: `{}` — 任何 WSL/中文工作区文件均会自动双向同步挂载至容器 `/work`，请直接调用 `container_run` / `container_session_start` / `container_session_exec`，无需手工 `docker run -v` 或 stdin 管道)\n- 可用工具槽位: {}\n- 活跃会话容器: {}\n- 容器安全约束: 优先使用 `container_run` / `container_session_exec`（默认 `--network none`、自动复用温热会话容器）。",
            ver.unwrap_or_else(|| "ready".to_string()),
            work_root.display(),
            workspace_slug,
            slot_names.join(", "),
            sess_str
        )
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
