use std::collections::HashMap;

use async_trait::async_trait;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD};
use base64::Engine;
use regex::Regex;
use serde_json::{json, Value};

use crate::builtin::{text_err, text_ok, BuiltinMcpServer};
use crate::error::McpResult;
use crate::kb_server::sha256_hex;
use crate::protocol::{McpCallResult, McpToolInfo};

/// Native zero-dependency Rust CyberChef MCP server prioritized for data decoding,
/// encoding pipelines, JWT inspection, and hash/checksum analysis.
#[derive(Debug, Default)]
pub struct CyberChefMcpServer;

impl CyberChefMcpServer {
    pub fn new() -> Self {
        Self
    }
}

#[async_trait]
impl BuiltinMcpServer for CyberChefMcpServer {
    fn name(&self) -> &str {
        "cyberchef"
    }

    fn list_tools(&self) -> Vec<McpToolInfo> {
        vec![
            McpToolInfo {
                name: "cyberchef_magic".to_string(),
                description: "Automatic multi-layer decoder (CyberChef Magic). Recursively detects and decodes Base64/Base64URL, Base32, Hex, URL encoding, HTML entities, Unicode escapes, Binary, CharCode, JWT segments, and ROT13. ALWAYS prefer this first for unknown encoded strings.".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "input": { "type": "string", "description": "Encoded or obfuscated text to inspect and auto-decode." },
                        "max_depth": { "type": "integer", "description": "Maximum recursive decode layers (1-6, default 4)." }
                    },
                    "required": ["input"]
                }),
            },
            McpToolInfo {
                name: "cyberchef_bake".to_string(),
                description: "Execute a sequential CyberChef-style recipe of encoding/decoding/text/hash operations on input data.".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "input": { "type": "string", "description": "Input string to process." },
                        "recipe": {
                            "type": "array",
                            "description": "Ordered operations, e.g. [{\"op\": \"url_decode\"}, {\"op\": \"from_base64\"}, {\"op\": \"xor\", \"key\": \"42\"}]. Supported ops: from_base64, to_base64, from_base64url, to_base64url, from_base32, to_base32, from_hex, to_hex, url_decode, url_encode, html_decode, unicode_unescape, rot13, caesar, xor, reverse, from_binary, from_charcode, from_morse, atbash, md5, sha1, sha256, extract_strings, entropy.",
                            "items": {
                                "type": "object",
                                "properties": {
                                    "op": { "type": "string" },
                                    "key": { "type": "string" },
                                    "shift": { "type": "integer" }
                                },
                                "required": ["op"]
                            }
                        }
                    },
                    "required": ["input", "recipe"]
                }),
            },
            McpToolInfo {
                name: "cyberchef_jwt_inspect".to_string(),
                description: "Decode a JWT token into structured JSON header, payload, signature length, and algorithm metadata without network calls.".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "token": { "type": "string", "description": "JWT string (header.payload.signature)." }
                    },
                    "required": ["token"]
                }),
            },
            McpToolInfo {
                name: "cyberchef_hash_analyze".to_string(),
                description: "Identify likely hash format by length/charset and compute MD5, SHA-1, SHA-256 digests for input strings or keyed combinations.".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "input": { "type": "string", "description": "Hash string to identify OR plaintext to digest." },
                        "key": { "type": "string", "description": "Optional secondary key/salt to also compute key+input and input+key combinations." }
                    },
                    "required": ["input"]
                }),
            },
        ]
    }

    async fn call_tool(&self, tool_name: &str, arguments: Value) -> McpResult<McpCallResult> {
        let out = match tool_name {
            "cyberchef_magic" => handle_magic(&arguments),
            "cyberchef_bake" => handle_bake(&arguments),
            "cyberchef_jwt_inspect" => handle_jwt_inspect(&arguments),
            "cyberchef_hash_analyze" => handle_hash_analyze(&arguments),
            other => text_err(format!("Unknown cyberchef MCP tool: {other}")),
        };
        Ok(out)
    }
}

fn handle_magic(args: &Value) -> McpCallResult {
    let raw = args.get("input").and_then(Value::as_str).unwrap_or("").trim();
    if raw.is_empty() {
        return text_err("input is required");
    }
    let max_depth = args
        .get("max_depth")
        .and_then(Value::as_u64)
        .unwrap_or(4)
        .clamp(1, 6) as usize;

    let mut current = raw.to_string();
    let mut trace: Vec<Value> = Vec::new();

    for _ in 0..max_depth {
        if let Some((op, decoded)) = detect_single_layer(&current) {
            if decoded == current || decoded.is_empty() {
                break;
            }
            trace.push(json!({
                "operation": op,
                "output_preview": truncate_str(&decoded, 800),
                "entropy": round2(shannon_entropy(decoded.as_bytes())),
            }));
            current = decoded;
        } else {
            break;
        }
    }

    // Also inspect ROT13 candidate if ASCII letters present
    let rot13_preview = if raw.bytes().any(|b| b.is_ascii_alphabetic()) {
        Some(truncate_str(&apply_rot13(&current), 300))
    } else {
        None
    };

    text_ok(json!({
        "mcp_server": "cyberchef",
        "original_len": raw.len(),
        "original_entropy": round2(shannon_entropy(raw.as_bytes())),
        "layers_decoded": trace.len(),
        "recipe_trace": trace,
        "final_output": truncate_str(&current, 4096),
        "rot13_candidate": rot13_preview,
    }))
}

fn detect_single_layer(input: &str) -> Option<(&'static str, String)> {
    let trimmed = input.trim();
    if trimmed.len() < 4 {
        return None;
    }

    // 1. JWT 3-part token
    let dot_parts: Vec<&str> = trimmed.split('.').collect();
    if dot_parts.len() == 3
        && dot_parts[0].starts_with("eyJ")
        && dot_parts[1].len() >= 4
    {
        if let (Ok(h), Ok(p)) = (decode_b64_any(dot_parts[0]), decode_b64_any(dot_parts[1])) {
            let hs = String::from_utf8_lossy(&h);
            let ps = String::from_utf8_lossy(&p);
            if hs.trim_start().starts_with('{') && ps.trim_start().starts_with('{') {
                return Some((
                    "jwt_decode",
                    format!("header={}\npayload={}\nsig_b64={}", hs, ps, dot_parts[2]),
                ));
            }
        }
    }

    // 2. URL encoding (%xx)
    if trimmed.contains('%') && Regex::new(r"%[0-9A-Fa-f]{2}").ok().is_some_and(|r| r.is_match(trimmed)) {
        let dec = url_decode_str(trimmed);
        if dec != trimmed && is_mostly_printable(dec.as_bytes()) {
            return Some(("url_decode", dec));
        }
    }

    // 3. Unicode escapes (\uXXXX)
    if trimmed.contains("\\u") || trimmed.contains("\\x") {
        let dec = unicode_unescape_str(trimmed);
        if dec != trimmed {
            return Some(("unicode_unescape", dec));
        }
    }

    // 4. HTML entities
    if trimmed.contains('&') && (trimmed.contains("&#") || trimmed.contains("&lt;") || trimmed.contains("&quot;") || trimmed.contains("&amp;")) {
        let dec = html_decode_str(trimmed);
        if dec != trimmed {
            return Some(("html_decode", dec));
        }
    }

    // 5. Pure binary groups (01001000 ...)
    if trimmed.len() >= 8 && trimmed.chars().all(|c| c == '0' || c == '1' || c.is_whitespace()) {
        if let Some(dec) = decode_binary_str(trimmed) {
            if is_mostly_printable(dec.as_bytes()) {
                return Some(("from_binary", dec));
            }
        }
    }

    // 6. Pure hex string
    let hex_compact: String = trimmed.chars().filter(|c| !c.is_whitespace() && *c != ':').collect();
    let hex_clean = hex_compact.strip_prefix("0x").unwrap_or(&hex_compact);
    if hex_clean.len() >= 8
        && hex_clean.len() % 2 == 0
        && hex_clean.bytes().all(|b| b.is_ascii_hexdigit())
    {
        if let Ok(bytes) = decode_hex(hex_clean) {
            if is_mostly_printable(&bytes) {
                return Some(("from_hex", String::from_utf8_lossy(&bytes).to_string()));
            }
        }
    }

    // 7. Base64 / Base64URL
    let b64_compact: String = trimmed.chars().filter(|c| !c.is_whitespace()).collect();
    if b64_compact.len() >= 8
        && b64_compact
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'=' | b'-' | b'_'))
    {
        if let Ok(bytes) = decode_b64_any(&b64_compact) {
            if bytes.len() >= 3 && is_mostly_printable(&bytes) {
                return Some(("from_base64", String::from_utf8_lossy(&bytes).to_string()));
            }
        }
    }

    // 8. Base32
    let b32_compact: String = trimmed.chars().filter(|c| !c.is_whitespace()).collect();
    if b32_compact.len() >= 8
        && b32_compact
            .bytes()
            .all(|b| matches!(b, b'A'..=b'Z' | b'2'..=b'7' | b'='))
    {
        if let Ok(bytes) = decode_base32(&b32_compact) {
            if bytes.len() >= 3 && is_mostly_printable(&bytes) {
                return Some(("from_base32", String::from_utf8_lossy(&bytes).to_string()));
            }
        }
    }

    None
}

fn handle_bake(args: &Value) -> McpCallResult {
    let Some(input) = args.get("input").and_then(Value::as_str) else {
        return text_err("input is required");
    };
    let Some(recipe) = args.get("recipe").and_then(Value::as_array) else {
        return text_err("recipe array is required");
    };

    let mut data = input.as_bytes().to_vec();
    let mut step_log: Vec<Value> = Vec::new();

    for step in recipe {
        let op = step
            .get("op")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase()
            .replace(['-', ' '], "_");
        let text = String::from_utf8_lossy(&data).to_string();

        let res: Result<Vec<u8>, String> = match op.as_str() {
            "from_base64" | "base64_decode" => decode_b64_any(text.trim()),
            "to_base64" | "base64_encode" => Ok(STANDARD.encode(&data).into_bytes()),
            "from_base64url" | "base64url_decode" => URL_SAFE_NO_PAD
                .decode(text.trim().trim_end_matches('='))
                .map_err(|e| format!("base64url decode error: {e}")),
            "to_base64url" | "base64url_encode" => Ok(URL_SAFE_NO_PAD.encode(&data).into_bytes()),
            "from_base32" | "base32_decode" => decode_base32(text.trim()),
            "to_base32" | "base32_encode" => Ok(encode_base32(&data).into_bytes()),
            "from_hex" | "hex_decode" => {
                let clean: String = text
                    .trim()
                    .strip_prefix("0x")
                    .unwrap_or(text.trim())
                    .chars()
                    .filter(|c| !c.is_whitespace() && *c != ':')
                    .collect();
                decode_hex(&clean)
            }
            "to_hex" | "hex_encode" => Ok(encode_hex(&data).into_bytes()),
            "url_decode" => Ok(url_decode_str(&text).into_bytes()),
            "url_encode" => Ok(url_encode_bytes(&data).into_bytes()),
            "html_decode" => Ok(html_decode_str(&text).into_bytes()),
            "unicode_unescape" => Ok(unicode_unescape_str(&text).into_bytes()),
            "rot13" => Ok(apply_rot13(&text).into_bytes()),
            "caesar" => {
                let shift = step.get("shift").and_then(Value::as_i64).unwrap_or(13) as i32;
                Ok(apply_caesar(&text, shift).into_bytes())
            }
            "atbash" => Ok(apply_atbash(&text).into_bytes()),
            "reverse" => {
                let rev: String = text.chars().rev().collect();
                Ok(rev.into_bytes())
            }
            "xor" => {
                let key_str = step.get("key").and_then(Value::as_str).unwrap_or("");
                if key_str.is_empty() {
                    Err("xor requires non-empty `key` (hex or utf8)".to_string())
                } else {
                    let key_bytes = if let Some(hx) = key_str.strip_prefix("0x") {
                        decode_hex(hx).unwrap_or_else(|_| key_str.as_bytes().to_vec())
                    } else {
                        key_str.as_bytes().to_vec()
                    };
                    Ok(data
                        .iter()
                        .enumerate()
                        .map(|(i, b)| b ^ key_bytes[i % key_bytes.len()])
                        .collect())
                }
            }
            "from_binary" => decode_binary_str(&text)
                .map(String::into_bytes)
                .ok_or_else(|| "invalid binary input".to_string()),
            "from_charcode" => decode_charcode_str(&text),
            "from_morse" => Ok(decode_morse(&text).into_bytes()),
            "md5" => Ok(md5_hex(&data).into_bytes()),
            "sha1" => Ok(sha1_hex(&data).into_bytes()),
            "sha256" => Ok(sha256_hex(&data).into_bytes()),
            "extract_strings" => {
                let extracted = extract_printable_strings(&data, 4);
                Ok(extracted.join("\n").into_bytes())
            }
            "entropy" => {
                let e = round2(shannon_entropy(&data));
                Ok(format!("entropy={e} bits/byte (len={})", data.len()).into_bytes())
            }
            other => Err(format!("unsupported CyberChef op `{other}`")),
        };

        match res {
            Ok(next) => {
                let preview = truncate_str(&String::from_utf8_lossy(&next), 320);
                step_log.push(json!({
                    "op": op,
                    "ok": true,
                    "bytes": next.len(),
                    "preview": preview,
                }));
                data = next;
            }
            Err(err) => {
                return text_err(format!("CyberChef bake failed at `{op}`: {err}"));
            }
        }
    }

    let utf8_out = String::from_utf8_lossy(&data).to_string();
    text_ok(json!({
        "mcp_server": "cyberchef",
        "steps": step_log,
        "output_len": data.len(),
        "output": truncate_str(&utf8_out, 8192),
        "output_hex_head": encode_hex(&data[..data.len().min(64)]),
    }))
}

fn handle_jwt_inspect(args: &Value) -> McpCallResult {
    let token = args
        .get("token")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .strip_prefix("Bearer ")
        .unwrap_or(args.get("token").and_then(Value::as_str).unwrap_or("").trim());
    let parts: Vec<&str> = token.split('.').collect();
    if parts.len() < 2 {
        return text_err("Invalid JWT: expected header.payload[.signature]");
    }
    let header_bytes = match decode_b64_any(parts[0]) {
        Ok(b) => b,
        Err(e) => return text_err(format!("JWT header decode failed: {e}")),
    };
    let payload_bytes = match decode_b64_any(parts[1]) {
        Ok(b) => b,
        Err(e) => return text_err(format!("JWT payload decode failed: {e}")),
    };
    let header_json: Value = serde_json::from_slice(&header_bytes)
        .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&header_bytes).to_string()));
    let payload_json: Value = serde_json::from_slice(&payload_bytes)
        .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&payload_bytes).to_string()));
    let sig = parts.get(2).copied().unwrap_or("");
    let sig_len = decode_b64_any(sig).map(|b| b.len()).unwrap_or(0);

    text_ok(json!({
        "mcp_server": "cyberchef",
        "header": header_json,
        "payload": payload_json,
        "signature_b64": sig,
        "signature_bytes": sig_len,
        "alg": header_json.get("alg").and_then(Value::as_str).unwrap_or("unknown"),
        "kid": header_json.get("kid"),
    }))
}

fn handle_hash_analyze(args: &Value) -> McpCallResult {
    let input = args.get("input").and_then(Value::as_str).unwrap_or("");
    let key = args.get("key").and_then(Value::as_str).unwrap_or("");
    let trimmed = input.trim();
    let is_hex = !trimmed.is_empty() && trimmed.bytes().all(|b| b.is_ascii_hexdigit());
    let guessed_types: Vec<&str> = if is_hex {
        match trimmed.len() {
            32 => vec!["MD5", "NTLM", "MD4"],
            40 => vec!["SHA-1", "RIPEMD-160"],
            56 => vec!["SHA-224"],
            64 => vec!["SHA-256", "BLAKE2s-256"],
            96 => vec!["SHA-384"],
            128 => vec!["SHA-512", "Whirlpool"],
            _ => vec!["Hex-encoded data"],
        }
    } else if trimmed.starts_with("$2a$") || trimmed.starts_with("$2b$") || trimmed.starts_with("$2y$") {
        vec!["bcrypt"]
    } else if trimmed.starts_with("$argon2") {
        vec!["Argon2"]
    } else {
        vec!["Plaintext / non-hex"]
    };

    let mut digests = json!({
        "md5": md5_hex(input.as_bytes()),
        "sha1": sha1_hex(input.as_bytes()),
        "sha256": sha256_hex(input.as_bytes()),
    });

    if !key.is_empty() {
        let kf = format!("{key}{input}");
        let fk = format!("{input}{key}");
        let kfk = format!("{key}{input}{key}");
        digests["keyed_variants"] = json!({
            "md5(key+input)": md5_hex(kf.as_bytes()),
            "md5(input+key)": md5_hex(fk.as_bytes()),
            "md5(key+input+key)": md5_hex(kfk.as_bytes()),
            "sha1(key+input)": sha1_hex(kf.as_bytes()),
            "sha256(key+input)": sha256_hex(kf.as_bytes()),
            "sha256(input+key)": sha256_hex(fk.as_bytes()),
        });
    }

    text_ok(json!({
        "mcp_server": "cyberchef",
        "length": trimmed.len(),
        "is_hex": is_hex,
        "possible_hash_types": guessed_types,
        "digests": digests,
    }))
}

// --- Pure Rust Helper Implementations ---

fn decode_b64_any(s: &str) -> Result<Vec<u8>, String> {
    let clean: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    STANDARD
        .decode(&clean)
        .or_else(|_| STANDARD_NO_PAD.decode(clean.trim_end_matches('=')))
        .or_else(|_| URL_SAFE.decode(&clean))
        .or_else(|_| URL_SAFE_NO_PAD.decode(clean.trim_end_matches('=')))
        .map_err(|e| format!("base64 decode error: {e}"))
}

fn decode_hex(s: &str) -> Result<Vec<u8>, String> {
    if s.len() % 2 != 0 {
        return Err("hex string must have even length".to_string());
    }
    let mut out = Vec::with_capacity(s.len() / 2);
    let bytes = s.as_bytes();
    for i in (0..bytes.len()).step_by(2) {
        let chunk = std::str::from_utf8(&bytes[i..i + 2]).map_err(|e| e.to_string())?;
        let val = u8::from_str_radix(chunk, 16).map_err(|e| format!("invalid hex byte `{chunk}`: {e}"))?;
        out.push(val);
    }
    Ok(out)
}

fn encode_hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut s, "{b:02x}");
    }
    s
}

fn decode_base32(s: &str) -> Result<Vec<u8>, String> {
    let mut buf: u32 = 0;
    let mut bits: u8 = 0;
    let mut out = Vec::new();
    for ch in s.chars() {
        if ch == '=' || ch.is_whitespace() {
            continue;
        }
        let val = match ch.to_ascii_uppercase() {
            'A'..='Z' => (ch.to_ascii_uppercase() as u8) - b'A',
            '2'..='7' => (ch as u8) - b'2' + 26,
            _ => return Err(format!("invalid base32 char `{ch}`")),
        };
        buf = (buf << 5) | (val as u32);
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xFF) as u8);
        }
    }
    Ok(out)
}

fn encode_base32(data: &[u8]) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    let mut out = String::new();
    let mut buf: u32 = 0;
    let mut bits: u8 = 0;
    for &b in data {
        buf = (buf << 8) | (b as u32);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(ALPHABET[((buf >> bits) & 0x1F) as usize] as char);
        }
    }
    if bits > 0 {
        out.push(ALPHABET[((buf << (5 - bits)) & 0x1F) as usize] as char);
    }
    while out.len() % 8 != 0 {
        out.push('=');
    }
    out
}

fn url_decode_str(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex_str) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(v) = u8::from_str_radix(hex_str, 16) {
                    out.push(v);
                    i += 3;
                    continue;
                }
            }
        } else if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

fn url_encode_bytes(data: &[u8]) -> String {
    let mut out = String::new();
    for &b in data {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            use std::fmt::Write;
            let _ = write!(&mut out, "%{b:02X}");
        }
    }
    out
}

fn html_decode_str(s: &str) -> String {
    let mut out = s
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'");
    if let Ok(re) = Regex::new(r"&#(x[0-9A-Fa-f]+|[0-9]+);") {
        out = re
            .replace_all(&out, |caps: &regex::Captures<'_>| {
                let raw = &caps[1];
                let code = if let Some(hx) = raw.strip_prefix('x') {
                    u32::from_str_radix(hx, 16).ok()
                } else {
                    raw.parse::<u32>().ok()
                };
                code.and_then(char::from_u32)
                    .map(|c| c.to_string())
                    .unwrap_or_else(|| caps[0].to_string())
            })
            .to_string();
    }
    out
}

fn unicode_unescape_str(s: &str) -> String {
    let mut out = s.to_string();
    if let Ok(re_u) = Regex::new(r"\\u([0-9A-Fa-f]{4})") {
        out = re_u
            .replace_all(&out, |caps: &regex::Captures<'_>| {
                u32::from_str_radix(&caps[1], 16)
                    .ok()
                    .and_then(char::from_u32)
                    .map(|c| c.to_string())
                    .unwrap_or_else(|| caps[0].to_string())
            })
            .to_string();
    }
    if let Ok(re_x) = Regex::new(r"\\x([0-9A-Fa-f]{2})") {
        out = re_x
            .replace_all(&out, |caps: &regex::Captures<'_>| {
                u8::from_str_radix(&caps[1], 16)
                    .ok()
                    .map(|b| (b as char).to_string())
                    .unwrap_or_else(|| caps[0].to_string())
            })
            .to_string();
    }
    out
}

fn apply_rot13(s: &str) -> String {
    apply_caesar(s, 13)
}

fn apply_caesar(s: &str, shift: i32) -> String {
    let sh = shift.rem_euclid(26) as u8;
    s.chars()
        .map(|c| {
            if c.is_ascii_lowercase() {
                (b'a' + ((c as u8 - b'a' + sh) % 26)) as char
            } else if c.is_ascii_uppercase() {
                (b'A' + ((c as u8 - b'A' + sh) % 26)) as char
            } else {
                c
            }
        })
        .collect()
}

fn apply_atbash(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii_lowercase() {
                (b'z' - (c as u8 - b'a')) as char
            } else if c.is_ascii_uppercase() {
                (b'Z' - (c as u8 - b'A')) as char
            } else {
                c
            }
        })
        .collect()
}

fn decode_binary_str(s: &str) -> Option<String> {
    let bits: String = s.chars().filter(|c| *c == '0' || *c == '1').collect();
    if bits.len() < 8 || bits.len() % 8 != 0 {
        return None;
    }
    let mut bytes = Vec::with_capacity(bits.len() / 8);
    for chunk in bits.as_bytes().chunks(8) {
        let st = std::str::from_utf8(chunk).ok()?;
        bytes.push(u8::from_str_radix(st, 2).ok()?);
    }
    Some(String::from_utf8_lossy(&bytes).to_string())
}

fn decode_charcode_str(s: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    for tok in s.split(|c: char| c.is_whitespace() || c == ',' || c == ';') {
        let t = tok.trim();
        if t.is_empty() {
            continue;
        }
        let val = if let Some(hx) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
            u32::from_str_radix(hx, 16)
        } else {
            t.parse::<u32>()
        }
        .map_err(|e| format!("invalid charcode `{t}`: {e}"))?;
        if let Some(ch) = char::from_u32(val) {
            let mut buf = [0u8; 4];
            out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
        }
    }
    Ok(out)
}

fn decode_morse(s: &str) -> String {
    let table: HashMap<&str, char> = [
        (".-", 'A'), ("-...", 'B'), ("-.-.", 'C'), ("-..", 'D'), (".", 'E'),
        ("..-.", 'F'), ("--.", 'G'), ("....", 'H'), ("..", 'I'), (".---", 'J'),
        ("-.-", 'K'), (".-..", 'L'), ("--", 'M'), ("-.", 'N'), ("---", 'O'),
        (".--.", 'P'), ("--.-", 'Q'), (".-.", 'R'), ("...", 'S'), ("-", 'T'),
        ("..-", 'U'), ("...-", 'V'), (".--", 'W'), ("-..-", 'X'), ("-.--", 'Y'),
        ("--..", 'Z'), ("-----", '0'), (".----", '1'), ("..---", '2'), ("...--", '3'),
        ("....-", '4'), (".....", '5'), ("-....", '6'), ("--...", '7'), ("---..", '8'),
        ("----.", '9'),
    ]
    .into_iter()
    .collect();
    let mut out = String::new();
    for word in s.split('/') {
        if !out.is_empty() {
            out.push(' ');
        }
        for sym in word.split_whitespace() {
            out.push(*table.get(sym).unwrap_or(&'?'));
        }
    }
    out
}

fn extract_printable_strings(data: &[u8], min_len: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = Vec::new();
    for &b in data {
        if (0x20..=0x7E).contains(&b) {
            cur.push(b);
        } else {
            if cur.len() >= min_len {
                out.push(String::from_utf8_lossy(&cur).to_string());
            }
            cur.clear();
        }
    }
    if cur.len() >= min_len {
        out.push(String::from_utf8_lossy(&cur).to_string());
    }
    out
}

fn is_mostly_printable(bytes: &[u8]) -> bool {
    if bytes.is_empty() {
        return false;
    }
    let ok = bytes
        .iter()
        .filter(|&&b| (0x20..=0x7E).contains(&b) || matches!(b, b'\n' | b'\r' | b'\t') || b >= 0x80)
        .count();
    (ok as f64 / bytes.len() as f64) >= 0.85
}

fn shannon_entropy(bytes: &[u8]) -> f64 {
    if bytes.is_empty() {
        return 0.0;
    }
    let mut counts = [0usize; 256];
    for &b in bytes {
        counts[b as usize] += 1;
    }
    let len = bytes.len() as f64;
    let mut ent = 0.0;
    for &c in &counts {
        if c > 0 {
            let p = c as f64 / len;
            ent -= p * p.log2();
        }
    }
    ent
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn truncate_str(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max_chars).collect();
        out.push_str("...[truncated]");
        out
    }
}

/// Pure-Rust RFC 1321 MD5 implementation (zero external crate dependency).
fn md5_hex(input: &[u8]) -> String {
    const S: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22,
        5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20,
        4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23,
        6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
    ];
    const K: [u32; 64] = [
        0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613, 0xfd469501,
        0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193, 0xa679438e, 0x49b40821,
        0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d, 0x02441453, 0xd8a1e681, 0xe7d3fbc8,
        0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed, 0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a,
        0xfffa3942, 0x8771f681, 0x6d9d6122, 0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70,
        0x289b7ec6, 0xeaa127fa, 0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665,
        0xf4292244, 0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1,
        0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb, 0xeb86d391,
    ];
    let mut msg = input.to_vec();
    let bit_len = (input.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_le_bytes());

    let (mut a0, mut b0, mut c0, mut d0) = (0x67452301u32, 0xefcdab89u32, 0x98badcfeu32, 0x10325476u32);
    for chunk in msg.chunks_exact(64) {
        let mut m = [0u32; 16];
        for i in 0..16 {
            m[i] = u32::from_le_bytes([chunk[4 * i], chunk[4 * i + 1], chunk[4 * i + 2], chunk[4 * i + 3]]);
        }
        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        for i in 0..64 {
            let (f, g) = match i {
                0..=15 => ((b & c) | ((!b) & d), i),
                16..=31 => ((d & b) | ((!d) & c), (5 * i + 1) % 16),
                32..=47 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | (!d)), (7 * i) % 16),
            };
            let temp = d;
            d = c;
            c = b;
            b = b.wrapping_add(a.wrapping_add(f).wrapping_add(K[i]).wrapping_add(m[g]).rotate_left(S[i]));
            a = temp;
        }
        a0 = a0.wrapping_add(a);
        b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c);
        d0 = d0.wrapping_add(d);
    }
    let mut digest = [0u8; 16];
    digest[0..4].copy_from_slice(&a0.to_le_bytes());
    digest[4..8].copy_from_slice(&b0.to_le_bytes());
    digest[8..12].copy_from_slice(&c0.to_le_bytes());
    digest[12..16].copy_from_slice(&d0.to_le_bytes());
    encode_hex(&digest)
}

/// Pure-Rust FIPS 180-4 SHA-1 implementation (zero external crate dependency).
fn sha1_hex(input: &[u8]) -> String {
    let mut msg = input.to_vec();
    let bit_len = (input.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    let (mut h0, mut h1, mut h2, mut h3, mut h4) = (
        0x67452301u32,
        0xEFCDAB89u32,
        0x98BADCFEu32,
        0x10325476u32,
        0xC3D2E1F0u32,
    );
    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([chunk[4 * i], chunk[4 * i + 1], chunk[4 * i + 2], chunk[4 * i + 3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let (mut a, mut b, mut c, mut d, mut e) = (h0, h1, h2, h3, h4);
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A827999u32),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1u32),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDCu32),
                _ => (b ^ c ^ d, 0xCA62C1D6u32),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        h0 = h0.wrapping_add(a);
        h1 = h1.wrapping_add(b);
        h2 = h2.wrapping_add(c);
        h3 = h3.wrapping_add(d);
        h4 = h4.wrapping_add(e);
    }
    let mut digest = [0u8; 20];
    digest[0..4].copy_from_slice(&h0.to_be_bytes());
    digest[4..8].copy_from_slice(&h1.to_be_bytes());
    digest[8..12].copy_from_slice(&h2.to_be_bytes());
    digest[12..16].copy_from_slice(&h3.to_be_bytes());
    digest[16..20].copy_from_slice(&h4.to_be_bytes());
    encode_hex(&digest)
}
