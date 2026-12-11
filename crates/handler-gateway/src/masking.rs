use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::OnceLock;

use regex::{Captures, Regex};
use serde_json::Value;

/// Configuration for local outbound privacy masking (`handler-gateway`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MaskingConfig {
    pub enabled: bool,
    pub mask_private_ips: bool,
    pub mask_cookies: bool,
    pub mask_auth_tokens: bool,
    pub mask_private_keys: bool,
    pub mask_internal_domains: bool,
    pub custom_domains: Vec<String>,
    pub custom_terms: Vec<String>,
}

impl Default for MaskingConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            mask_private_ips: true,
            mask_cookies: true,
            mask_auth_tokens: true,
            mask_private_keys: true,
            mask_internal_domains: true,
            custom_domains: Vec::new(),
            custom_terms: Vec::new(),
        }
    }
}

fn pem_key_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----[\s\S]*?-----END [A-Z0-9 ]*PRIVATE KEY-----")
            .unwrap()
    })
}

fn cookie_header_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?im)\b(Cookie|Set-Cookie)\s*:\s*([^\r\n]+)").unwrap())
}

fn named_cookie_kv_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)\b(session|sessionid|phpsessid|jsessionid|csrftoken|connect\.sid)=([A-Za-z0-9._\-/%+]{6,})")
            .unwrap()
    })
}

fn bearer_token_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)\b(Authorization\s*:\s*Bearer\s+|Bearer\s+)([A-Za-z0-9._\-+/=]{12,})")
            .unwrap()
    })
}

fn jwt_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\beyJ[A-Za-z0-9_-]{8,}\.eyJ[A-Za-z0-9_-]{6,}\.[A-Za-z0-9_-]*\b").unwrap())
}

fn cloud_api_key_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"\b(?:sk-ant-[A-Za-z0-9_-]{12,}|sk-[A-Za-z0-9_-]{16,}|AIza[A-Za-z0-9_-]{20,}|ghp_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,}|AKIA[0-9A-Z]{16})\b",
        )
        .unwrap()
    })
}

fn internal_domain_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)\b(?:[a-z0-9-]+\.)+(?:internal|corp|lan|localdomain|intranet)\b").unwrap()
    })
}

fn private_ip_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"\b(?:10\.(?:25[0-5]|2[0-4]\d|1?\d?\d)\.(?:25[0-5]|2[0-4]\d|1?\d?\d)\.(?:25[0-5]|2[0-4]\d|1?\d?\d)|172\.(?:1[6-9]|2\d|3[01])\.(?:25[0-5]|2[0-4]\d|1?\d?\d)\.(?:25[0-5]|2[0-4]\d|1?\d?\d)|192\.168\.(?:25[0-5]|2[0-4]\d|1?\d?\d)\.(?:25[0-5]|2[0-4]\d|1?\d?\d)|100\.(?:6[4-9]|[7-9]\d|1[01]\d|12[0-7])\.(?:25[0-5]|2[0-4]\d|1?\d?\d)\.(?:25[0-5]|2[0-4]\d|1?\d?\d))\b",
        )
        .unwrap()
    })
}

fn private_ipv6_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)\b(?:fc[0-9a-f]{2}|fd[0-9a-f]{2}|fe[89ab][0-9a-f]):[0-9a-f:]+\b")
            .unwrap()
    })
}

/// Reusable local privacy masking engine.
#[derive(Debug, Clone)]
pub struct PrivacyMasker {
    config: MaskingConfig,
    custom_domain_regex: Option<Regex>,
    custom_term_regex: Option<Regex>,
}

impl PrivacyMasker {
    pub fn new(config: MaskingConfig) -> Self {
        let custom_domain_regex = build_literal_alternation_regex(&config.custom_domains, true);
        let custom_term_regex = build_literal_alternation_regex(&config.custom_terms, false);
        Self {
            config,
            custom_domain_regex,
            custom_term_regex,
        }
    }

    pub fn config(&self) -> &MaskingConfig {
        &self.config
    }

    pub fn is_enabled(&self) -> bool {
        self.config.enabled
    }

    pub fn new_session(&self) -> MaskingSession<'_> {
        MaskingSession {
            masker: self,
            orig_to_placeholder: HashMap::new(),
            placeholder_to_orig: HashMap::new(),
            counters: HashMap::new(),
            replacements: 0,
        }
    }
}

fn build_literal_alternation_regex(items: &[String], case_insensitive: bool) -> Option<Regex> {
    let mut clean: Vec<String> = items
        .iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    if clean.is_empty() {
        return None;
    }
    clean.sort_by(|a, b| b.len().cmp(&a.len()));
    clean.dedup();

    let joined = clean
        .into_iter()
        .map(|s| regex::escape(&s))
        .collect::<Vec<_>>()
        .join("|");
    let pattern = if case_insensitive {
        format!("(?i)(?:{joined})")
    } else {
        format!("(?:{joined})")
    };
    Regex::new(&pattern).ok()
}

/// Per-request reversible masking table allowing lossless response restoration.
#[derive(Debug)]
pub struct MaskingSession<'m> {
    masker: &'m PrivacyMasker,
    orig_to_placeholder: HashMap<String, String>,
    placeholder_to_orig: HashMap<String, String>,
    counters: HashMap<&'static str, usize>,
    replacements: usize,
}

impl<'m> MaskingSession<'m> {
    pub fn replacements(&self) -> usize {
        self.replacements
    }

    pub fn has_mappings(&self) -> bool {
        !self.placeholder_to_orig.is_empty()
    }

    /// Returns owned `(placeholder, original)` pairs suitable for `'static` async SSE unmasking tasks.
    pub fn owned_unmask_pairs(&self) -> Vec<(String, String)> {
        let mut pairs: Vec<(String, String)> = self
            .placeholder_to_orig
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        pairs.sort_by(|a, b| b.0.len().cmp(&a.0.len()));
        pairs
    }

    fn get_or_insert(&mut self, prefix: &'static str, original: &str) -> String {
        if let Some(existing) = self.orig_to_placeholder.get(original) {
            self.replacements += 1;
            return existing.clone();
        }
        let next = self.counters.entry(prefix).or_insert(0);
        *next += 1;
        let placeholder = format!("{prefix}_{:02}", *next);
        self.orig_to_placeholder
            .insert(original.to_string(), placeholder.clone());
        self.placeholder_to_orig
            .insert(placeholder.clone(), original.to_string());
        self.replacements += 1;
        placeholder
    }

    /// Masks sensitive assets in `input` using zero-copy `Cow::Borrowed` when nothing matched.
    pub fn mask_str<'a>(&mut self, input: &'a str) -> Cow<'a, str> {
        if !self.masker.config.enabled || input.is_empty() {
            return Cow::Borrowed(input);
        }

        let mut current: Cow<'a, str> = Cow::Borrowed(input);

        if self.masker.config.mask_private_keys {
            current = replace_full_match(current, pem_key_regex(), |m| {
                self.get_or_insert("PRIVATE_KEY", m)
            });
        }

        if self.masker.config.mask_cookies {
            current = replace_header_value(current, cookie_header_regex(), |val| {
                self.get_or_insert("COOKIE_VAL", val)
            });
            current = replace_kv_value(current, named_cookie_kv_regex(), |val| {
                self.get_or_insert("COOKIE_VAL", val)
            });
        }

        if self.masker.config.mask_auth_tokens {
            current = replace_prefix_plus_secret(current, bearer_token_regex(), |secret| {
                self.get_or_insert("TOKEN_BEARER", secret)
            });
            current = replace_full_match(current, jwt_regex(), |m| {
                self.get_or_insert("JWT_TOKEN", m)
            });
            current = replace_full_match(current, cloud_api_key_regex(), |m| {
                self.get_or_insert("API_KEY", m)
            });
        }

        if let Some(ref re) = self.masker.custom_term_regex {
            current = replace_full_match(current, re, |m| self.get_or_insert("SECRET_TERM", m));
        }

        if let Some(ref re) = self.masker.custom_domain_regex {
            current = replace_full_match(current, re, |m| self.get_or_insert("DOMAIN_TARGET", m));
        }

        if self.masker.config.mask_internal_domains {
            current = replace_full_match(current, internal_domain_regex(), |m| {
                self.get_or_insert("DOMAIN_PRIV", m)
            });
        }

        if self.masker.config.mask_private_ips {
            current = replace_full_match(current, private_ip_regex(), |m| {
                self.get_or_insert("HOST_PRIV", m)
            });
            current = replace_full_match(current, private_ipv6_regex(), |m| {
                self.get_or_insert("HOST_PRIV6", m)
            });
        }

        current
    }

    /// Transparently restores all masked placeholders back to original values (`Cow::Borrowed` fast path).
    pub fn unmask_str<'a>(&self, input: &'a str) -> Cow<'a, str> {
        if self.placeholder_to_orig.is_empty() || input.is_empty() {
            return Cow::Borrowed(input);
        }

        let mut pairs: Vec<(&str, &str)> = self
            .placeholder_to_orig
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        // Sort longest-first so e.g. `HOST_PRIV_10` is replaced before `HOST_PRIV_1`.
        pairs.sort_by(|a, b| b.0.len().cmp(&a.0.len()));

        let mut out: Option<String> = None;
        for (placeholder, original) in pairs {
            let haystack = out.as_deref().unwrap_or(input);
            if haystack.contains(placeholder) {
                let replaced = haystack.replace(placeholder, original);
                out = Some(replaced);
            }
        }

        match out {
            Some(owned) => Cow::Owned(owned),
            None => Cow::Borrowed(input),
        }
    }

    /// Recursively masks every string leaf inside a JSON value in place.
    pub fn mask_json_value(&mut self, value: &mut Value) -> usize {
        let before = self.replacements;
        self.mask_json_inner(value);
        self.replacements - before
    }

    fn mask_json_inner(&mut self, value: &mut Value) {
        match value {
            Value::String(s) => {
                if let Cow::Owned(masked) = self.mask_str(s) {
                    *s = masked;
                }
            }
            Value::Array(items) => {
                for item in items {
                    self.mask_json_inner(item);
                }
            }
            Value::Object(map) => {
                for val in map.values_mut() {
                    self.mask_json_inner(val);
                }
            }
            Value::Null | Value::Bool(_) | Value::Number(_) => {}
        }
    }

    /// Recursively restores all placeholders inside a JSON response value in place.
    pub fn unmask_json_value(&self, value: &mut Value) -> usize {
        if self.placeholder_to_orig.is_empty() {
            return 0;
        }
        let mut count = 0usize;
        self.unmask_json_inner(value, &mut count);
        count
    }

    fn unmask_json_inner(&self, value: &mut Value, restored: &mut usize) {
        match value {
            Value::String(s) => {
                if let Cow::Owned(unmasked) = self.unmask_str(s) {
                    *s = unmasked;
                    *restored += 1;
                }
            }
            Value::Array(items) => {
                for item in items {
                    self.unmask_json_inner(item, restored);
                }
            }
            Value::Object(map) => {
                for val in map.values_mut() {
                    self.unmask_json_inner(val, restored);
                }
            }
            Value::Null | Value::Bool(_) | Value::Number(_) => {}
        }
    }
}

fn replace_full_match<'a, F>(input: Cow<'a, str>, re: &Regex, mut make_placeholder: F) -> Cow<'a, str>
where
    F: FnMut(&str) -> String,
{
    if !re.is_match(&input) {
        return input;
    }
    let replaced = re.replace_all(&input, |caps: &Captures<'_>| make_placeholder(&caps[0]));
    Cow::Owned(replaced.into_owned())
}

fn replace_header_value<'a, F>(
    input: Cow<'a, str>,
    re: &Regex,
    mut make_placeholder: F,
) -> Cow<'a, str>
where
    F: FnMut(&str) -> String,
{
    if !re.is_match(&input) {
        return input;
    }
    let replaced = re.replace_all(&input, |caps: &Captures<'_>| {
        let header = &caps[1];
        let val = caps[2].trim();
        let placeholder = make_placeholder(val);
        format!("{header}: {placeholder}")
    });
    Cow::Owned(replaced.into_owned())
}

fn replace_kv_value<'a, F>(input: Cow<'a, str>, re: &Regex, mut make_placeholder: F) -> Cow<'a, str>
where
    F: FnMut(&str) -> String,
{
    if !re.is_match(&input) {
        return input;
    }
    let replaced = re.replace_all(&input, |caps: &Captures<'_>| {
        let key = &caps[1];
        let val = &caps[2];
        let placeholder = make_placeholder(val);
        format!("{key}={placeholder}")
    });
    Cow::Owned(replaced.into_owned())
}

fn replace_prefix_plus_secret<'a, F>(
    input: Cow<'a, str>,
    re: &Regex,
    mut make_placeholder: F,
) -> Cow<'a, str>
where
    F: FnMut(&str) -> String,
{
    if !re.is_match(&input) {
        return input;
    }
    let replaced = re.replace_all(&input, |caps: &Captures<'_>| {
        let prefix = &caps[1];
        let secret = &caps[2];
        let placeholder = make_placeholder(secret);
        format!("{prefix}{placeholder}")
    });
    Cow::Owned(replaced.into_owned())
}
