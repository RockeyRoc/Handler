use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, CoreResult};

const SKILL_MD_FILE: &str = "SKILL.md";
const SCRIPTS_DIR: &str = "scripts";

fn default_offline_ready() -> bool {
    true
}

/// L0 YAML frontmatter metadata parsed from a `SKILL.md` file.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillMetadata {
    pub name: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub stages: Vec<String>,
    #[serde(default, alias = "tags")]
    pub triggers: Vec<String>,
    #[serde(default, alias = "description")]
    pub summary: String,
    #[serde(default = "default_offline_ready")]
    pub offline_ready: bool,
    #[serde(default)]
    pub required_mcp_tools: Vec<String>,
    #[serde(default)]
    pub requires_bins: Vec<String>,
    #[serde(default)]
    pub author: Option<String>,
    #[serde(default)]
    pub license: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub os_support: Vec<String>,
    #[serde(default)]
    pub examples: Vec<String>,
}

/// Strips legacy `builtin-` prefix so slug identity is stable across repo/home scans.
pub fn normalize_skill_slug(raw: &str) -> String {
    let trimmed = raw.trim();
    trimmed
        .strip_prefix("builtin-")
        .unwrap_or(trimmed)
        .to_string()
}

/// Extracts candidate `/slug` tokens that are syntactically valid skill invocations.
/// Rejects URLs (`http://`, `https://`, `//`), filesystem paths (`/etc/passwd`, `./run.sh`),
/// dotted names (`/foo.py`), and multi-segment paths.
pub fn extract_slash_skill_tokens(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for raw_tok in text.split_whitespace() {
        let tok = raw_tok.trim_matches(|c: char| {
            matches!(
                c,
                '`' | '"' | '\'' | '“' | '”' | '‘' | '’' | '(' | ')' | '[' | ']' | '（' | '）' | '，' | '。' | ',' | ';' | '；'
            )
        });
        let Some(rest) = tok.strip_prefix('/') else {
            continue;
        };
        if rest.is_empty()
            || rest.starts_with('/')
            || rest.contains('/')
            || rest.contains('\\')
            || rest.contains(':')
            || rest.contains('.')
            || rest.contains('?')
            || rest.contains('#')
        {
            continue;
        }
        let first_ok = rest.chars().next().is_some_and(|c| c.is_ascii_alphanumeric());
        if first_ok && rest.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
            let low = rest.to_ascii_lowercase();
            if !out.contains(&low) {
                out.push(low);
            }
        }
    }
    out
}

/// Returns true iff `text` contains an exact standalone `/slug` invocation for `slug`.
pub fn has_exact_slash_command(text: &str, slug: &str) -> bool {
    let target = normalize_skill_slug(slug).to_ascii_lowercase();
    !target.is_empty() && extract_slash_skill_tokens(text).iter().any(|t| *t == target)
}

/// Whether live composer text should open the `/` skill palette. URLs and paths never match.
pub fn is_composer_slash_trigger(text: &str) -> bool {
    let trimmed = text.trim_start();
    if !trimmed.starts_with('/') || trimmed.chars().any(|c| c.is_whitespace()) {
        return false;
    }
    let rest = &trimmed[1..];
    if rest.contains('/') || rest.contains('\\') || rest.contains('.') || rest.contains(':') {
        return false;
    }
    rest.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn source_priority(group: &str) -> u8 {
    match group {
        "local" | "library" | "~/.agents/skills" => 3,
        "registry" | "community" | "cyberstrike" => 2,
        _ => 1,
    }
}

/// Lightweight L0 index record kept in memory for Planner selection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillIndexEntry {
    pub meta: SkillMetadata,
    pub skill_dir: PathBuf,
    pub skill_md_path: PathBuf,
    pub scripts: Vec<PathBuf>,
    #[serde(default)]
    pub source_group: Option<String>,
}

/// Full L1 loaded skill containing the Markdown SOP body for on-demand injection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoadedSkill {
    pub entry: SkillIndexEntry,
    pub body: String,
}

/// Two-stage progressive CyberStrike-style skill registry.
#[derive(Debug, Clone, Default)]
pub struct SkillRegistry {
    entries: Vec<SkillIndexEntry>,
    by_name: HashMap<String, usize>,
}

impl SkillRegistry {
    /// Constructs a `SkillRegistry` directly from pre-indexed entries (e.g. FTS5 recall hits).
    pub fn from_entries(entries: Vec<SkillIndexEntry>) -> Self {
        let mut out = Vec::with_capacity(entries.len());
        let mut by_name = HashMap::with_capacity(entries.len());
        for entry in entries {
            if !by_name.contains_key(&entry.meta.name) {
                let idx = out.len();
                by_name.insert(entry.meta.name.clone(), idx);
                out.push(entry);
            }
        }
        Self { entries: out, by_name }
    }

    /// Recursively scans skill root directories, indexing every `SKILL.md` frontmatter (L0).
    /// Non-existent directories are skipped gracefully. Fails on duplicate skill names.
    pub fn scan_dirs(dirs: &[PathBuf]) -> CoreResult<Self> {
        Self::scan_dirs_internal(dirs, false, false)
    }

    /// Recursively scans multiple heterogeneous skill packs, disambiguating colliding skill names
    /// across distinct packs while skipping duplicate `builtin/` mirrors.
    pub fn scan_dirs_merged(dirs: &[PathBuf]) -> CoreResult<Self> {
        Self::scan_dirs_internal(dirs, true, false)
    }

    /// Recursively scans skill directories and deduplicates normalized slugs by source priority
    /// (`local > registry/community > builtin`), eliminating all `builtin-<slug>` duplicates.
    pub fn scan_dirs_deduped(dirs: &[PathBuf]) -> CoreResult<Self> {
        Self::scan_dirs_internal(dirs, true, true)
    }

    fn scan_dirs_internal(
        dirs: &[PathBuf],
        disambiguate_dups: bool,
        dedup_by_priority: bool,
    ) -> CoreResult<Self> {
        let mut seen_dirs: HashSet<PathBuf> = HashSet::new();
        let mut skill_files = Vec::new();
        for dir in dirs {
            if !dir.exists() {
                continue;
            }
            let canon_dir = fs::canonicalize(dir).unwrap_or_else(|_| dir.clone());
            if !seen_dirs.insert(canon_dir.clone()) {
                continue;
            }
            collect_skill_files(&canon_dir, &mut skill_files)?;
        }
        skill_files.sort();

        let mut entries: Vec<SkillIndexEntry> = Vec::with_capacity(skill_files.len());
        let mut seen_files: HashSet<PathBuf> = HashSet::new();
        let mut seen_names: HashMap<String, usize> = HashMap::new();

        for skill_md_path in skill_files {
            if !seen_files.insert(skill_md_path.clone()) {
                continue;
            }
            let skill_dir = skill_md_path
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_default();
            let source_group = infer_source_group(&skill_dir);

            // Fast-path: when deduplicating by priority, a duplicate `builtin` directory with the
            // same folder slug can never outrank an already-indexed skill, so avoid reading/parsing it.
            if dedup_by_priority && source_group == "builtin" {
                if let Some(folder_slug) = skill_dir
                    .file_name()
                    .and_then(|n| n.to_str())
                    .map(normalize_skill_slug)
                {
                    if seen_names.contains_key(&folder_slug) {
                        continue;
                    }
                }
            }

            let content = read_to_string_lossy_error(&skill_md_path)?;
            let (mut meta, _) = split_frontmatter(&content, &skill_md_path)?;

            if dedup_by_priority {
                meta.name = normalize_skill_slug(&meta.name);
            }

            if let Some(&existing_idx) = seen_names.get(&meta.name) {
                if !disambiguate_dups {
                    return Err(CoreError::DuplicateSkillName {
                        name: meta.name,
                        first: entries[existing_idx].skill_md_path.clone(),
                        second: skill_md_path,
                    });
                }
                let parent_hint = skill_md_path
                    .parent()
                    .and_then(|p| p.parent())
                    .and_then(|p| p.file_name())
                    .and_then(|s| s.to_str())
                    .unwrap_or("pack")
                    .to_ascii_lowercase();
                if dedup_by_priority || parent_hint == "builtin" {
                    let existing_group = entries[existing_idx]
                        .source_group
                        .as_deref()
                        .unwrap_or("builtin");
                    if source_priority(&source_group) > source_priority(existing_group) {
                        let scripts = discover_scripts(&skill_dir.join(SCRIPTS_DIR))?;
                        entries[existing_idx] = SkillIndexEntry {
                            meta,
                            skill_dir,
                            skill_md_path,
                            scripts,
                            source_group: Some(source_group),
                        };
                    }
                    continue;
                }
                let mut candidate = format!("{parent_hint}-{}", meta.name);
                let mut suffix = 2usize;
                while seen_names.contains_key(&candidate) {
                    candidate = format!("{parent_hint}-{}-{suffix}", meta.name);
                    suffix += 1;
                }
                meta.name = candidate;
            }

            let scripts = discover_scripts(&skill_dir.join(SCRIPTS_DIR))?;
            let idx = entries.len();
            seen_names.insert(meta.name.clone(), idx);
            entries.push(SkillIndexEntry {
                meta,
                skill_dir,
                skill_md_path,
                scripts,
                source_group: Some(source_group),
            });
        }

        entries.sort_by(|a, b| {
            a.meta
                .category
                .cmp(&b.meta.category)
                .then_with(|| a.meta.name.cmp(&b.meta.name))
        });

        let mut by_name = HashMap::with_capacity(entries.len());
        for (idx, entry) in entries.iter().enumerate() {
            by_name.insert(entry.meta.name.clone(), idx);
        }

        Ok(Self { entries, by_name })
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn list(&self) -> &[SkillIndexEntry] {
        &self.entries
    }

    pub fn list_offline_ready(&self) -> Vec<&SkillIndexEntry> {
        self.entries
            .iter()
            .filter(|entry| entry.meta.offline_ready)
            .collect()
    }

    pub fn get_index(&self, name: &str) -> Option<&SkillIndexEntry> {
        self.by_name.get(name).map(|&idx| &self.entries[idx])
    }

    /// Loads the full L1 Markdown body for a registered skill on demand.
    pub fn load_body(&self, name: &str) -> CoreResult<LoadedSkill> {
        let entry = self
            .get_index(name)
            .ok_or_else(|| CoreError::SkillNotFound(name.to_string()))?
            .clone();
        let content = read_to_string_lossy_error(&entry.skill_md_path)?;
        let (_, body) = split_frontmatter(&content, &entry.skill_md_path)?;
        Ok(LoadedSkill {
            entry,
            body: body.trim().to_string(),
        })
    }

    /// Formats a compact L0 catalog suitable for injecting into the Planner prompt.
    pub fn render_l0_catalog(&self, offline_only: bool) -> String {
        let selected: Vec<&SkillIndexEntry> = if offline_only {
            self.list_offline_ready()
        } else {
            self.entries.iter().collect()
        };

        if selected.is_empty() {
            return "(no skills registered)".to_string();
        }

        let mut out = String::new();
        for entry in selected {
            let triggers = if entry.meta.triggers.is_empty() {
                "-".to_string()
            } else {
                entry.meta.triggers.join(", ")
            };
            let offline_tag = if entry.meta.offline_ready {
                "offline"
            } else {
                "online"
            };
            let mcp_note = if entry.meta.required_mcp_tools.is_empty() {
                String::new()
            } else {
                format!(" | mcp: {}", entry.meta.required_mcp_tools.join(", "))
            };
            out.push_str(&format!(
                "- [{}] {} ({}) | triggers: {} | scripts: {}{} | {}\n",
                entry.meta.category,
                entry.meta.name,
                offline_tag,
                triggers,
                entry.scripts.len(),
                mcp_note,
                entry.meta.summary
            ));
        }
        out
    }
}

fn collect_skill_files(dir: &Path, out: &mut Vec<PathBuf>) -> CoreResult<()> {
    let direct_md = dir.join(SKILL_MD_FILE);
    if direct_md.is_file() {
        out.push(direct_md);
        return Ok(());
    }
    let entries = fs::read_dir(dir).map_err(|source| CoreError::Io {
        path: dir.to_path_buf(),
        source,
    })?;

    for item in entries {
        let item = item.map_err(|source| CoreError::Io {
            path: dir.to_path_buf(),
            source,
        })?;
        let path = item.path();
        if path.is_dir() {
            if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                if name.starts_with('.')
                    || matches!(
                        name,
                        "scripts"
                            | "references"
                            | "examples"
                            | "assets"
                            | "node_modules"
                            | "__pycache__"
                            | "cyberstrike"
                            | "_repos"
                    )
                {
                    continue;
                }
            }
            collect_skill_files(&path, out)?;
        }
    }
    Ok(())
}

fn discover_scripts(scripts_dir: &Path) -> CoreResult<Vec<PathBuf>> {
    if !scripts_dir.is_dir() {
        return Ok(Vec::new());
    }
    let entries = fs::read_dir(scripts_dir).map_err(|source| CoreError::Io {
        path: scripts_dir.to_path_buf(),
        source,
    })?;

    let mut scripts = Vec::new();
    for item in entries {
        let item = item.map_err(|source| CoreError::Io {
            path: scripts_dir.to_path_buf(),
            source,
        })?;
        let path = item.path();
        if path.is_file() {
            scripts.push(path);
        }
    }
    scripts.sort();
    Ok(scripts)
}

fn read_to_string_lossy_error(path: &Path) -> CoreResult<String> {
    fs::read_to_string(path).map_err(|source| CoreError::Io {
        path: path.to_path_buf(),
        source,
    })
}

/// Splits YAML frontmatter delimited by `---` lines, supporting UTF-8 BOM and LF/CRLF.
fn split_frontmatter<'a>(raw: &'a str, path: &Path) -> CoreResult<(SkillMetadata, &'a str)> {
    let stripped = raw.strip_prefix('\u{feff}').unwrap_or(raw);

    let after_open = if let Some(rest) = stripped.strip_prefix("---\r\n") {
        rest
    } else if let Some(rest) = stripped.strip_prefix("---\n") {
        rest
    } else {
        return Err(CoreError::SkillFrontmatterMissing(path.to_path_buf()));
    };

    let mut offset = 0usize;
    let mut yaml_end: Option<usize> = None;
    let mut body_start: Option<usize> = None;

    for segment in after_open.split_inclusive('\n') {
        let trimmed = segment.trim_end_matches(&['\r', '\n'][..]);
        if trimmed == "---" {
            yaml_end = Some(offset);
            body_start = Some(offset + segment.len());
            break;
        }
        offset += segment.len();
    }

    // Also handle closing `---` on the final line without a trailing newline.
    if yaml_end.is_none() && offset < after_open.len() {
        let remaining = &after_open[offset..];
        if remaining.trim_end_matches('\r') == "---" {
            yaml_end = Some(offset);
            body_start = Some(after_open.len());
        }
    }

    let (Some(yaml_end), Some(body_start)) = (yaml_end, body_start) else {
        return Err(CoreError::SkillFrontmatterMissing(path.to_path_buf()));
    };

    let yaml_slice = &after_open[..yaml_end];
    let body_slice = &after_open[body_start..];
    let mut meta: SkillMetadata =
        serde_yaml::from_str(yaml_slice).map_err(|source| CoreError::SkillFrontmatterParse {
            path: path.to_path_buf(),
            source,
        })?;

    if meta.name.trim().is_empty() {
        if let Some(dir_name) = path
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
        {
            meta.name = dir_name.to_string();
        }
    }
    if meta.name.trim().is_empty() {
        return Err(CoreError::InvalidConfig(format!(
            "skill name cannot be empty in {}",
            path.display()
        )));
    }
    if meta.category.trim().is_empty() {
        meta.category = path
            .parent()
            .and_then(|p| p.parent())
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != "skills" && *s != "skill")
            .unwrap_or("general")
            .to_ascii_lowercase();
    }
    if meta.summary.trim().is_empty() {
        meta.summary = body_slice
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with("```"))
            .unwrap_or(&meta.name)
            .chars()
            .take(160)
            .collect();
    }

    Ok((meta, body_slice))
}

/// Parses a `SKILL.md` file with tolerant fallback when YAML frontmatter is omitted or minimal.
pub fn parse_skill_markdown_lenient(raw: &str, path: &Path) -> CoreResult<(SkillMetadata, String)> {
    match split_frontmatter(raw, path) {
        Ok((meta, body)) => Ok((meta, body.trim().to_string())),
        Err(_) => {
            let name = path
                .parent()
                .and_then(|p| p.file_name())
                .and_then(|s| s.to_str())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or("custom-skill")
                .to_string();
            let category = path
                .parent()
                .and_then(|p| p.parent())
                .and_then(|p| p.file_name())
                .and_then(|s| s.to_str())
                .filter(|s| !s.trim().is_empty() && *s != "skills" && *s != "skill")
                .unwrap_or("general")
                .to_ascii_lowercase();
            let summary: String = raw
                .lines()
                .map(str::trim)
                .find(|l| !l.is_empty() && !l.starts_with('#'))
                .unwrap_or(&name)
                .chars()
                .take(160)
                .collect();
            Ok((
                SkillMetadata {
                    name,
                    title: None,
                    category,
                    stages: Vec::new(),
                    triggers: Vec::new(),
                    summary,
                    offline_ready: true,
                    required_mcp_tools: Vec::new(),
                    requires_bins: Vec::new(),
                    author: None,
                    license: None,
                    version: None,
                    os_support: Vec::new(),
                    examples: Vec::new(),
                },
                raw.trim().to_string(),
            ))
        }
    }
}

fn infer_source_group(skill_dir: &Path) -> String {
    let norm = skill_dir.to_string_lossy().replace('\\', "/").to_lowercase();
    if norm.contains("/skills/installed/") || norm.contains("/.handler/skills/installed") {
        "local".to_string()
    } else if norm.contains("/skills/builtin/") || norm.ends_with("/skills/builtin") {
        "builtin".to_string()
    } else if norm.contains("/cyberstrike") {
        "cyberstrike".to_string()
    } else if norm.contains("/.agents/skills") {
        "~/.agents/skills".to_string()
    } else if norm.contains("/.handler/skills") {
        "local".to_string()
    } else {
        "builtin".to_string()
    }
}

// ============================================================================
// v0.6.6 Module 5: SkillTriggerSpec, SkillBundleNormalizer & Zero-LLM SkillRouter
// ============================================================================

/// Trigger specification parsed from `agents/trigger.yaml` or `.handler/auto-trigger.yaml` (`design-v0-6-6.md` §6.1).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillTriggerSpec {
    #[serde(default)]
    pub skill_id: String,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub tech_stack: Vec<String>,
    #[serde(default)]
    pub keywords: Vec<String>,
    #[serde(default)]
    pub file_magic: Vec<String>,
    #[serde(default)]
    pub stages: Vec<String>,
    #[serde(default)]
    pub recommended_mcp: Vec<String>,
    #[serde(default)]
    pub permission_ceiling: Option<String>,
}

/// Completeness, dependency, and cross-host exec report produced by `SkillBundleNormalizer` (`design-v0-6-6.md` §6.4).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NormalizedSkillBundleReport {
    pub skill_id: String,
    pub skill_dir: String,
    pub exec_dir_linux: String,
    pub resource_manifest_path: String,
    pub auto_trigger_path: Option<String>,
    pub file_count: usize,
    pub script_paths: Vec<String>,
    pub script_exec_paths_linux: Vec<String>,
    pub missing_referenced_files: Vec<String>,
    pub detected_runtimes: Vec<String>,
    pub has_requirements_txt: bool,
    pub complete: bool,
}

/// Normalizes any third-party store-installed Skill directory without mutating original upstream files.
/// Generates `<skill-dir>/.handler/resource-manifest.json` and `<skill-dir>/.handler/auto-trigger.yaml`,
/// checks `SKILL.md` relative links, and maps script paths for WSL/Docker cross-host execution.
pub struct SkillBundleNormalizer;

impl SkillBundleNormalizer {
    pub fn normalize_installed_skill_dir(
        skill_dir: &Path,
    ) -> CoreResult<NormalizedSkillBundleReport> {
        let skill_md = skill_dir.join(SKILL_MD_FILE);
        if !skill_md.is_file() {
            return Err(CoreError::SkillNotFound(format!(
                "missing SKILL.md under {}",
                skill_dir.display()
            )));
        }
        let raw_md = read_to_string_lossy_error(&skill_md)?;
        let (meta, body) = parse_skill_markdown_lenient(&raw_md, &skill_md)?;
        let skill_id = normalize_skill_slug(
            skill_dir
                .file_name()
                .and_then(|n| n.to_str())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(&meta.name),
        );

        let managed_dir = skill_dir.join(".handler");
        fs::create_dir_all(&managed_dir).map_err(|source| CoreError::Io {
            path: managed_dir.clone(),
            source,
        })?;

        // 1. Recursively index all non-hidden files into `.handler/resource-manifest.json`
        let mut resources = Vec::new();
        let mut script_paths = Vec::new();
        let mut script_exec_paths_linux = Vec::new();
        let mut detected_runtimes_set: HashSet<String> = HashSet::new();
        let mut has_requirements_txt = false;

        collect_bundle_resources(skill_dir, skill_dir, &mut resources)?;
        resources.sort_by(|a, b| a.0.cmp(&b.0));

        let mut manifest_entries = Vec::with_capacity(resources.len());
        for (rel, full_path, size_bytes) in &resources {
            let kind = if rel.starts_with("scripts/") {
                "script"
            } else if rel.starts_with("assets/") {
                "asset"
            } else if rel.starts_with("agents/") {
                "trigger"
            } else if rel.starts_with("references/") {
                "reference"
            } else {
                "doc"
            };
            let low = rel.to_ascii_lowercase();
            if low.ends_with("requirements.txt") {
                has_requirements_txt = true;
                detected_runtimes_set.insert("python3".to_string());
            }
            if low.ends_with(".py") {
                detected_runtimes_set.insert("python3".to_string());
            } else if low.ends_with(".js") || low.ends_with(".mjs") || low.ends_with(".ts") {
                detected_runtimes_set.insert("node".to_string());
            } else if low.ends_with(".sh") {
                detected_runtimes_set.insert("bash".to_string());
            }
            if kind == "script" {
                let host_s = full_path.display().to_string();
                let linux_s = crate::trust::HostExecContext::map_host_path_to_linux(&host_s);
                script_paths.push(rel.clone());
                script_exec_paths_linux.push(linux_s);
            }
            manifest_entries.push(serde_json::json!({
                "path": rel,
                "kind": kind,
                "size_bytes": size_bytes,
            }));
        }

        let manifest_path = managed_dir.join("resource-manifest.json");
        let manifest_json = serde_json::json!({
            "schema_version": "0.6.6",
            "skill_id": skill_id,
            "file_count": manifest_entries.len(),
            "resources": manifest_entries,
        });
        fs::write(
            &manifest_path,
            serde_json::to_string_pretty(&manifest_json).unwrap_or_default(),
        )
        .map_err(|source| CoreError::Io {
            path: manifest_path.clone(),
            source,
        })?;

        // 2. Check every relative path referenced in `SKILL.md` (`scripts/...`, `references/...`, `assets/...`)
        let missing_referenced_files = find_missing_relative_refs(skill_dir, &raw_md);

        // 3. Auto-synthesize `.handler/auto-trigger.yaml` if upstream lacks `agents/trigger.yaml`
        let upstream_trigger = skill_dir.join("agents").join("trigger.yaml");
        let auto_trigger_path = if upstream_trigger.is_file() {
            None
        } else {
            let spec = synthesize_trigger_spec(&skill_id, &meta, &body);
            let yaml = serde_yaml::to_string(&spec).unwrap_or_default();
            let auto_path = managed_dir.join("auto-trigger.yaml");
            fs::write(&auto_path, yaml).map_err(|source| CoreError::Io {
                path: auto_path.clone(),
                source,
            })?;
            Some(auto_path.display().to_string())
        };

        let mut detected_runtimes: Vec<String> = detected_runtimes_set.into_iter().collect();
        detected_runtimes.sort();
        let host_dir_str = skill_dir.display().to_string();
        let exec_dir_linux = crate::trust::HostExecContext::map_host_path_to_linux(&host_dir_str);

        Ok(NormalizedSkillBundleReport {
            skill_id,
            skill_dir: host_dir_str,
            exec_dir_linux,
            resource_manifest_path: manifest_path.display().to_string(),
            auto_trigger_path,
            file_count: resources.len(),
            script_paths,
            script_exec_paths_linux,
            complete: missing_referenced_files.is_empty(),
            missing_referenced_files,
            detected_runtimes,
            has_requirements_txt,
        })
    }
}

fn collect_bundle_resources(
    root: &Path,
    dir: &Path,
    out: &mut Vec<(String, PathBuf, u64)>,
) -> CoreResult<()> {
    for ent in fs::read_dir(dir).map_err(|source| CoreError::Io {
        path: dir.to_path_buf(),
        source,
    })? {
        let ent = ent.map_err(|source| CoreError::Io {
            path: dir.to_path_buf(),
            source,
        })?;
        let p = ent.path();
        let name = ent.file_name().to_string_lossy().to_string();
        if name.starts_with('.') || name == "__pycache__" || name == "node_modules" {
            continue;
        }
        if p.is_dir() {
            collect_bundle_resources(root, &p, out)?;
        } else if p.is_file() {
            if let Ok(rel) = p.strip_prefix(root) {
                let rel_s = rel.to_string_lossy().replace('\\', "/");
                let sz = ent.metadata().map(|m| m.len()).unwrap_or(0);
                out.push((rel_s, p, sz));
            }
        }
    }
    Ok(())
}

fn find_missing_relative_refs(skill_dir: &Path, markdown: &str) -> Vec<String> {
    let mut missing = Vec::new();
    let mut seen = HashSet::new();
    for token in markdown.split(|c: char| {
        c.is_whitespace() || matches!(c, '`' | '(' | ')' | '[' | ']' | '"' | '\'' | ',' | ';')
    }) {
        let clean = token.trim().trim_start_matches("./");
        let is_bundle_rel = clean.starts_with("scripts/")
            || clean.starts_with("references/")
            || clean.starts_with("assets/")
            || clean.starts_with("agents/");
        if !is_bundle_rel || clean.ends_with('/') || clean.contains('*') || clean.contains('<') {
            continue;
        }
        if seen.insert(clean.to_string()) && !skill_dir.join(clean).is_file() {
            missing.push(clean.to_string());
        }
    }
    missing.sort();
    missing
}

fn synthesize_trigger_spec(skill_id: &str, meta: &SkillMetadata, body: &str) -> SkillTriggerSpec {
    let mut keywords: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut push_kw = |raw: &str| {
        let k = raw.trim().to_ascii_lowercase();
        if k.chars().count() >= 2 && seen.insert(k.clone()) {
            keywords.push(k);
        }
    };

    for t in &meta.triggers {
        push_kw(t);
    }
    for part in skill_id.split(['-', '_']) {
        if part.len() >= 3 {
            push_kw(part);
        }
    }
    if let Some(title) = &meta.title {
        push_kw(title);
    }
    // Extract key heading tokens from SKILL.md body
    for line in body.lines().take(60) {
        let trimmed = line.trim();
        if trimmed.starts_with('#') {
            let heading = trimmed.trim_start_matches('#').trim();
            for tok in heading.split(|c: char| !c.is_alphanumeric() && c != '-' && c != '_') {
                if tok.len() >= 3 {
                    push_kw(tok);
                }
            }
        }
    }
    let tech_stack: Vec<String> = keywords.iter().take(6).cloned().collect();
    keywords.truncate(16);

    SkillTriggerSpec {
        skill_id: skill_id.to_string(),
        version: meta.version.clone().or_else(|| Some("0.6.6".to_string())),
        tech_stack,
        keywords,
        file_magic: Vec::new(),
        stages: if meta.stages.is_empty() {
            vec!["surface_discovery".to_string(), "verification".to_string()]
        } else {
            meta.stages.clone()
        },
        recommended_mcp: if meta.required_mcp_tools.is_empty() {
            vec!["kali-mcp".to_string(), "kb_search".to_string()]
        } else {
            meta.required_mcp_tools.clone()
        },
        permission_ceiling: Some("jev_auto".to_string()),
    }
}

/// Progressive activation card returned by Zero-LLM `SkillRouter` (`design-v0-6-6.md` §6.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MatchedSkillCard {
    pub slug: String,
    pub title: String,
    pub source_group: String,
    pub score: usize,
    /// True ONLY when the user prompt contains an exact standalone `/slug` token matching this skill.
    #[serde(default)]
    pub is_explicit: bool,
    pub matched_signals: Vec<String>,
    pub summary: String,
    pub skill_dir: String,
    pub exec_dir_linux: String,
    pub script_paths: Vec<String>,
    pub script_exec_paths_linux: Vec<String>,
    pub asset_paths: Vec<String>,
    pub workflow_excerpt: String,
    pub recommended_mcp: Vec<String>,
}

impl MatchedSkillCard {
    /// Renders an ultra-compact progressive-disclosure pointer (~70% fewer tokens than dumping
    /// full `workflow_excerpt`). The agent only invokes `Skill("<slug>")` or reads `workflow.md`
    /// if it genuinely needs the full step-by-step playbook.
    pub fn render_activation_card(&self) -> String {
        let scripts_part = if self.script_exec_paths_linux.is_empty() {
            String::new()
        } else {
            let list = self
                .script_exec_paths_linux
                .iter()
                .take(2)
                .map(|s| format!("`{s}`"))
                .collect::<Vec<_>>()
                .join(", ");
            format!(" | 脚本: {list}")
        };
        let mcp_line = if self.recommended_mcp.is_empty() {
            "kali-mcp".to_string()
        } else {
            self.recommended_mcp
                .iter()
                .take(3)
                .cloned()
                .collect::<Vec<_>>()
                .join(", ")
        };
        let brief_summary: String = self.summary.trim().chars().take(120).collect();
        let top_signals = self
            .matched_signals
            .iter()
            .take(3)
            .cloned()
            .collect::<Vec<_>>()
            .join(", ");
        format!(
            "- `{}` ({}) | 命中: {} | MCP: {}{}\n  摘要: {}（如需完整步骤请调用 `Skill(\"{}\")`）\n",
            self.slug,
            self.source_group,
            top_signals,
            mcp_line,
            scripts_part,
            brief_summary,
            self.slug
        )
    }
}

/// Zero-LLM deterministic fingerprint-driven Skill router (`design-v0-6-6.md` §6.3, < 2ms).
/// Unified across built-in bundles (`agents/trigger.yaml`) and store-installed skills (`.handler/auto-trigger.yaml`).
pub struct SkillRouter;

impl SkillRouter {
    /// Matches skills against `task_text`, `observed_fingerprints`, and `workspace_files`.
    /// Returns Top `top_k` (typically 1–2) highest-scoring skills above threshold.
    pub fn match_skills(
        skills_dirs: &[PathBuf],
        task_text: &str,
        observed_fingerprints: &[String],
        workspace_files: &[String],
        top_k: usize,
    ) -> Vec<MatchedSkillCard> {
        Self::match_skills_for_mode(
            skills_dirs,
            task_text,
            observed_fingerprints,
            workspace_files,
            crate::assets::ProjectMode::Pentest,
            top_k,
        )
    }

    /// v0.6.7 mode-aware Zero-LLM Skill router (`src` boosts `src-*` & suppresses `ctf-*`,
    /// `ctf` boosts `ctf-*`, `audit` boosts static SAST/review skills).
    pub fn match_skills_for_mode(
        skills_dirs: &[PathBuf],
        task_text: &str,
        observed_fingerprints: &[String],
        workspace_files: &[String],
        project_mode: crate::assets::ProjectMode,
        top_k: usize,
    ) -> Vec<MatchedSkillCard> {
        let Ok(registry) = SkillRegistry::scan_dirs_deduped(skills_dirs) else {
            return Vec::new();
        };
        Self::match_registry_for_mode(
            &registry,
            task_text,
            observed_fingerprints,
            workspace_files,
            project_mode,
            top_k,
        )
    }

    pub fn match_registry(
        registry: &SkillRegistry,
        task_text: &str,
        observed_fingerprints: &[String],
        workspace_files: &[String],
        top_k: usize,
    ) -> Vec<MatchedSkillCard> {
        Self::match_registry_for_mode(
            registry,
            task_text,
            observed_fingerprints,
            workspace_files,
            crate::assets::ProjectMode::Pentest,
            top_k,
        )
    }

    pub fn match_registry_for_mode(
        registry: &SkillRegistry,
        task_text: &str,
        observed_fingerprints: &[String],
        workspace_files: &[String],
        project_mode: crate::assets::ProjectMode,
        top_k: usize,
    ) -> Vec<MatchedSkillCard> {
        use crate::assets::ProjectMode;
        let cap = top_k.clamp(1, 5);
        let task_low = task_text.to_ascii_lowercase();
        let fp_joined = observed_fingerprints.join("\n").to_ascii_lowercase();
        let combined_hay = format!("{task_low}\n{fp_joined}");
        let ws_low: Vec<String> = workspace_files
            .iter()
            .map(|f| f.to_ascii_lowercase())
            .collect();

        let mut scored: Vec<MatchedSkillCard> = Vec::new();

        for entry in registry.list() {
            let slug_low = entry.meta.name.to_ascii_lowercase();
            let explicit_mention = has_exact_slash_command(task_text, &slug_low);

            // SRC mode silently suppresses `ctf-*` skills unless explicitly invoked via `/ctf-...`
            if project_mode == ProjectMode::Src && slug_low.starts_with("ctf-") && !explicit_mention {
                continue;
            }

            let trigger = load_skill_trigger_spec(&entry.skill_dir, &entry.meta);
            let mut score = 0usize;
            let mut intent_score = 0usize;
            let mut has_strong_signal = false;
            let mut signals: Vec<String> = Vec::new();
            let mut seen_sig: HashSet<String> = HashSet::new();

            // Explicit `/slug` mention gets immediate top priority
            if explicit_mention {
                score += 20;
                intent_score += 20;
                has_strong_signal = true;
                if seen_sig.insert(format!("/{}", entry.meta.name)) {
                    signals.push(format!("/{}", entry.meta.name));
                }
            }

            // Tech stack matches (weight 4 in fingerprints, 3 in task text)
            for tech in &trigger.tech_stack {
                let t = tech.trim().to_ascii_lowercase();
                if t.len() < 2 {
                    continue;
                }
                if contains_signal_token(&fp_joined, &t) {
                    score += 4;
                    intent_score += 4;
                    has_strong_signal = true;
                    if seen_sig.insert(t.clone()) {
                        signals.push(t);
                    }
                } else if contains_signal_token(&task_low, &t) {
                    score += 3;
                    intent_score += 3;
                    if t.len() >= 4 {
                        has_strong_signal = true;
                    }
                    if seen_sig.insert(t.clone()) {
                        signals.push(t);
                    }
                }
            }

            // Keyword matches (weight 2)
            for kw in &trigger.keywords {
                let k = kw.trim().to_ascii_lowercase();
                if k.chars().count() < 2 {
                    continue;
                }
                if contains_signal_token(&combined_hay, &k) {
                    score += 2;
                    intent_score += 2;
                    if seen_sig.insert(k.clone()) {
                        signals.push(k);
                    }
                }
            }

            // File magic / workspace file matches (weight 4) — skip boilerplate workspace metadata
            // files (e.g. `scope.md`, `inventory.json`, `workspace.toml`, `agents.md`) so auto-created
            // project scaffolding NEVER causes false-positive skill activation on unrelated turns.
            const BOILERPLATE_WS_FILES: &[&str] = &[
                "scope.md",
                "inventory.json",
                "workspace.toml",
                "workspace.toml.deleted",
                "project_meta.json",
                "agents.md",
                "readme.md",
                ".gitignore",
            ];
            let mut matched_file_magic = false;
            for fm in &trigger.file_magic {
                let f = fm.trim().to_ascii_lowercase();
                if f.is_empty() || BOILERPLATE_WS_FILES.iter().any(|b| *b == f) {
                    continue;
                }
                if ws_low.iter().any(|wf| {
                    let base = wf.rsplit(['/', '\\']).next().unwrap_or(wf.as_str());
                    if BOILERPLATE_WS_FILES.iter().any(|b| *b == base) {
                        return false;
                    }
                    base == f || wf.ends_with(&f)
                }) {
                    score += 4;
                    matched_file_magic = true;
                    has_strong_signal = true;
                    if seen_sig.insert(f.clone()) {
                        signals.push(f);
                    }
                }
            }

            // High-precision activation gate to eliminate noisy context injection:
            // - Explicit `/slug` always passes.
            // - Otherwise require genuine current-turn relevance (`intent_score >= 2` when backed by
            //   a non-boilerplate topic `file_magic`, or `intent_score >= 4` on prompt/fingerprints alone)
            //   plus strong signal / multi-signal agreement.
            let passes_gate = if explicit_mention {
                true
            } else if matched_file_magic {
                intent_score >= 2 && score >= 6
            } else {
                intent_score >= 4 && (has_strong_signal || score >= 6)
            };
            if !passes_gate {
                continue;
            }

            // Apply v0.6.7 project_mode priority tilt ONLY after base relevance gate passes
            match project_mode {
                ProjectMode::Src => {
                    if slug_low.starts_with("src-") {
                        score += 6;
                        signals.push("mode:src".to_string());
                    } else if entry
                        .meta
                        .category
                        .to_ascii_lowercase()
                        .contains("web")
                    {
                        score += 2;
                    }
                }
                ProjectMode::Ctf => {
                    if slug_low.starts_with("ctf-") {
                        score += 6;
                        signals.push("mode:ctf".to_string());
                    }
                }
                ProjectMode::Audit => {
                    if slug_low.contains("audit")
                        || slug_low.contains("review")
                        || slug_low.contains("semgrep")
                        || slug_low.contains("unsafe")
                    {
                        score += 5;
                        signals.push("mode:audit".to_string());
                    }
                }
                ProjectMode::Pentest => {}
            }

            let host_dir = entry.skill_dir.display().to_string();
            let exec_dir_linux = crate::trust::HostExecContext::map_host_path_to_linux(&host_dir);
            let script_paths: Vec<String> = entry
                .scripts
                .iter()
                .filter_map(|p| {
                    p.strip_prefix(&entry.skill_dir)
                        .ok()
                        .map(|r| r.to_string_lossy().replace('\\', "/"))
                })
                .collect();
            let script_exec_paths_linux: Vec<String> = entry
                .scripts
                .iter()
                .map(|p| crate::trust::HostExecContext::map_host_path_to_linux(&p.display().to_string()))
                .collect();

            let mut asset_paths = Vec::new();
            let assets_dir = entry.skill_dir.join("assets");
            if assets_dir.is_dir() {
                if let Ok(rd) = fs::read_dir(&assets_dir) {
                    for ent in rd.flatten() {
                        if ent.path().is_file() {
                            asset_paths.push(format!(
                                "assets/{}",
                                ent.file_name().to_string_lossy()
                            ));
                        }
                    }
                }
            }
            asset_paths.sort();

            let workflow_excerpt = read_skill_workflow_excerpt(&entry.skill_dir, &entry.skill_md_path);
            let title = entry
                .meta
                .title
                .clone()
                .unwrap_or_else(|| entry.meta.name.clone());

            scored.push(MatchedSkillCard {
                slug: entry.meta.name.clone(),
                title,
                source_group: entry
                    .source_group
                    .clone()
                    .unwrap_or_else(|| "builtin".to_string()),
                score,
                is_explicit: explicit_mention,
                matched_signals: signals.into_iter().take(6).collect(),
                summary: entry.meta.summary.clone(),
                skill_dir: host_dir,
                exec_dir_linux,
                script_paths,
                script_exec_paths_linux,
                asset_paths,
                workflow_excerpt,
                recommended_mcp: trigger.recommended_mcp,
            });
        }

        scored.sort_by(|a, b| {
            b.score
                .cmp(&a.score)
                .then_with(|| {
                    source_priority(&b.source_group).cmp(&source_priority(&a.source_group))
                })
                .then_with(|| a.slug.cmp(&b.slug))
        });
        scored.truncate(cap);
        scored
    }
}

/// Pure, auditable plan produced by `plan_skill_router_injection` — used identically by Desktop
/// and by T93/T108 acceptance tests to assert selected slugs, injection role, and body text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillRouterPlan {
    pub selected: Vec<MatchedSkillCard>,
    pub activation_cards: Vec<String>,
    pub injection_role: &'static str,
    pub injection_position: &'static str,
    pub has_explicit_skill: bool,
}

pub fn skill_router_activation_card_text(card: &MatchedSkillCard) -> String {
    card.render_activation_card()
}

/// Computes which skills (if any) would be selected and how their lightweight pointers
/// would be injected into the message stream for the given `iter`.
/// URLs and local paths in `task_text` never produce explicit activations.
pub fn plan_skill_router_injection(
    skills_dirs: &[PathBuf],
    task_text: &str,
    observed_fingerprints: &[String],
    workspace_files: &[String],
    project_mode: crate::assets::ProjectMode,
    top_k: usize,
    iter: usize,
    max_auto_per_turn: usize,
    already_activated: &std::collections::HashSet<String>,
) -> SkillRouterPlan {
    let tokens = extract_slash_skill_tokens(task_text);
    let has_explicit = if tokens.is_empty() {
        false
    } else {
        SkillRegistry::scan_dirs_deduped(skills_dirs)
            .ok()
            .is_some_and(|r| {
                tokens.iter().any(|tok| {
                    r.get_index(tok).is_some()
                        || r.list()
                            .iter()
                            .any(|e| normalize_skill_slug(&e.meta.name).eq_ignore_ascii_case(tok))
                })
            })
    };
    let matched = SkillRouter::match_skills_for_mode(
        skills_dirs,
        task_text,
        observed_fingerprints,
        workspace_files,
        project_mode,
        if has_explicit { top_k.max(2) } else { top_k },
    );
    let mut selected = Vec::new();
    for card in matched {
        if already_activated.contains(&card.slug) {
            continue;
        }
        if !card.is_explicit && selected.len() >= max_auto_per_turn {
            continue;
        }
        selected.push(card);
    }
    let activation_cards = selected
        .iter()
        .map(|c| format!("[SkillRouter 轻量指针]\n{}", c.render_activation_card()))
        .collect();
    SkillRouterPlan {
        selected,
        activation_cards,
        injection_role: if iter == 0 { "system" } else { "user" },
        injection_position: if iter == 0 { "after_layer1_system_prefix" } else { "tail_append_user_event" },
        has_explicit_skill: has_explicit,
    }
}

fn contains_signal_token(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() || haystack.is_empty() {
        return false;
    }
    // For short pure-ASCII alphanumeric tokens (e.g. `jwt`, `src`, `api`, `otp`), require
    // word-boundary matching so substrings inside unrelated words (like `bsrc` or `rapid`)
    // never cause false-positive skill activations.
    let short_ascii_word =
        needle.len() <= 4 && needle.bytes().all(|b| b.is_ascii_alphanumeric());
    if !short_ascii_word {
        return haystack.contains(needle);
    }
    let hay = haystack.as_bytes();
    let ned = needle.as_bytes();
    let mut start = 0usize;
    while let Some(rel) = haystack[start..].find(needle) {
        let pos = start + rel;
        let end = pos + ned.len();
        let left_ok = pos == 0 || !hay[pos - 1].is_ascii_alphanumeric();
        let right_ok = end >= hay.len() || !hay[end].is_ascii_alphanumeric();
        if left_ok && right_ok {
            return true;
        }
        start = pos + 1;
    }
    false
}

fn load_skill_trigger_spec(skill_dir: &Path, meta: &SkillMetadata) -> SkillTriggerSpec {
    let candidates = [
        skill_dir.join("agents").join("trigger.yaml"),
        skill_dir.join(".handler").join("auto-trigger.yaml"),
    ];
    for p in candidates {
        if p.is_file() {
            if let Ok(raw) = fs::read_to_string(&p) {
                if let Ok(spec) = serde_yaml::from_str::<SkillTriggerSpec>(&raw) {
                    return spec;
                }
            }
        }
    }
    SkillTriggerSpec {
        skill_id: meta.name.clone(),
        version: meta.version.clone(),
        tech_stack: meta.triggers.clone(),
        keywords: meta.triggers.clone(),
        file_magic: Vec::new(),
        stages: meta.stages.clone(),
        recommended_mcp: meta.required_mcp_tools.clone(),
        permission_ceiling: None,
    }
}

fn read_skill_workflow_excerpt(skill_dir: &Path, skill_md_path: &Path) -> String {
    let wf = skill_dir.join("references").join("workflow.md");
    let raw = if wf.is_file() {
        fs::read_to_string(&wf).unwrap_or_default()
    } else {
        fs::read_to_string(skill_md_path)
            .ok()
            .and_then(|s| split_frontmatter(&s, skill_md_path).ok().map(|(_, b)| b.to_string()))
            .unwrap_or_default()
    };
    raw.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .take(8)
        .collect::<Vec<_>>()
        .join("\n")
        .chars()
        .take(520)
        .collect()
}
