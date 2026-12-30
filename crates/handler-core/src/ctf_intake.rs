//! CTF topic intake, deterministic multi-signal classification, non-empty title enforcement,
//! content-addressed SHA-256 attachment deduplication, and NTFS ADS / symlink / traversal filtering
//! (`design-v0-9-0.md` M8 & T95).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Component, Path, PathBuf};

use chrono::Utc;
use serde::{Deserialize, Serialize};

use crate::error::{CoreError, CoreResult};
use crate::title::is_placeholder_title;
use crate::trust::sha256_hex;
use crate::workspace::{is_ntfs_ads_name, normalize_ctf_category, strip_ntfs_ads_suffix};

/// Probe metadata for an attachment used during CTF challenge classification.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AttachmentProbe {
    pub file_name: String,
    #[serde(default)]
    pub head_bytes: Vec<u8>,
    #[serde(default)]
    pub text_preview: Option<String>,
}

/// Deterministic classification result with traceable evidence and manual override preservation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CtfClassificationResult {
    /// One of `web`, `pwn`, `reverse`, `crypto`, `misc`, `ai`, `other`.
    pub category: String,
    pub confidence: f32,
    pub evidence: Vec<String>,
    pub manual_override: bool,
}

/// Guarantees a non-empty, non-placeholder CTF challenge title.
pub fn ensure_non_empty_ctf_title(
    raw_title: Option<&str>,
    topic_id: &str,
    attachment_names: &[String],
) -> String {
    if let Some(raw) = raw_title {
        let stripped = strip_ntfs_ads_suffix(raw).trim();
        if !stripped.is_empty() && !is_placeholder_title(Some(stripped)) {
            return stripped.chars().take(80).collect();
        }
    }
    for name in attachment_names {
        let clean = strip_ntfs_ads_suffix(name);
        let stem = Path::new(clean)
            .file_stem()
            .and_then(|s| s.to_str())
            .map(str::trim)
            .unwrap_or("");
        if !stem.is_empty() && !is_placeholder_title(Some(stem)) {
            return format!("Challenge {stem}").chars().take(80).collect();
        }
    }
    let clean_id = topic_id.trim();
    if clean_id.is_empty() {
        "Untitled-Challenge".to_string()
    } else {
        format!("Challenge-{clean_id}")
    }
}

/// Classifies a CTF challenge by combining title, description, file names, and file magic bytes.
/// If `manual_override` is supplied and non-empty, it always takes precedence and is recorded.
pub fn classify_ctf_challenge(
    title: &str,
    description: &str,
    attachments: &[AttachmentProbe],
    manual_override: Option<&str>,
) -> CtfClassificationResult {
    if let Some(ov) = manual_override.map(str::trim).filter(|s| !s.is_empty()) {
        let cat = normalize_ctf_category(ov).to_string();
        return CtfClassificationResult {
            category: cat.clone(),
            confidence: 1.0,
            evidence: vec![format!("manual_override:{ov}->{cat}")],
            manual_override: true,
        };
    }

    let mut scores: BTreeMap<&'static str, f32> = BTreeMap::from([
        ("web", 0.0),
        ("pwn", 0.0),
        ("reverse", 0.0),
        ("crypto", 0.0),
        ("misc", 0.0),
        ("ai", 0.0),
        ("other", 0.0),
    ]);
    let mut evidence: Vec<String> = Vec::new();
    let title_low = title.to_ascii_lowercase();
    let desc_low = description.to_ascii_lowercase();
    let combined = format!("{title_low}\n{desc_low}");

    let mut bump = |cat: &'static str, weight: f32, reason: String| {
        if let Some(slot) = scores.get_mut(cat) {
            *slot += weight;
        }
        evidence.push(format!("{cat}+={weight:.1}:{reason}"));
    };

    // 1. Title / description explicit category and domain signals
    let rules: &[(&str, f32, &[&str])] = &[
        (
            "ai",
            4.5,
            &[
                "prompt injection", "jailbreak", "llm", "system prompt", "ai security",
                "guardrail", "rag", "model weights", "onnx", "safetensors", "gguf", "agent",
                "modelgate", "ai01", "ai02", "ai03", "ai04", "pytorch", "keras", "pickle",
                "adversarial", "backdoor",
            ],
        ),
        (
            "pwn",
            4.0,
            &[
                "pwn", "rop", "heap", "uaf", "buffer overflow", "format string", "libc",
                "ret2", "seccomp", "shellcode", "nc ", "pwntools", "canary", "got", "plt",
            ],
        ),
        (
            "reverse",
            4.0,
            &[
                "reverse", "rev", "crackme", "keygen", "decompile", "ida", "ghidra", "unpack",
                "obfuscat", "vm ", "wasm", "apk", "firmware", "逆向", "脱壳", "keeper",
            ],
        ),
        (
            "crypto",
            4.0,
            &[
                "crypto", "rsa", "aes", "ecdsa", "elliptic", "lattice", "lll", "prng", "lcg",
                "xor", "cipher", "diffie", "elgamal", "modulo", "prime", "密码", "椭圆曲线",
                "kyber", "ml-kem", "dilithium", "arx", "zuc", "chacha", "salsa", "sm4",
                "coppersmith", "ecc", "carryover",
            ],
        ),
        (
            "web",
            4.0,
            &[
                "web", "sqli", "sql injection", "xss", "ssrf", "ssti", "csrf", "php", "flask",
                "django", "fastapi", "express", "nginx", "jwt", "graphql", "http://", "https://",
                "cookie", "deserializ", "rce", "upload", "web_", "-web", "phantomclass",
                "servlet", "spring", "shiro", "tomcat", "snaplink", "yiyu",
            ],
        ),
        (
            "misc",
            3.5,
            &[
                "misc", "stego", "lsb", "pcap", "wireshark", "traffic", "osint", "qr", "audio",
                "wav", "spectrogram", "forensic", "memory dump", "volatility", "隐写", "流量", "取证",
            ],
        ),
    ];

    for &(cat, weight, kws) in rules {
        for &kw in kws {
            if title_low.contains(kw) {
                bump(cat, weight + 1.5, format!("title:{kw}"));
            } else if desc_low.contains(kw) {
                bump(cat, weight, format!("desc:{kw}"));
            }
        }
    }

    // 2. Attachment file extensions, magic bytes, and preview inspection
    let mut has_elf = false;
    let mut has_libc = false;
    for att in attachments {
        let name_low = strip_ntfs_ads_suffix(&att.file_name).to_ascii_lowercase();
        let bytes = &att.head_bytes;

        if bytes.starts_with(b"\x7fELF") {
            has_elf = true;
            bump("reverse", 2.5, format!("magic:ELF({})", att.file_name));
            bump("pwn", 2.5, format!("magic:ELF({})", att.file_name));
        } else if bytes.starts_with(b"MZ") {
            bump("reverse", 3.5, format!("magic:PE/MZ({})", att.file_name));
        } else if bytes.starts_with(b"\x00asm") {
            bump("reverse", 4.0, format!("magic:WASM({})", att.file_name));
        } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n")
            || bytes.starts_with(b"\xff\xd8\xff")
            || bytes.starts_with(b"RIFF")
        {
            bump("misc", 3.5, format!("magic:media({})", att.file_name));
        } else if bytes.starts_with(b"\xd4\xc3\xb2\xa1")
            || bytes.starts_with(b"\xa1\xb2\xc3\xd4")
            || bytes.starts_with(b"\x0a\x0d\x0d\x0a")
        {
            bump("misc", 4.5, format!("magic:pcap({})", att.file_name));
        } else if bytes.starts_with(b"GGUF") {
            bump("ai", 5.0, format!("magic:GGUF({})", att.file_name));
        }

        if name_low.contains("libc") || name_low.ends_with(".so") || name_low.contains("ld-linux") {
            has_libc = true;
            bump("pwn", 5.0, format!("file:libc({})", att.file_name));
        } else if name_low.ends_with(".pcap") || name_low.ends_with(".pcapng") || name_low.ends_with(".png") || name_low.ends_with(".jpg") || name_low.ends_with(".wav") {
            bump("misc", 3.0, format!("ext:{}", att.file_name));
        } else if name_low.ends_with(".php") || name_low.ends_with(".html") || name_low.ends_with(".js") || name_low == "dockerfile" || name_low == "docker-compose.yml" {
            bump("web", 2.5, format!("ext:{}", att.file_name));
        } else if name_low.ends_with(".apk") || name_low.ends_with(".exe") || name_low.ends_with(".dll") || name_low.ends_with(".pyc") {
            bump("reverse", 4.0, format!("ext:{}", att.file_name));
        } else if name_low.ends_with(".sage") || name_low.contains("cipher") || name_low.contains("encrypt") || name_low.contains("rsa") {
            bump("crypto", 4.0, format!("name:{}", att.file_name));
        } else if name_low.ends_with(".onnx") || name_low.ends_with(".safetensors") || name_low.ends_with(".pt") || name_low.ends_with(".gguf") {
            bump("ai", 5.0, format!("ext:{}", att.file_name));
        }

        if let Some(preview) = &att.text_preview {
            let p_low = preview.to_ascii_lowercase();
            if p_low.contains("crypto.util.number")
                || p_low.contains("gmpy2")
                || p_low.contains("getprime(")
                || p_low.contains("aes.new(")
            {
                bump("crypto", 5.0, format!("preview:crypto_lib({})", att.file_name));
            }
            if p_low.contains("from flask import")
                || p_low.contains("fastapi(")
                || p_low.contains("<?php")
                || p_low.contains("express()")
            {
                bump("web", 5.0, format!("preview:web_framework({})", att.file_name));
            }
            if p_low.contains("openai")
                || p_low.contains("system_prompt")
                || p_low.contains("langchain")
                || p_low.contains("transformers")
            {
                bump("ai", 4.5, format!("preview:ai_stack({})", att.file_name));
            }
        }
    }

    if has_elf && has_libc {
        bump("pwn", 3.5, "combo:elf+libc".to_string());
    } else if has_elf && combined.contains("nc ") {
        bump("pwn", 3.0, "combo:elf+nc".to_string());
    }

    let mut ranked: Vec<(&'static str, f32)> = scores.into_iter().collect();
    ranked.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    let (best_cat, best_score) = ranked[0];
    let second_score = ranked.get(1).map(|x| x.1).unwrap_or(0.0);

    if best_score <= 0.0 {
        return CtfClassificationResult {
            category: "other".to_string(),
            confidence: 0.2,
            evidence: vec!["fallback:no_strong_signal".to_string()],
            manual_override: false,
        };
    }

    let margin = (best_score - second_score).max(0.0);
    let confidence = ((best_score / (best_score + second_score + 2.0)) + (margin / 12.0)).clamp(0.35, 0.99);

    CtfClassificationResult {
        category: best_cat.to_string(),
        confidence,
        evidence,
        manual_override: false,
    }
}

/// Content-addressed attachment record stored in `.handler/attachments_manifest.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachmentManifestEntry {
    pub sha256: String,
    pub byte_len: u64,
    pub canonical_rel_path: String,
    pub aliases: Vec<String>,
    pub topic_refs: Vec<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachmentIngestResult {
    pub sha256: String,
    pub byte_len: u64,
    pub deduplicated: bool,
    pub canonical_path: PathBuf,
    pub topic_ref_path: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachmentIntegrityReport {
    pub total_blobs: usize,
    pub verified_ok: usize,
    pub missing_blobs: Vec<String>,
    pub corrupted_blobs: Vec<String>,
}

/// Deduplicated, content-addressed attachment registry enforcing NTFS ADS, symlink, and traversal rejection.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AttachmentDedupRegistry {
    pub version: String,
    pub blobs: BTreeMap<String, AttachmentManifestEntry>,
}

impl AttachmentDedupRegistry {
    pub fn manifest_path(workspace_root: &Path) -> PathBuf {
        workspace_root.join(".handler").join("attachments_manifest.json")
    }

    pub fn blobs_dir(workspace_root: &Path) -> PathBuf {
        workspace_root.join(".handler").join("attachments_blobs")
    }

    pub fn load_or_default(workspace_root: &Path) -> Self {
        let p = Self::manifest_path(workspace_root);
        fs::read_to_string(&p)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_else(|| Self {
                version: "v0.9.0".to_string(),
                blobs: BTreeMap::new(),
            })
    }

    pub fn save(&self, workspace_root: &Path) -> CoreResult<()> {
        let path = Self::manifest_path(workspace_root);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|source| CoreError::Io {
                path: parent.to_path_buf(),
                source,
            })?;
        }
        let body = serde_json::to_string_pretty(self)
            .map_err(|e| CoreError::InvalidConfig(format!("serialize attachment manifest: {e}")))?;
        crate::paths::atomic_write_file(&path, body.as_bytes())
    }

    /// Validates that `declared_name` is safe: no NTFS ADS suffix, no path traversal, no empty component.
    pub fn validate_attachment_name(declared_name: &str) -> CoreResult<String> {
        let trimmed = declared_name.trim();
        if trimmed.is_empty() {
            return Err(CoreError::InvalidConfig("attachment name must not be empty".into()));
        }
        if is_ntfs_ads_name(trimmed) {
            return Err(CoreError::InvalidConfig(format!(
                "blocked NTFS ADS attachment name: {trimmed}"
            )));
        }
        let p = Path::new(trimmed);
        for comp in p.components() {
            match comp {
                Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                    return Err(CoreError::InvalidConfig(format!(
                        "blocked path traversal in attachment name: {trimmed}"
                    )));
                }
                Component::Normal(_) | Component::CurDir => {}
            }
        }
        let base = p
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| CoreError::InvalidConfig(format!("invalid attachment filename: {trimmed}")))?;
        if base.is_empty() || base == "." || base == ".." {
            return Err(CoreError::InvalidConfig(format!("invalid attachment basename: {trimmed}")));
        }
        Ok(base.to_string())
    }

    /// Ingests an attachment for `topic_id`:
    /// - Rejects NTFS ADS names, symlinks/junctions, and path traversal.
    /// - Deduplicates identical content via SHA-256 into `.handler/attachments_blobs/<sha256>`.
    /// - Writes a lightweight reference manifest in `<topic_attachments_dir>/<name>.ref.json` instead of copying payload bytes.
    pub fn ingest_attachment(
        &mut self,
        workspace_root: &Path,
        topic_id: &str,
        topic_attachments_dir: &Path,
        source_path: &Path,
        declared_name: &str,
    ) -> CoreResult<AttachmentIngestResult> {
        let safe_name = Self::validate_attachment_name(declared_name)?;
        if let Some(src_name) = source_path.file_name().and_then(|n| n.to_str()) {
            if is_ntfs_ads_name(src_name) {
                return Err(CoreError::InvalidConfig(format!(
                    "blocked NTFS ADS source file: {}",
                    source_path.display()
                )));
            }
        }
        let meta = fs::symlink_metadata(source_path).map_err(|source| CoreError::Io {
            path: source_path.to_path_buf(),
            source,
        })?;
        if meta.file_type().is_symlink() {
            return Err(CoreError::InvalidConfig(format!(
                "blocked symlink attachment source: {}",
                source_path.display()
            )));
        }
        if !meta.is_file() {
            return Err(CoreError::InvalidConfig(format!(
                "attachment source is not a regular file: {}",
                source_path.display()
            )));
        }

        let bytes = fs::read(source_path).map_err(|source| CoreError::Io {
            path: source_path.to_path_buf(),
            source,
        })?;
        let digest = sha256_hex(&bytes);
        let byte_len = bytes.len() as u64;

        let blobs_dir = Self::blobs_dir(workspace_root);
        fs::create_dir_all(&blobs_dir).map_err(|source| CoreError::Io {
            path: blobs_dir.clone(),
            source,
        })?;
        let canonical_path = blobs_dir.join(&digest);
        let canonical_rel = format!(".handler/attachments_blobs/{digest}");
        let deduplicated = self.blobs.contains_key(&digest) && canonical_path.is_file();

        if !canonical_path.is_file() {
            crate::paths::atomic_write_file(&canonical_path, &bytes)?;
        }

        let entry = self
            .blobs
            .entry(digest.clone())
            .or_insert_with(|| AttachmentManifestEntry {
                sha256: digest.clone(),
                byte_len,
                canonical_rel_path: canonical_rel.clone(),
                aliases: Vec::new(),
                topic_refs: Vec::new(),
                created_at: Utc::now().to_rfc3339(),
            });
        if !entry.aliases.contains(&safe_name) {
            entry.aliases.push(safe_name.clone());
        }
        if !entry.topic_refs.contains(&topic_id.to_string()) {
            entry.topic_refs.push(topic_id.to_string());
        }
        self.save(workspace_root)?;

        fs::create_dir_all(topic_attachments_dir).map_err(|source| CoreError::Io {
            path: topic_attachments_dir.to_path_buf(),
            source,
        })?;
        let ref_path = topic_attachments_dir.join(format!("{safe_name}.ref.json"));
        let ref_body = serde_json::json!({
            "name": safe_name,
            "topic_id": topic_id,
            "sha256": digest,
            "byte_len": byte_len,
            "canonical_rel_path": canonical_rel,
            "deduplicated": deduplicated,
        });
        crate::paths::atomic_write_file(
            &ref_path,
            serde_json::to_string_pretty(&ref_body)
                .unwrap_or_default()
                .as_bytes(),
        )?;

        Ok(AttachmentIngestResult {
            sha256: digest,
            byte_len,
            deduplicated,
            canonical_path,
            topic_ref_path: ref_path,
        })
    }

    /// Verifies SHA-256 integrity of every recorded canonical attachment blob.
    pub fn verify_integrity(&self, workspace_root: &Path) -> AttachmentIntegrityReport {
        let mut verified_ok = 0usize;
        let mut missing_blobs = Vec::new();
        let mut corrupted_blobs = Vec::new();

        for (digest, entry) in &self.blobs {
            let p = workspace_root.join(&entry.canonical_rel_path);
            if !p.is_file() {
                missing_blobs.push(digest.clone());
                continue;
            }
            match fs::read(&p) {
                Ok(data) if sha256_hex(&data) == *digest && data.len() as u64 == entry.byte_len => {
                    verified_ok += 1;
                }
                _ => corrupted_blobs.push(digest.clone()),
            }
        }

        AttachmentIntegrityReport {
            total_blobs: self.blobs.len(),
            verified_ok,
            missing_blobs,
            corrupted_blobs,
        }
    }
}
