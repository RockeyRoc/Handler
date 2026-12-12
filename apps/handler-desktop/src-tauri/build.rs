use std::env;
use std::fs;
use std::path::{Path, PathBuf};

fn collect_files_recursively(root: &Path, dir: &Path, out: &mut Vec<(String, PathBuf)>) {
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for ent in rd.flatten() {
        let p = ent.path();
        let name = ent.file_name().to_string_lossy().to_string();
        if name.starts_with('.') || name == "__pycache__" {
            continue;
        }
        if p.is_dir() {
            collect_files_recursively(root, &p, out);
        } else if p.is_file() {
            if let Ok(rel) = p.strip_prefix(root) {
                let rel_str = rel.to_string_lossy().replace('\\', "/");
                out.push((rel_str, p));
            }
        }
    }
}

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
    let mut bundle_files: Vec<(String, String, PathBuf)> = Vec::new();

    if builtin_dir.is_dir() {
        if let Ok(rd) = fs::read_dir(&builtin_dir) {
            for ent in rd.flatten() {
                let p = ent.path();
                if p.is_dir() {
                    let skill_md = p.join("SKILL.md");
                    if skill_md.is_file() {
                        if let Some(slug) = p.file_name().and_then(|s| s.to_str()) {
                            md_entries.push((slug.to_string(), skill_md));
                            let mut sub_files = Vec::new();
                            collect_files_recursively(&p, &p, &mut sub_files);
                            sub_files.sort_by(|a, b| a.0.cmp(&b.0));
                            for (rel, full) in sub_files {
                                bundle_files.push((slug.to_string(), rel, full));
                            }
                        }
                    }
                }
            }
        }
    }
    md_entries.sort_by(|a, b| a.0.cmp(&b.0));
    bundle_files.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));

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

    code.push_str("pub const BUILTIN_SKILL_FILES: &[(&str, &str, &str)] = &[\n");
    for (slug, rel_path, full_path) in &bundle_files {
        let abs = fs::canonicalize(full_path).unwrap_or_else(|_| full_path.clone());
        let abs_str = abs
            .to_string_lossy()
            .trim_start_matches(r"\\?\")
            .replace('\\', "/");
        code.push_str(&format!(
            "    ({slug:?}, {rel_path:?}, include_str!({abs_str:?})),\n"
        ));
    }
    code.push_str("];\n\n");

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
