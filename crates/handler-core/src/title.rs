//! Shared Adaptive Conversation Title Engine (`title.rs`, Handler v0.8.0).
//!
//! Used identically across Handler Desktop and Handler CLI to name every conversation
//! cleanly and semantically (Codex-style, e.g. `回应问候`, `SnapLink 审计`, `撰写 Writeup`)
//! instead of raw `Task #ea9314` or unformatted 40-char URL dumps.

/// Returns `true` when an existing run/thread title is empty or a generic placeholder
/// that should be replaced by an adaptive semantic title.
pub fn is_placeholder_title(title: Option<&str>) -> bool {
    let Some(raw) = title else {
        return true;
    };
    let t = raw.trim();
    if t.is_empty() {
        return true;
    }
    let low = t.to_ascii_lowercase();
    matches!(
        low.as_str(),
        "untitled"
            | "untitled task"
            | "interactive tui session"
            | "new task"
            | "new chat"
            | "新任务"
            | "新建任务"
            | "新对话"
    ) || low.starts_with("task #")
        || low.starts_with("run_")
}

/// Instant (0ms, deterministic) Tier-1 adaptive title derived from the user's first message.
/// Strips URLs, attachment tags, markdown noise, and maps common greetings/intents to crisp titles.
pub fn derive_adaptive_title(prompt: &str) -> String {
    // Drop attachment suffix like `[附带文件: ...]`
    let without_att = prompt.split("[附带文件:").next().unwrap_or(prompt);
    let first_line = without_att
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("")
        .trim();

    if first_line.is_empty() {
        return "新对话".to_string();
    }

    // Check pure short greetings (exact Codex Image 4 behavior: "你好" -> "回应问候")
    let stripped_punct: String = first_line
        .chars()
        .filter(|c| !matches!(c, '!' | '！' | '?' | '？' | '.' | '。' | ',' | '，' | '~' | '～' | ' '))
        .collect();
    let low_clean = stripped_punct.to_ascii_lowercase();
    if matches!(
        low_clean.as_str(),
        "你好"
            | "您好"
            | "嗨"
            | "哈喽"
            | "在吗"
            | "早上好"
            | "下午好"
            | "晚上好"
            | "hi"
            | "hello"
            | "hey"
            | "yo"
            | "ping"
            | "test"
            | "测试"
    ) {
        return "回应问候".to_string();
    }

    // Remove URLs & leading slash commands / boilerplate prefixes
    let mut tokens: Vec<&str> = Vec::new();
    let mut extracted_host: Option<String> = None;
    for tok in first_line.split_whitespace() {
        if tok.starts_with("http://") || tok.starts_with("https://") {
            if extracted_host.is_none() {
                if let Some(after) = tok.split("://").nth(1) {
                    let host = after.split('/').next().unwrap_or("").trim();
                    if !host.is_empty() {
                        extracted_host = Some(host.to_string());
                    }
                }
            }
            continue;
        }
        let cleaned = tok.trim_matches(|c: char| matches!(c, '`' | '"' | '\'' | '*' | '#'));
        if !cleaned.is_empty() {
            tokens.push(cleaned);
        }
    }

    let joined = tokens.join(" ");
    let joined_low = joined.to_ascii_lowercase();

    // High-signal domain intents
    if (joined_low.contains("writeup") || joined_low.contains("wp"))
        && (joined.contains("写") || joined.contains("生成") || joined.contains("导出") || joined_low.contains("write"))
    {
        return "撰写 Writeup".to_string();
    }

    // Strip repetitive boilerplate prefixes common in CTF / security prompts
    let mut distilled = joined.as_str();
    for prefix in [
        "请帮我",
        "帮我",
        "请你",
        "请",
        "ctf web ",
        "ctf-web ",
        "ctf ",
        "题目描述",
        "找到flag",
        "找flag",
        "分析一下",
    ] {
        if distilled.to_ascii_lowercase().starts_with(prefix) {
            let byte_cut = distilled
                .char_indices()
                .nth(prefix.chars().count())
                .map(|(b, _)| b)
                .unwrap_or(distilled.len());
            let rest = distilled[byte_cut..].trim_start_matches(|c: char| {
                c.is_whitespace() || matches!(c, ':' | '：' | ',' | '，' | '-' | '/')
            });
            if !rest.is_empty() {
                distilled = rest;
            }
        }
    }

    let candidate = if !distilled.is_empty() {
        distilled.to_string()
    } else if let Some(host) = extracted_host {
        format!("{host} 分析")
    } else {
        first_line.to_string()
    };

    // Trim cleanly to <= 16 display-friendly chars without trailing punctuation
    let trimmed: String = candidate
        .chars()
        .take(16)
        .collect::<String>()
        .trim_end_matches(|c: char| {
            c.is_whitespace() || matches!(c, ',' | '，' | '.' | '。' | ':' | '：' | ';' | '；' | '!' | '！' | '?' | '？' | '-' | '_')
        })
        .to_string();

    if trimmed.is_empty() {
        "新对话".to_string()
    } else {
        trimmed
    }
}

/// Sanitizes an LLM-generated semantic title (Tier-2 background refinement).
/// Strips `<think>...</think>`, quotes, markdown formatting, newlines, and caps length cleanly.
pub fn sanitize_llm_generated_title(raw: &str) -> Option<String> {
    // Strip any `<think>...</think>` block from reasoning models
    let mut cleaned = raw.to_string();
    while let (Some(s), Some(e)) = (cleaned.find("<think>"), cleaned.find("</think>")) {
        if e > s {
            cleaned.replace_range(s..e + "</think>".len(), "");
        } else {
            break;
        }
    }
    let line = cleaned
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())?
        .trim_matches(|c: char| {
            matches!(
                c,
                '"' | '\'' | '`' | '“' | '”' | '「' | '」' | '《' | '》' | '*' | '#' | '-' | ' ' | '。' | '.' | '!' | '！' | ':' | '：'
            )
        })
        .trim();

    if line.is_empty() || is_placeholder_title(Some(line)) {
        return None;
    }

    let capped: String = line.chars().take(18).collect();
    let final_s = capped.trim().to_string();
    if final_s.chars().count() < 2 {
        return None;
    }
    Some(final_s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adaptive_title_handles_greetings_wp_and_urls() {
        assert_eq!(derive_adaptive_title("你好"), "回应问候");
        assert_eq!(derive_adaptive_title("Hello!"), "回应问候");
        assert_eq!(derive_adaptive_title("用人工wp技能写一个wp"), "撰写 Writeup");
        assert_eq!(
            derive_adaptive_title("ctf web https://crm.example.com EzRome 登录绕过"),
            "EzRome 登录绕过"
        );
        assert!(is_placeholder_title(Some("Interactive TUI Session")));
        assert!(is_placeholder_title(Some("Task #ea9314")));
        assert!(!is_placeholder_title(Some("回应问候")));
        assert_eq!(
            sanitize_llm_generated_title("<think>thinking</think>\n「回应问候。」"),
            Some("回应问候".to_string())
        );
    }
}
