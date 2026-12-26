use std::fs;
use std::path::Path;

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
    } else if hay.contains("auth") || hay.contains("idor") || hay.contains("access") || hay.contains("session") {
        "auth-idor"
    } else if hay.contains("ssrf") || hay.contains("cloud") || hay.contains("metadata") {
        "ssrf-cloud"
    } else if hay.contains("deserial") {
        "deserialization"
    } else if hay.contains("upload") || hay.contains("xxe") || hay.contains("xml") || hay.contains("path") {
        "upload-xxe"
    } else if hay.contains("template") || hay.contains("command") || hay.contains("exec") {
        "ssti-rce"
    } else if hay.contains("api") || hay.contains("graphql") {
        "api-graphql"
    } else if hay.contains("xss") || hay.contains("script") || hay.contains("dom") || hay.contains("client") {
        "js-frontend"
    } else if hay.contains("kerberos") || hay.contains("credential") || hay.contains("active directory") {
        "ad-kerberos"
    } else if hay.contains("container") || hay.contains("kubernetes") {
        "k8s-container"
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

/// Loads ARTEX official taxonomy packs (`wstg.json`, `cwe.json`, `attack.json`)
/// into ready-to-index `KbEntryDraft` records without fabricating exploits.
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
            let body = if rec.url.is_empty() {
                rec.description.clone()
            } else {
                format!("{}\n\nReference: {}", rec.description, rec.url)
            };
            out.push(KbEntryDraft {
                code: Some(format!("artex-{}", rec.id.to_ascii_lowercase())),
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
                verified_note: format!("Ported from ARTEX {} taxonomy", pack.source),
                engagement: "builtin-artex-taxonomy".to_string(),
                asset_target: "general".to_string(),
            });
        }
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
