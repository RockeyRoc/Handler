//! Human-Craft Reproducible Writeup Engine (`writeup-human-craft`, Handler v0.8.0).
//!
//! Generates researcher-grade, 1:1 reproducible writeups for SRC / Authorized Pentests and CTF:
//! - Strips dead-end exploration logs and temporary scratch scripts (`scratch/tmp_*`)
//! - Prioritizes browser interaction steps + `:6521` raw HTTP Request/Response pairs with
//!   modified-parameter annotations + redacted screenshots over raw `curl` logs
//! - Redacts Cookie, Authorization/Bearer tokens, phone numbers, and ID numbers while keeping structure
//! - Verifies every referenced attachment exists on disk with real SHA-256 checksums (`Repro Gate`)
//! - Exports `writeup.md` and a self-contained `writeup_bundle.zip` archive.

use std::fs;
use std::path::{Path, PathBuf};

use chrono::Utc;
use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::error::{CoreError, CoreResult};
use crate::paths::PathRedactor;
use crate::trust::sha256_file_hex;

/// Built-in human-craft Writeup skill text bundled from `skills/writeup-human-craft/SKILL.md`.
pub const WRITEUP_HUMAN_CRAFT_SKILL_MD: &str =
    include_str!("../../../skills/writeup-human-craft/SKILL.md");

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WriteupTemplateKind {
    SrcPentest,
    CtfOfficial,
}

impl Default for WriteupTemplateKind {
    fn default() -> Self {
        Self::SrcPentest
    }
}

/// Raw HTTP exchange captured via Handler's `:6521` proxy (or Burp/Yakit).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RawHttpExchange {
    pub label: String,
    pub raw_request: String,
    pub raw_response: String,
    /// Optional parameter/header modified to trigger the vulnerability (highlighted with `<-- [修改点]`).
    #[serde(default)]
    pub modified_param_hint: Option<String>,
    /// Optional `:6521` proxy timeline ID.
    #[serde(default)]
    pub capture_id: Option<String>,
    /// Optional relative artifact path where the raw pair is persisted.
    #[serde(default)]
    pub artifact_rel_path: Option<String>,
}

/// Browser screenshot attached to a reproduction step.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WriteupScreenshotRef {
    pub caption: String,
    /// Relative path inside the workspace (e.g. `artifacts/screenshots/step1_normal.png`).
    pub rel_path: String,
}

/// Verified artifact entry in the Writeup Repro Gate checklist.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WriteupArtifactHash {
    pub rel_path: String,
    pub purpose: String,
    pub sha256: String,
    pub size_bytes: u64,
}

/// Structured input for generating a human-craft Writeup.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WriteupInput {
    pub template: WriteupTemplateKind,
    pub title: String,
    #[serde(default)]
    pub severity: String,
    #[serde(default)]
    pub category: String,
    pub target_asset: String,
    pub vuln_type: String,
    pub preconditions: String,
    pub verified_impact: String,
    pub root_cause_analysis: String,
    #[serde(default)]
    pub browser_steps: Vec<String>,
    #[serde(default)]
    pub raw_http_exchanges: Vec<RawHttpExchange>,
    #[serde(default)]
    pub screenshots: Vec<WriteupScreenshotRef>,
    /// Optional minimal clean PoC/exp.py relative path (scratch/tmp_* paths are automatically rejected).
    #[serde(default)]
    pub clean_poc_rel_path: Option<String>,
    /// Optional decompiled pseudocode snippet (for Reverse/Pwn).
    #[serde(default)]
    pub pseudocode_snippet: Option<String>,
    #[serde(default)]
    pub remediation: String,
    #[serde(default)]
    pub verified_flag: Option<String>,
    #[serde(default)]
    pub key_takeaways: Vec<String>,
    /// Whether to mask sensitive credentials/PII (default `true` for SRC).
    #[serde(default = "default_redact_true")]
    pub redact_sensitive: bool,
}

fn default_redact_true() -> bool {
    true
}

/// Output produced by `HumanWriteupEngine::generate_and_verify`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WriteupReproPack {
    pub template: WriteupTemplateKind,
    pub markdown: String,
    pub writeup_md_path: PathBuf,
    pub bundle_zip_path: Option<PathBuf>,
    pub verified_artifacts: Vec<WriteupArtifactHash>,
    pub missing_artifacts: Vec<String>,
    pub repro_gate_passed: bool,
    pub generated_at: String,
}

/// Redacts cookies, authorization headers, Bearer tokens, and personal phone/ID strings
/// while keeping the prefix/suffix structure readable for reviewers.
pub fn redact_http_and_pii(raw: &str) -> String {
    let mut out = raw.to_string();

    // 1. Cookie header values
    if let Ok(re) = Regex::new(r"(?im)^(Cookie:\s*)(.+)$") {
        out = re
            .replace_all(&out, |caps: &regex::Captures| {
                let prefix = &caps[1];
                let val = caps[2].trim();
                format!("{prefix}{}", mask_token_preserving_ends(val, 12, 4))
            })
            .to_string();
    }

    // 2. Authorization / Bearer headers
    if let Ok(re) = Regex::new(r"(?im)^(Authorization:\s*(?:Bearer\s+|Basic\s+)?)([^\r\n]+)$") {
        out = re
            .replace_all(&out, |caps: &regex::Captures| {
                let prefix = &caps[1];
                let val = caps[2].trim();
                format!("{prefix}{}", mask_token_preserving_ends(val, 6, 4))
            })
            .to_string();
    }

    // 3. Mainland China mobile numbers (11 digits starting with 1[3-9])
    if let Ok(re) = Regex::new(r"\b(1[3-9]\d)\d{4}(\d{4})\b") {
        out = re.replace_all(&out, "$1****$2").to_string();
    }

    // 4. 18-digit ID card numbers
    if let Ok(re) = Regex::new(r"\b(\d{4})\d{10}(\d{3}[\dXx])\b") {
        out = re.replace_all(&out, "$1**********$2").to_string();
    }

    // 5. M1 PathRedactor: strip local drive paths, usernames, WSL mounts & local hostnames
    let redactor = PathRedactor::from_env(None);
    out = redactor.redact(&out);

    out
}

fn mask_token_preserving_ends(value: &str, head: usize, tail: usize) -> String {
    let chars: Vec<char> = value.chars().collect();
    if chars.len() <= head + tail + 4 {
        return "[已脱敏]".to_string();
    }
    let h: String = chars[..head].iter().collect();
    let t: String = chars[chars.len() - tail..].iter().collect();
    format!("{h}...[已脱敏]...{t}")
}

/// Highlights the line in a Raw HTTP request containing `modified_param_hint` with `<-- [修改点]`.
pub fn annotate_modified_param(raw_request: &str, hint: Option<&str>) -> String {
    let Some(needle) = hint.map(str::trim).filter(|s| !s.is_empty()) else {
        return raw_request.to_string();
    };
    let mut annotated = false;
    let lines: Vec<String> = raw_request
        .lines()
        .map(|line| {
            if !annotated && line.contains(needle) && !line.contains("[修改点]") {
                annotated = true;
                format!("{line}   <-- [修改点] {needle}")
            } else {
                line.to_string()
            }
        })
        .collect();
    lines.join("\n")
}

/// Filters out noisy temporary scratch script paths (`scratch/tmp_*`, `.tmp`, etc.).
pub fn is_noisy_scratch_path(rel_path: &str) -> bool {
    let norm = rel_path.replace('\\', "/").to_ascii_lowercase();
    norm.contains("scratch/tmp_")
        || norm.contains("/tmp_")
        || norm.ends_with(".tmp")
        || norm.contains("debug_dump")
}

pub struct HumanWriteupEngine;

impl HumanWriteupEngine {
    /// Generates a verified human-craft Writeup markdown + optional `writeup_bundle.zip`
    /// under `output_dir`, validating SHA-256 hashes of all referenced artifacts under `workspace_root`.
    pub fn generate_and_verify(
        workspace_root: &Path,
        output_dir: &Path,
        input: &WriteupInput,
        export_zip: bool,
    ) -> CoreResult<WriteupReproPack> {
        fs::create_dir_all(output_dir).map_err(|source| CoreError::Io {
            path: output_dir.to_path_buf(),
            source,
        })?;

        let mut verified_artifacts: Vec<WriteupArtifactHash> = Vec::new();
        let mut missing_artifacts: Vec<String> = Vec::new();
        let mut bundle_files: Vec<(String, PathBuf)> = Vec::new();

        // 1. Validate screenshots on disk
        for shot in &input.screenshots {
            if is_noisy_scratch_path(&shot.rel_path) {
                continue;
            }
            let abs = resolve_rel(workspace_root, &shot.rel_path);
            if abs.is_file() {
                let (sha, size) = sha256_file_hex(&abs).map_err(|source| CoreError::Io {
                    path: abs.clone(),
                    source,
                })?;
                verified_artifacts.push(WriteupArtifactHash {
                    rel_path: normalize_rel(&shot.rel_path),
                    purpose: shot.caption.clone(),
                    sha256: sha,
                    size_bytes: size,
                });
                bundle_files.push((normalize_rel(&shot.rel_path), abs));
            } else {
                missing_artifacts.push(shot.rel_path.clone());
            }
        }

        // 2. Persist/validate Raw HTTP exchanges
        let mut persisted_http_paths: Vec<(usize, String)> = Vec::new();
        for (idx, ex) in input.raw_http_exchanges.iter().enumerate() {
            let rel_path = if let Some(ref p) = ex.artifact_rel_path {
                normalize_rel(p)
            } else {
                let raw_dir = output_dir.join("raw_http");
                fs::create_dir_all(&raw_dir).map_err(|source| CoreError::Io {
                    path: raw_dir.clone(),
                    source,
                })?;
                let fname = format!("repro_pair_{}.txt", idx + 1);
                let target = raw_dir.join(&fname);
                let req_text = if input.redact_sensitive {
                    redact_http_and_pii(&ex.raw_request)
                } else {
                    ex.raw_request.clone()
                };
                let resp_text = if input.redact_sensitive {
                    redact_http_and_pii(&ex.raw_response)
                } else {
                    ex.raw_response.clone()
                };
                let body = format!(
                    "=== REQUEST ({}) ===\n{}\n\n=== RESPONSE ===\n{}\n",
                    ex.label, req_text, resp_text
                );
                fs::write(&target, body).map_err(|source| CoreError::Io {
                    path: target.clone(),
                    source,
                })?;
                target
                    .strip_prefix(workspace_root)
                    .map(|p| normalize_rel(&p.to_string_lossy()))
                    .unwrap_or_else(|_| format!("raw_http/{fname}"))
            };

            let abs = resolve_rel(workspace_root, &rel_path);
            if abs.is_file() {
                let (sha, size) = sha256_file_hex(&abs).map_err(|source| CoreError::Io {
                    path: abs.clone(),
                    source,
                })?;
                verified_artifacts.push(WriteupArtifactHash {
                    rel_path: rel_path.clone(),
                    purpose: format!("抓包代理导出的原始请求/响应 ({})", ex.label),
                    sha256: sha,
                    size_bytes: size,
                });
                bundle_files.push((rel_path.clone(), abs));
                persisted_http_paths.push((idx, rel_path));
            } else {
                missing_artifacts.push(rel_path);
            }
        }

        // 3. Validate clean PoC / exp.py (reject noisy scratch/tmp_* scripts)
        let clean_poc = input
            .clean_poc_rel_path
            .as_deref()
            .filter(|p| !p.trim().is_empty() && !is_noisy_scratch_path(p));
        if let Some(poc_rel) = clean_poc {
            let abs = resolve_rel(workspace_root, poc_rel);
            if abs.is_file() {
                let (sha, size) = sha256_file_hex(&abs).map_err(|source| CoreError::Io {
                    path: abs.clone(),
                    source,
                })?;
                verified_artifacts.push(WriteupArtifactHash {
                    rel_path: normalize_rel(poc_rel),
                    purpose: "最小化独立可复现 PoC / exp.py".to_string(),
                    sha256: sha,
                    size_bytes: size,
                });
                bundle_files.push((normalize_rel(poc_rel), abs));
            } else {
                missing_artifacts.push(poc_rel.to_string());
            }
        }

        let raw_markdown = render_markdown(input, &verified_artifacts, clean_poc);
        let markdown = if input.redact_sensitive {
            PathRedactor::from_env(Some(workspace_root)).redact(&raw_markdown)
        } else {
            raw_markdown
        };
        let writeup_md_path = output_dir.join("writeup.md");
        fs::write(&writeup_md_path, &markdown).map_err(|source| CoreError::Io {
            path: writeup_md_path.clone(),
            source,
        })?;

        let bundle_zip_path = if export_zip {
            let zip_path = output_dir.join("writeup_bundle.zip");
            let mut zip_entries: Vec<(String, Vec<u8>)> =
                vec![("writeup.md".to_string(), markdown.as_bytes().to_vec())];
            for (rel, abs) in &bundle_files {
                if let Ok(bytes) = fs::read(abs) {
                    zip_entries.push((rel.clone(), bytes));
                }
            }
            write_store_zip(&zip_path, &zip_entries)?;
            Some(zip_path)
        } else {
            None
        };

        Ok(WriteupReproPack {
            template: input.template,
            markdown,
            writeup_md_path,
            bundle_zip_path,
            repro_gate_passed: missing_artifacts.is_empty() && !verified_artifacts.is_empty(),
            verified_artifacts,
            missing_artifacts,
            generated_at: Utc::now().to_rfc3339(),
        })
    }
}

fn render_markdown(
    input: &WriteupInput,
    verified: &[WriteupArtifactHash],
    clean_poc: Option<&str>,
) -> String {
    let mut md = String::new();
    match input.template {
        WriteupTemplateKind::SrcPentest => {
            let sev = if input.severity.trim().is_empty() {
                "高危"
            } else {
                input.severity.trim()
            };
            md.push_str(&format!(
                "# [{sev}] {} 存在 {}（{}）\n\n",
                input.target_asset, input.vuln_type, input.title
            ));
            md.push_str("## 1. 漏洞概要\n");
            md.push_str(&format!("- **影响资产 / 入口**：`{}`\n", input.target_asset));
            md.push_str(&format!("- **漏洞类型**：{}\n", input.vuln_type));
            md.push_str(&format!("- **前置条件**：{}\n", input.preconditions));
            md.push_str(&format!("- **实测影响**：{}\n\n", input.verified_impact));

            md.push_str("## 2. 漏洞成因分析\n");
            md.push_str(input.root_cause_analysis.trim());
            md.push_str("\n\n");

            md.push_str("## 3. 全流程复现步骤（浏览器 + 抓包代理 1:1 复现）\n");
            md.push_str("> **复现准备**：浏览器挂接抓包代理（Handler 内置 `:6521` / Burp Suite / Yakit），确保测试账号与目标环境满足上述前置条件。\n\n");

            if !input.browser_steps.is_empty() {
                md.push_str("### 步骤 1：在浏览器中定位业务入口并抓取正常请求\n");
                for (i, step) in input.browser_steps.iter().enumerate() {
                    md.push_str(&format!("{}. {}\n", i + 1, step.trim()));
                }
                if let Some(first_shot) = input.screenshots.first() {
                    md.push_str(&format!(
                        "- *参考截图*：`![{}]({})`\n",
                        first_shot.caption,
                        normalize_rel(&first_shot.rel_path)
                    ));
                }
                md.push('\n');
            }

            for (idx, ex) in input.raw_http_exchanges.iter().enumerate() {
                let req_clean = if input.redact_sensitive {
                    redact_http_and_pii(&ex.raw_request)
                } else {
                    ex.raw_request.clone()
                };
                let req_annotated =
                    annotate_modified_param(&req_clean, ex.modified_param_hint.as_deref());
                let resp_clean = if input.redact_sensitive {
                    redact_http_and_pii(&ex.raw_response)
                } else {
                    ex.raw_response.clone()
                };
                md.push_str(&format!(
                    "### 步骤 {}：在 Repeater 中重放并核验（{}）\n",
                    idx + 2,
                    ex.label
                ));
                if let Some(ref cid) = ex.capture_id {
                    md.push_str(&format!("*来源：Handler `:6521` 抓包时间线 `{cid}`*\n\n"));
                }
                md.push_str("```http\n");
                md.push_str(req_annotated.trim());
                md.push_str("\n```\n\n服务端返回关键响应（敏感字段已脱敏）：\n\n```http\n");
                md.push_str(resp_clean.trim());
                md.push_str("\n```\n\n");
            }

            for shot in input.screenshots.iter().skip(1) {
                md.push_str(&format!(
                    "- *复现结果截图*：`![{}]({})`\n",
                    shot.caption,
                    normalize_rel(&shot.rel_path)
                ));
            }
            if let Some(poc) = clean_poc {
                md.push_str(&format!(
                    "\n*(可选) 独立纯净 PoC：`{}`*\n",
                    normalize_rel(poc)
                ));
            }

            md.push_str("\n## 4. 修复建议\n");
            md.push_str(if input.remediation.trim().is_empty() {
                "在服务端对目标资源归属权与输入边界执行严格校验，并补充防回归单测。"
            } else {
                input.remediation.trim()
            });
            md.push_str("\n\n");
        }
        WriteupTemplateKind::CtfOfficial => {
            let cat = if input.category.trim().is_empty() {
                "Web"
            } else {
                input.category.trim()
            };
            md.push_str(&format!("# [{cat}] {} — Writeup\n\n", input.title));
            md.push_str("## 1. 题目信息与解题思路总览\n");
            md.push_str(&format!("- **分类 / 考点**：{cat} / {}\n", input.vuln_type));
            md.push_str(&format!("- **目标入口**：`{}`\n", input.target_asset));
            md.push_str(&format!("- **核心攻击链**：{}\n\n", input.verified_impact));

            md.push_str("## 2. 信息收集与突破口发现\n");
            md.push_str(input.root_cause_analysis.trim());
            md.push('\n');
            if let Some(ref pseudo) = input.pseudocode_snippet {
                if !pseudo.trim().is_empty() {
                    md.push_str("\n```c\n");
                    md.push_str(pseudo.trim());
                    md.push_str("\n```\n");
                }
            }
            md.push('\n');

            md.push_str("## 3. 漏洞利用与分步复现\n");
            for (i, step) in input.browser_steps.iter().enumerate() {
                md.push_str(&format!("{}. {}\n", i + 1, step.trim()));
            }
            for ex in &input.raw_http_exchanges {
                let req_clean = if input.redact_sensitive {
                    redact_http_and_pii(&ex.raw_request)
                } else {
                    ex.raw_request.clone()
                };
                let req_annotated =
                    annotate_modified_param(&req_clean, ex.modified_param_hint.as_deref());
                let resp_clean = if input.redact_sensitive {
                    redact_http_and_pii(&ex.raw_response)
                } else {
                    ex.raw_response.clone()
                };
                md.push_str(&format!("\n#### {}\n```http\n{}\n```\n\n```http\n{}\n```\n", ex.label, req_annotated.trim(), resp_clean.trim()));
            }
            if let Some(poc) = clean_poc {
                md.push_str(&format!("\n- **独立纯净利用脚本**：`{}`\n", normalize_rel(poc)));
            }
            for shot in &input.screenshots {
                md.push_str(&format!(
                    "- *关键节点截图*：`![{}]({})`\n",
                    shot.caption,
                    normalize_rel(&shot.rel_path)
                ));
            }
            md.push_str("\n## 4. 获取 Flag 与验证\n");
            if let Some(ref flag) = input.verified_flag {
                md.push_str(&format!("- **已核验 Flag**：`{}`\n", flag.trim()));
            }
            if !input.key_takeaways.is_empty() {
                md.push_str("- **关键复盘点**：\n");
                for tip in &input.key_takeaways {
                    md.push_str(&format!("  - {}\n", tip.trim()));
                }
            }
            md.push('\n');
        }
    }

    md.push_str("## 5. 证据与附件校验清单\n");
    md.push_str("| 文件 | 用途 | SHA-256 |\n| :--- | :--- | :--- |\n");
    for item in verified {
        md.push_str(&format!(
            "| `{}` | {} | `{}` |\n",
            item.rel_path, item.purpose, item.sha256
        ));
    }
    md
}

fn resolve_rel(workspace_root: &Path, rel: &str) -> PathBuf {
    let p = Path::new(rel);
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        workspace_root.join(p)
    }
}

fn normalize_rel(rel: &str) -> String {
    rel.replace('\\', "/").trim_start_matches("./").to_string()
}

/// Minimal pure-Rust ZIP writer (method 0 / STORE + standard IEEE CRC-32) so
/// `writeup_bundle.zip` works everywhere on Windows/Linux with zero extra crates.
fn write_store_zip(path: &Path, entries: &[(String, Vec<u8>)]) -> CoreResult<()> {
    let mut out: Vec<u8> = Vec::new();
    let mut central: Vec<u8> = Vec::new();

    for (name, data) in entries {
        let name_bytes = name.as_bytes();
        let crc = crc32_ieee(data);
        let size = data.len() as u32;
        let offset = out.len() as u32;

        // Local file header
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes()); // version needed
        out.extend_from_slice(&0u16.to_le_bytes()); // flags
        out.extend_from_slice(&0u16.to_le_bytes()); // method: STORE
        out.extend_from_slice(&0u16.to_le_bytes()); // mod time
        out.extend_from_slice(&0u16.to_le_bytes()); // mod date
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra len
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(data);

        // Central directory header
        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes()); // version made by
        central.extend_from_slice(&20u16.to_le_bytes()); // version needed
        central.extend_from_slice(&0u16.to_le_bytes()); // flags
        central.extend_from_slice(&0u16.to_le_bytes()); // method
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes()); // extra
        central.extend_from_slice(&0u16.to_le_bytes()); // comment
        central.extend_from_slice(&0u16.to_le_bytes()); // disk start
        central.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
        central.extend_from_slice(&0u32.to_le_bytes()); // external attrs
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name_bytes);
    }

    let central_offset = out.len() as u32;
    let central_size = central.len() as u32;
    out.extend_from_slice(&central);

    // End of central directory record
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&central_size.to_le_bytes());
    out.extend_from_slice(&central_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());

    fs::write(path, out).map_err(|source| CoreError::Io {
        path: path.to_path_buf(),
        source,
    })
}

fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}
