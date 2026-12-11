use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::error::{LlmError, LlmResult};
use crate::types::{MicroTask, MicroTaskPlan};

/// Reasoning `<think>` blocks and clean response content separated from an LLM output.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeparatedThinkOutput {
    pub thinking: String,
    pub content: String,
}

/// Separates `<think>...</think>` reasoning blocks (including unclosed trailing `<think>`)
/// from the visible body content.
pub fn split_think_and_content(raw: &str) -> SeparatedThinkOutput {
    let mut thinking_parts: Vec<&str> = Vec::new();
    let mut content = String::with_capacity(raw.len());
    let lower = raw.to_ascii_lowercase();
    let mut cursor = 0usize;

    while let Some(rel_start) = lower[cursor..].find("<think>") {
        let start = cursor + rel_start;
        content.push_str(&raw[cursor..start]);
        let search_from = start + "<think>".len();
        if let Some(rel_end) = lower[search_from..].find("</think>") {
            let end = search_from + rel_end;
            let chunk = raw[search_from..end].trim();
            if !chunk.is_empty() {
                thinking_parts.push(chunk);
            }
            cursor = end + "</think>".len();
        } else {
            let chunk = raw[search_from..].trim();
            if !chunk.is_empty() {
                thinking_parts.push(chunk);
            }
            cursor = raw.len();
            break;
        }
    }

    if cursor < raw.len() {
        content.push_str(&raw[cursor..]);
    }

    SeparatedThinkOutput {
        thinking: thinking_parts.join("\n\n"),
        content: content.trim().to_string(),
    }
}

/// Removes `<think>...</think>` reasoning blocks emitted by local models.
pub fn strip_think_blocks(raw: &str) -> String {
    split_think_and_content(raw).content
}

/// Repairs invalid backslash escapes (such as `\w`, `\|`, `\{`, `\'`, `\$`) and raw control
/// characters inside JSON string literals while leaving valid RFC 8259 escapes untouched.
pub fn repair_invalid_json_escapes(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 16);
    let mut chars = raw.chars().peekable();
    let mut in_string = false;

    while let Some(ch) = chars.next() {
        if !in_string {
            if ch == '"' {
                in_string = true;
            }
            out.push(ch);
            continue;
        }

        match ch {
            '"' => {
                in_string = false;
                out.push('"');
            }
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\\' => match chars.peek().copied() {
                Some('"' | '\\' | '/' | 'b' | 'f' | 'n' | 'r' | 't') => {
                    let next = chars.next().unwrap();
                    out.push('\\');
                    out.push(next);
                }
                Some('u') => {
                    let mut lookahead = chars.clone();
                    let _ = lookahead.next(); // consume 'u'
                    let valid_hex = (0..4).all(|_| {
                        lookahead
                            .next()
                            .is_some_and(|c| c.is_ascii_hexdigit())
                    });
                    if valid_hex {
                        let u = chars.next().unwrap();
                        out.push('\\');
                        out.push(u);
                    } else {
                        out.push_str("\\\\");
                    }
                }
                Some(_) => {
                    out.push_str("\\\\");
                }
                None => out.push_str("\\\\"),
            },
            other => out.push(other),
        }
    }

    out
}

fn try_valid_or_repaired_json(candidate: &str) -> Option<String> {
    if serde_json::from_str::<serde_json::Value>(candidate).is_ok() {
        return Some(candidate.to_string());
    }
    let repaired = repair_invalid_json_escapes(candidate);
    if serde_json::from_str::<serde_json::Value>(&repaired).is_ok() {
        return Some(repaired);
    }
    None
}

/// Extracts a valid JSON object or array from noisy LLM text.
pub fn extract_json_str(raw: &str) -> LlmResult<String> {
    let cleaned = strip_think_blocks(raw);
    let trimmed = cleaned.trim();

    if trimmed.is_empty() {
        return Err(LlmError::JsonExtractFailed {
            raw: raw.to_string(),
        });
    }

    if let Some(valid) = try_valid_or_repaired_json(trimmed) {
        return Ok(valid);
    }

    for candidate in extract_fenced_blocks(trimmed) {
        if let Some(valid) = try_valid_or_repaired_json(candidate) {
            return Ok(valid);
        }
    }

    for candidate in scan_balanced_json_candidates(trimmed) {
        if let Some(valid) = try_valid_or_repaired_json(candidate) {
            return Ok(valid);
        }
    }

    Err(LlmError::JsonExtractFailed {
        raw: raw.to_string(),
    })
}

/// Parses JSON from potentially wrapped LLM output into `T`.
pub fn parse_json_lenient<T: DeserializeOwned>(raw: &str) -> LlmResult<T> {
    let json_str = extract_json_str(raw)?;
    serde_json::from_str::<T>(&json_str).map_err(|source| LlmError::JsonParse {
        source,
        raw: json_str,
    })
}

/// Parses a `MicroTaskPlan` from LLM output, also accepting a bare JSON array `[ ... ]`.
pub fn parse_micro_task_plan(raw: &str) -> LlmResult<MicroTaskPlan> {
    let json_str = extract_json_str(raw)?;
    match serde_json::from_str::<MicroTaskPlan>(&json_str) {
        Ok(plan) => Ok(plan),
        Err(primary_err) => {
            if json_str.trim_start().starts_with('[') {
                if let Ok(tasks) = serde_json::from_str::<Vec<MicroTask>>(&json_str) {
                    return Ok(MicroTaskPlan { tasks });
                }
            }
            Err(LlmError::JsonParse {
                source: primary_err,
                raw: json_str,
            })
        }
    }
}

fn extract_fenced_blocks(text: &str) -> Vec<&str> {
    let mut blocks = Vec::new();
    let mut rest = text;

    while let Some(open_idx) = rest.find("```") {
        let after_open = &rest[open_idx + 3..];
        let Some(nl_idx) = after_open.find('\n') else {
            break;
        };
        let body_start = &after_open[nl_idx + 1..];
        let Some(close_idx) = body_start.find("```") else {
            break;
        };
        let inner = body_start[..close_idx].trim();
        if !inner.is_empty() {
            blocks.push(inner);
        }
        rest = &body_start[close_idx + 3..];
    }

    blocks
}

fn scan_balanced_json_candidates(text: &str) -> Vec<&str> {
    let mut candidates = Vec::new();
    let bytes = text.as_bytes();
    let mut idx = 0usize;

    while idx < bytes.len() {
        let b = bytes[idx];
        if b == b'{' || b == b'[' {
            if let Some(end_idx) = find_matching_delimiter(text, idx) {
                candidates.push(&text[idx..=end_idx]);
                idx = end_idx + 1;
                continue;
            }
        }
        // Advance to next UTF-8 char boundary safely.
        let ch_len = text[idx..]
            .chars()
            .next()
            .map(char::len_utf8)
            .unwrap_or(1);
        idx += ch_len;
    }

    candidates
}

fn find_matching_delimiter(text: &str, start_byte: usize) -> Option<usize> {
    let mut stack = Vec::new();
    let mut in_string = false;
    let mut escape_next = false;

    for (rel_idx, ch) in text[start_byte..].char_indices() {
        let abs_idx = start_byte + rel_idx;
        if in_string {
            if escape_next {
                escape_next = false;
            } else if ch == '\\' {
                escape_next = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }

        match ch {
            '"' => in_string = true,
            '{' => stack.push('}'),
            '[' => stack.push(']'),
            '}' | ']' => {
                let expected = stack.pop()?;
                if ch != expected {
                    return None;
                }
                if stack.is_empty() {
                    return Some(abs_idx);
                }
            }
            _ => {}
        }
    }

    None
}
