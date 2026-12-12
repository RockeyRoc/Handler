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
                        "scripts" | "references" | "examples" | "assets" | "node_modules" | "__pycache__"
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
    if norm.contains("/skills/builtin/") || norm.ends_with("/skills/builtin") {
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
