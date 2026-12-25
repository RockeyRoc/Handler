use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
    tauri_build::build();

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let skills_root = manifest_dir.join("../../../skills");
    let builtin_dir = skills_root.join("builtin");
    let registry_path = skills_root.join("registry.json");

    println!("cargo:rerun-if-changed={}", builtin_dir.display());
    println!("cargo:rerun-if-changed={}", registry_path.display());

    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let dest_path = out_dir.join("builtin_skills.rs");

    let mut md_entries = Vec::new();

    if builtin_dir.is_dir() {
        if let Ok(rd) = fs::read_dir(&builtin_dir) {
            for ent in rd.flatten() {
                let p = ent.path();
                if p.is_dir() {
                    let skill_md = p.join("SKILL.md");
                    if skill_md.is_file() {
                        if let Some(slug) = p.file_name().and_then(|s| s.to_str()) {
                            md_entries.push((slug.to_string(), skill_md));
                        }
                    }
                }
            }
        }
    }
    // Also embed top-level first-party skills directly under `skills/<slug>/SKILL.md` (e.g. `writeup-human-craft`)
    if skills_root.is_dir() {
        if let Ok(rd) = fs::read_dir(&skills_root) {
            for ent in rd.flatten() {
                let p = ent.path();
                if p.is_dir() {
                    let Some(slug) = p.file_name().and_then(|s| s.to_str()) else {
                        continue;
                    };
                    if matches!(slug, "builtin" | "cyberstrike" | "installed" | "custom") {
                        continue;
                    }
                    let skill_md = p.join("SKILL.md");
                    if skill_md.is_file() && !md_entries.iter().any(|(s, _)| s == slug) {
                        println!("cargo:rerun-if-changed={}", skill_md.display());
                        md_entries.push((slug.to_string(), skill_md));
                    }
                }
            }
        }
    }
    md_entries.sort_by(|a, b| a.0.cmp(&b.0));

    // Only embed SKILL.md metadata and registry.json (never embed auxiliary scripts into the PE binary;
    // auxiliary scripts live cleanly in the external `skills/builtin/` directory deployed beside Handler.exe).
    let mut code = String::from("pub const BUILTIN_SKILLS: &[(&str, &str)] = &[\n");
    for (slug, md_path) in &md_entries {
        let abs = fs::canonicalize(md_path).unwrap_or_else(|_| md_path.clone());
        let abs_str = abs
            .to_string_lossy()
            .trim_start_matches(r"\\?\")
            .replace('\\', "/");
        code.push_str(&format!(
            "    ({slug:?}, include_str!({abs_str:?})),\n"
        ));
    }
    code.push_str("];\n\n");

    code.push_str("pub const BUILTIN_SKILL_FILES: &[(&str, &str, &str)] = &[];\n\n");

    let reg_abs = fs::canonicalize(&registry_path).unwrap_or(registry_path);
    let reg_str = reg_abs
        .to_string_lossy()
        .trim_start_matches(r"\\?\")
        .replace('\\', "/");
    code.push_str(&format!(
        "pub const BUILTIN_SKILLS_REGISTRY_JSON: &str = include_str!({reg_str:?});\n"
    ));

    fs::write(&dest_path, code).expect("write generated builtin_skills.rs");
}
