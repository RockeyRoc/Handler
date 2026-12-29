use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::models::{KbEntryDraft, KbEntryType, KbTier};

#[derive(Debug, Deserialize)]
struct TaxonomyPack {
    source: String,
    entries: Vec<TaxonomyRecord>,
}

#[derive(Debug, Deserialize)]
struct TaxonomyRecord {
    id: String,
    name: String,
    #[serde(default)]
    category: Vec<String>,
    #[serde(default)]
    description: String,
    #[serde(default)]
    url: String,
}

fn map_category(source: &str, name: &str, cats: &[String]) -> String {
    let hay = format!("{} {}", name, cats.join(" ")).to_ascii_lowercase();
    if hay.contains("sql") || hay.contains("inject") {
        "web-injection"
    } else if hay.contains("auth")
        || hay.contains("idor")
        || hay.contains("access")
        || hay.contains("session")
        || hay.contains("oauth")
        || hay.contains("jwt")
    {
        "auth-idor"
    } else if hay.contains("ssrf") || hay.contains("cloud") || hay.contains("metadata") {
        "ssrf-cloud"
    } else if hay.contains("deserial") || hay.contains("pickle") {
        "deserialization"
    } else if hay.contains("upload")
        || hay.contains("xxe")
        || hay.contains("xml")
        || hay.contains("path")
    {
        "upload-xxe"
    } else if hay.contains("template") || hay.contains("command") || hay.contains("exec") || hay.contains("ssti") || hay.contains("rce") {
        "ssti-rce"
    } else if hay.contains("api") || hay.contains("graphql") || hay.contains("src") || hay.contains("bola") {
        "api-graphql"
    } else if hay.contains("xss")
        || hay.contains("script")
        || hay.contains("dom")
        || hay.contains("client")
        || hay.contains("prototype")
        || hay.contains("cors")
        || hay.contains("smuggling")
    {
        "js-frontend"
    } else if hay.contains("kerberos") || hay.contains("credential") || hay.contains("active directory") || hay.contains("ad-") {
        "ad-kerberos"
    } else if hay.contains("container") || hay.contains("kubernetes") || hay.contains("k8s") || hay.contains("docker") {
        "k8s-container"
    } else if hay.contains("android") || hay.contains("mobile") || hay.contains("apk") || hay.contains("ios") || hay.contains("frida") {
        "mobile-client"
    } else if hay.contains("glibc")
        || hay.contains("pwn")
        || hay.contains("reverse")
        || hay.contains("heap")
        || hay.contains("stack")
        || hay.contains("kernel")
        || hay.contains("elf")
        || hay.contains("wasm")
        || hay.contains("obfuscation")
        || hay.contains("antidebug")
        || hay.contains("unpacking")
        || hay.contains("seccomp")
        || hay.contains("fmtstr")
    {
        "binary-reverse"
    } else if hay.contains("lateral") || hay.contains("pivot") || hay.contains("proxy") {
        "network-pivot"
    } else if source == "attack" {
        "network-pivot"
    } else if source == "cwe" {
        "source-audit"
    } else {
        "api-graphql"
    }
    .to_string()
}

/// Loads official taxonomy packs (`wstg.json`, `cwe.json`, `attack.json`)
/// into ready-to-index `KbEntryDraft` records with structured verification checklists.
pub fn load_artex_taxonomy_dir(dir: &Path, max_per_source: usize) -> Vec<KbEntryDraft> {
    let mut out = Vec::new();
    for filename in ["wstg.json", "cwe.json", "attack.json"] {
        let path = dir.join(filename);
        let Ok(raw) = fs::read_to_string(&path) else {
            continue;
        };
        let Ok(pack) = serde_json::from_str::<TaxonomyPack>(&raw) else {
            continue;
        };
        for rec in pack.entries.into_iter().take(max_per_source) {
            let category = map_category(&pack.source, &rec.name, &rec.category);
            let tier = if pack.source == "wstg" {
                KbTier::Ammo
            } else {
                KbTier::Playbook
            };
            let entry_type = if pack.source == "wstg" {
                KbEntryType::Poc
            } else {
                KbEntryType::Methodology
            };
            let mut tags = rec.category.clone();
            tags.push(pack.source.clone());
            tags.push(rec.id.clone());
            let ref_line = if rec.url.is_empty() {
                String::new()
            } else {
                format!("\n\n## 参考标准\n- 官方文档: {}", rec.url)
            };
            let body = format!(
                "# {} · {}\n\n## 概述\n{}\n\n## 核查要点\n- 归类方向: `{}`\n- 标识编号: `{}`\n- 确认授权范围后，通过流量对比与最小化复现步骤验证是否存在风险。\n- 留存原始请求/响应与状态差异作为可验证证据。{}",
                rec.id, rec.name, rec.description, category, rec.id, ref_line
            );
            out.push(KbEntryDraft {
                code: Some(format!("kb-{}", rec.id.to_ascii_lowercase())),
                title: format!("{} · {}", rec.id, rec.name),
                tier: Some(tier),
                category,
                entry_type: Some(entry_type),
                product: pack.source.to_ascii_uppercase(),
                cwe_cve: rec.id.clone(),
                tags,
                summary: rec.description.chars().take(180).collect(),
                body,
                verified: pack.source == "wstg",
                verified_note: format!("Handler built-in {} taxonomy reference", pack.source),
                engagement: "builtin-taxonomy".to_string(),
                asset_target: "general".to_string(),
            });
        }
    }
    out
}

fn walk_md_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for p in paths {
        if p.is_dir() {
            let fname = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if fname.starts_with('.') || fname == "artex-taxonomy" {
                continue;
            }
            walk_md_files(&p, out);
        } else if matches!(
            p.extension()
                .and_then(|e| e.to_str())
                .map(|s| s.to_ascii_lowercase())
                .as_deref(),
            Some("md") | Some("markdown")
        ) {
            out.push(p);
        }
    }
}

/// Loads all built-in rich Markdown knowledge base documents under `kb/`
/// (`01-Web`, `02-Pwn`, `03-Reverse`, `07-Mobile`, `08-SRC`, etc.) into structured KB entries.
pub fn load_builtin_markdown_dir(kb_root: &Path) -> Vec<KbEntryDraft> {
    let mut files = Vec::new();
    walk_md_files(kb_root, &mut files);
    let mut out = Vec::new();
    for file in files {
        let Ok(raw) = fs::read_to_string(&file) else {
            continue;
        };
        let rel = file
            .strip_prefix(kb_root)
            .unwrap_or(&file)
            .to_string_lossy()
            .replace('\\', "/");
        let top_dir = rel.split('/').next().unwrap_or("general").to_string();
        let stem = file
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("doc")
            .to_string();
        let title = raw
            .lines()
            .find_map(|l| l.trim().strip_prefix("# ").map(|s| s.trim().to_string()))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| stem.replace('-', " "));
        let summary: String = raw
            .lines()
            .filter(|l| {
                let t = l.trim();
                !t.is_empty() && !t.starts_with('#') && !t.starts_with("---") && !t.starts_with("```")
            })
            .take(2)
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(180)
            .collect();
        let category = map_category(&top_dir, &format!("{top_dir} {stem} {title}"), &[top_dir.clone()]);
        let is_ammo = top_dir.starts_with("01-") || top_dir.starts_with("08-");
        let code = format!(
            "builtin-{}",
            rel.trim_end_matches(".md")
                .trim_end_matches(".markdown")
                .to_ascii_lowercase()
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
                .collect::<String>()
                .trim_matches('-')
        );
        out.push(KbEntryDraft {
            code: Some(code),
            title,
            tier: Some(if is_ammo { KbTier::Ammo } else { KbTier::Playbook }),
            category,
            entry_type: Some(if is_ammo { KbEntryType::Poc } else { KbEntryType::Methodology }),
            product: top_dir.clone(),
            cwe_cve: String::new(),
            tags: vec!["builtin".to_string(), top_dir, stem],
            summary,
            body: raw,
            verified: true,
            verified_note: "Handler built-in verified knowledge base".to_string(),
            engagement: "builtin-kb".to_string(),
            asset_target: "general".to_string(),
        });
    }
    out
}

/// Emits space-separated CJK 2-grams alongside ASCII tokens for SQLite FTS5 `unicode61`.
pub fn tokenize_bilingual_fts(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 32);
    let chars: Vec<char> = input.chars().collect();
    out.push_str(input);
    let mut run: Vec<char> = Vec::new();
    let flush = |run: &mut Vec<char>, out: &mut String| {
        if run.len() >= 2 {
            for w in run.windows(2) {
                out.push(' ');
                out.push(w[0]);
                out.push(w[1]);
            }
        }
        run.clear();
    };
    for ch in chars {
        if ('\u{4E00}'..='\u{9FFF}').contains(&ch) {
            run.push(ch);
        } else {
            flush(&mut run, &mut out);
        }
    }
    flush(&mut run, &mut out);
    out
}
