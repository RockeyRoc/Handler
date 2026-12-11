use std::fs;
use std::path::Path;

use handler_core::{SkillMetadata, SkillRegistry};

use crate::error::{BrainError, BrainResult};
use crate::model::{ExperienceCard, ExportedSkillResult, SkillExportOptions};
use crate::store::BrainStore;

/// Converts an arbitrary title into a safe lowercase hyphenated Skill directory slug.
pub fn slugify_skill_name(raw: &str) -> String {
    let mut slug = String::new();
    let mut prev_hyphen = false;

    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            prev_hyphen = false;
        } else if !prev_hyphen && !slug.is_empty() {
            slug.push('-');
            prev_hyphen = true;
        }
    }

    let trimmed = slug.trim_matches('-').to_string();
    if trimmed.is_empty() {
        // Stable short FNV-1a hex suffix when the title contains only non-ASCII characters.
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for b in raw.as_bytes() {
            hash ^= u64::from(*b);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
        format!("brain-skill-{:08x}", (hash & 0xffff_ffff) as u32)
    } else if trimmed.len() > 48 {
        trimmed[..48].trim_end_matches('-').to_string()
    } else {
        trimmed
    }
}

/// Renders a valid CyberStrike-style `SKILL.md` document from an `ExperienceCard`,
/// serializing YAML frontmatter via `serde_yaml` so arbitrary characters cannot break parsing.
pub fn render_skill_markdown(
    card: &ExperienceCard,
    skill_name: &str,
    category: &str,
    offline_ready: bool,
) -> BrainResult<(String, Vec<String>)> {
    let mut triggers = card.tags.clone();
    if triggers.is_empty() {
        triggers.push(skill_name.to_string());
        triggers.push(category.to_string());
    }

    let meta = SkillMetadata {
        name: skill_name.to_string(),
        category: category.to_string(),
        triggers: triggers.clone(),
        summary: format!(
            "Distilled playbook from {}: {}",
            card.target_fingerprint, card.title
        ),
        offline_ready,
        required_mcp_tools: Vec::new(),
        ..Default::default()
    };

    let yaml_raw = serde_yaml::to_string(&meta)?;
    let yaml_body = yaml_raw
        .strip_prefix("---\n")
        .unwrap_or(&yaml_raw)
        .trim_end();

    let pitfalls_md = if card.pitfalls.is_empty() {
        "- Enforce baseline vs attack contrast before reporting Confirmed.".to_string()
    } else {
        card.pitfalls
            .iter()
            .map(|p| format!("- {p}"))
            .collect::<Vec<_>>()
            .join("\n")
    };

    let doc = format!(
        "---\n{yaml_body}\n---\n\n# {}\n\n## Objective\nApply verified exploitation & triage experience recalled from Handler Second Brain (`{}`).\n\n## Target Fingerprint\n- `{}`\n\n## Trigger Condition\n- {}\n\n## Effective Payload Template\n```text\n{}\n```\n\n## Standard Operating Procedure\n1. Confirm baseline behavior on the candidate endpoint/binary.\n2. Parameterize and test the recalled payload template against clean vs control inputs.\n3. Persist raw HTTP diff / command output to `artifacts/<run_id>/` before JEV evaluation.\n\n## Causal Chain Summary\n{}\n\n## Pitfalls & Anti-False-Positive Notes\n{}\n\n## Provenance\n- Card ID: `{}`\n- Source Run: `{}` (`{}`)\n- Confidence: {:.2}\n",
        card.title,
        card.id,
        card.target_fingerprint,
        card.trigger_condition,
        card.payload_template,
        card.causal_chain_summary,
        pitfalls_md,
        card.id,
        card.source_run_id,
        card.evidence_path,
        card.confidence,
    );

    Ok((doc, triggers))
}

/// Exports a stored `ExperienceCard` into `<output_root>/<skill_name>/SKILL.md`,
/// immediately validates it via `SkillRegistry::scan_dirs`, and updates `exported_skill_name` in `brain.db`.
pub fn export_card_to_skill(
    brain: &BrainStore,
    card_id: &str,
    opts: &SkillExportOptions,
) -> BrainResult<ExportedSkillResult> {
    let card = brain.get_card(card_id)?;

    let skill_name = opts
        .skill_name
        .as_deref()
        .map(slugify_skill_name)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| slugify_skill_name(&card.title));

    let category = opts
        .category
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(card.category.as_str())
        .to_string();

    let skill_dir = opts.output_root.join(&skill_name);
    let skill_md_path = skill_dir.join("SKILL.md");

    if skill_md_path.exists() && !opts.overwrite {
        return Err(BrainError::SkillAlreadyExists(skill_md_path));
    }

    fs::create_dir_all(&skill_dir).map_err(|source| BrainError::Io {
        path: skill_dir.clone(),
        source,
    })?;

    let (markdown, triggers) =
        render_skill_markdown(&card, &skill_name, &category, opts.offline_ready)?;

    fs::write(&skill_md_path, markdown).map_err(|source| BrainError::Io {
        path: skill_md_path.clone(),
        source,
    })?;

    // Immediately verify L0/L1 roundtrip compatibility with Handler's SkillRegistry.
    let reg = SkillRegistry::scan_dirs(std::slice::from_ref(&skill_dir))?;
    let _loaded = reg.load_body(&skill_name)?;

    brain.mark_exported_skill(&card.id, &skill_name)?;

    Ok(ExportedSkillResult {
        card_id: card.id,
        skill_name,
        skill_dir,
        skill_md_path,
        category,
        triggers,
    })
}

/// Helper validating that `output_root` is writable before starting export.
pub fn ensure_skills_root(root: &Path) -> BrainResult<()> {
    fs::create_dir_all(root).map_err(|source| BrainError::Io {
        path: root.to_path_buf(),
        source,
    })
}
