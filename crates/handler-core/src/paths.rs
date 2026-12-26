//! M1 & M8: Unified cross-platform path resolution, `PathRedactor` log/report sanitizer,
//! and single-truth `<HANDLER_HOME>/config.toml` atomic persistence (`design-v0-8-0.md` §2 & §9).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use regex::Regex;

use crate::config::handler_home_dir as core_handler_home_dir;
use crate::error::{CoreError, CoreResult};

/// Returns the canonical Handler home directory (`HANDLER_HOME` or `~/.handler`).
pub fn handler_home() -> PathBuf {
    core_handler_home_dir()
}

/// Returns the single-truth global configuration path shared by CLI and Desktop:
/// - Honors explicit `HANDLER_CONFIG` environment variable when set and non-empty
/// - Otherwise resolves `<HANDLER_HOME>/config.toml`
pub fn config_path() -> PathBuf {
    if let Some(explicit) = std::env::var_os("HANDLER_CONFIG") {
        let s = explicit.to_string_lossy();
        if !s.trim().is_empty() {
            return PathBuf::from(explicit);
        }
    }
    handler_home().join("config.toml")
}

/// Returns the single-truth SQLite database path `<HANDLER_HOME>/handler.db`.
pub fn db_path() -> PathBuf {
    handler_home().join("handler.db")
}

/// Returns `<HANDLER_HOME>/agents`.
pub fn agents_dir() -> PathBuf {
    handler_home().join("agents")
}

/// Returns `<HANDLER_HOME>/agents/overrides`.
pub fn agent_overrides_dir() -> PathBuf {
    agents_dir().join("overrides")
}

/// Returns `<HANDLER_HOME>/agents/custom`.
pub fn agent_custom_dir() -> PathBuf {
    agents_dir().join("custom")
}

/// Returns `<HANDLER_HOME>/skills`.
pub fn skills_dir() -> PathBuf {
    handler_home().join("skills")
}

/// Returns `<HANDLER_HOME>/prompts`.
pub fn prompts_dir() -> PathBuf {
    handler_home().join("prompts")
}

/// Returns `<HANDLER_HOME>/backups`.
pub fn backups_dir() -> PathBuf {
    handler_home().join("backups")
}

/// Atomically writes `contents` to `target` using temp file + rename (with Windows overwrite safety)
/// and a simple advisory lock file to prevent concurrent CLI/Desktop write races.
pub fn atomic_write_file(target: &Path, contents: &[u8]) -> CoreResult<()> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|source| CoreError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    }

    let lock_path = target.with_extension(format!(
        "{}.lock",
        target
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("tmp")
    ));

    // Brief spin-wait for advisory lock file (stale locks >10s are reclaimed).
    let mut acquired = false;
    for _ in 0..80 {
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&lock_path)
        {
            Ok(_) => {
                acquired = true;
                break;
            }
            Err(_) => {
                if let Ok(meta) = fs::metadata(&lock_path) {
                    if let Ok(modified) = meta.modified() {
                        if modified
                            .elapsed()
                            .map(|d| d.as_secs() > 10)
                            .unwrap_or(false)
                        {
                            let _ = fs::remove_file(&lock_path);
                            continue;
                        }
                    }
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        }
    }

    let tmp_name = format!(
        ".{}.tmp.{}",
        target
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("file"),
        uuid::Uuid::new_v4()
    );
    let tmp_path = target
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(tmp_name);

    let write_res = fs::write(&tmp_path, contents).map_err(|source| CoreError::Io {
        path: tmp_path.clone(),
        source,
    });
    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        if acquired {
            let _ = fs::remove_file(&lock_path);
        }
        return Err(err);
    }

    // Rename atomically; on Windows `fs::rename` fails if destination exists, so replace cleanly.
    let rename_res = match fs::rename(&tmp_path, target) {
        Ok(()) => Ok(()),
        Err(first_err) => {
            if target.exists() {
                let backup = target.with_extension("bak.tmp");
                let _ = fs::remove_file(&backup);
                if fs::rename(target, &backup).is_ok() {
                    match fs::rename(&tmp_path, target) {
                        Ok(()) => {
                            let _ = fs::remove_file(&backup);
                            Ok(())
                        }
                        Err(e) => {
                            let _ = fs::rename(&backup, target);
                            Err(e)
                        }
                    }
                } else {
                    Err(first_err)
                }
            } else {
                Err(first_err)
            }
        }
    };

    if acquired {
        let _ = fs::remove_file(&lock_path);
    }

    rename_res.map_err(|source| {
        let _ = fs::remove_file(&tmp_path);
        CoreError::Io {
            path: target.to_path_buf(),
            source,
        }
    })
}

/// Redacts local usernames, absolute OS home/project/AppData/WSL paths, and local hostnames
/// before exporting Writeups, audit logs, stack traces, or release benchmark reports (`M1 §2.1`).
#[derive(Debug, Clone, Default)]
pub struct PathRedactor {
    pub user_home: Option<PathBuf>,
    pub local_appdata: Option<PathBuf>,
    pub project_root: Option<PathBuf>,
    pub username: Option<String>,
}

struct RedactorPatterns {
    file_uri_wsl: Regex,
    wsl_unc: Regex,
    wsl_mount: Regex,
    win_appdata: Regex,
    win_user_home: Regex,
    win_drive_abs: Regex,
    unix_home: Regex,
    macos_home: Regex,
    local_hostname: Regex,
}

fn patterns() -> &'static RedactorPatterns {
    static PATS: OnceLock<RedactorPatterns> = OnceLock::new();
    PATS.get_or_init(|| RedactorPatterns {
        file_uri_wsl: Regex::new(r"(?i)file:///mnt/[a-z]/[^\s\x22'`)\]>]*").unwrap(),
        wsl_unc: Regex::new(r"(?i)\\\\wsl(?:\.localhost|\$)\\[^\s\x22'`)\]>]+").unwrap(),
        wsl_mount: Regex::new(r"(?i)(?:^|(?P<p>[\s(\x22'`=:]))/mnt/[a-z]/(?P<rest>[^\s\x22'`)\]>]*)")
            .unwrap(),
        win_appdata: Regex::new(
            r"(?i)[A-Za-z]:\\Users\\[^\\\s\x22'`)\]>]+\\AppData\\(?:Local|Roaming)(?:\\[^\s\x22'`)\]>]*)?",
        )
        .unwrap(),
        win_user_home: Regex::new(r"(?i)[A-Za-z]:\\Users\\[^\\\s\x22'`)\]>]+").unwrap(),
        win_drive_abs: Regex::new(
            r"(?i)[A-Za-z]:\\(?:Projects|Work|Desktop|Documents|Downloads|Code[0-9]*|AI|Workspace|Users)\\[^\s\x22'`)\]>]*",
        )
        .unwrap(),
        unix_home: Regex::new(r"/home/[a-zA-Z0-9._-]+").unwrap(),
        macos_home: Regex::new(r"/Users/[a-zA-Z0-9._-]+").unwrap(),
        local_hostname: Regex::new(r"\b(?:LAPTOP|DESKTOP)-[A-Z0-9]{4,}\b").unwrap(),
    })
}

impl PathRedactor {
    /// Builds a `PathRedactor` seeded from the current OS environment and optional project root.
    pub fn from_env(project_root: Option<&Path>) -> Self {
        let user_home = std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from);
        let local_appdata = std::env::var_os("LOCALAPPDATA")
            .or_else(|| std::env::var_os("XDG_DATA_HOME"))
            .map(PathBuf::from);
        let username = std::env::var("USER")
            .or_else(|_| std::env::var("USERNAME"))
            .ok()
            .filter(|u| !u.trim().is_empty());
        Self {
            user_home,
            local_appdata,
            project_root: project_root.map(Path::to_path_buf),
            username,
        }
    }

    /// Replaces all configured and pattern-matched local paths/usernames/hostnames with
    /// standardized placeholders (`<USER_HOME>`, `<LOCALAPPDATA>`, `<PROJECT_ROOT>`, `<WSL_MOUNT>/...`).
    pub fn redact(&self, input: &str) -> String {
        let mut out = input.to_string();

        // 1. Exact known prefixes (most specific first: project_root, local_appdata, user_home)
        if let Some(ref root) = self.project_root {
            out = replace_path_variants(&out, root, "<PROJECT_ROOT>");
        }
        if let Some(ref appdata) = self.local_appdata {
            out = replace_path_variants(&out, appdata, "<LOCALAPPDATA>");
        }
        if let Some(ref home) = self.user_home {
            out = replace_path_variants(&out, home, "<USER_HOME>");
        }

        // 2. Standardized regex sweeps for cross-OS paths, UNC, WSL mounts, and local hostnames
        let p = patterns();
        out = p
            .file_uri_wsl
            .replace_all(&out, "<WSL_MOUNT>/redacted")
            .into_owned();
        out = p
            .wsl_unc
            .replace_all(&out, "<WSL_MOUNT>/redacted")
            .into_owned();
        out = p
            .wsl_mount
            .replace_all(&out, "${p}<WSL_MOUNT>/${rest}")
            .into_owned();
        out = p
            .win_appdata
            .replace_all(&out, "<LOCALAPPDATA>")
            .into_owned();
        out = p
            .win_user_home
            .replace_all(&out, "<USER_HOME>")
            .into_owned();
        out = p
            .win_drive_abs
            .replace_all(&out, "<PROJECT_ROOT>")
            .into_owned();
        out = p.unix_home.replace_all(&out, "<USER_HOME>").into_owned();
        out = p.macos_home.replace_all(&out, "<USER_HOME>").into_owned();
        out = p
            .local_hostname
            .replace_all(&out, "<LOCAL_HOST>")
            .into_owned();

        // 3. Redact explicit username when it appears inside remaining path segments
        if let Some(ref uname) = self.username {
            if uname.len() >= 2 {
                let win_seg = format!("\\{uname}\\");
                let unix_seg = format!("/{uname}/");
                out = out.replace(&win_seg, "\\<USER>\\");
                out = out.replace(&unix_seg, "/<USER>/");
            }
        }

        out
    }
}

fn replace_path_variants(text: &str, path: &Path, placeholder: &str) -> String {
    let raw = path.to_string_lossy();
    if raw.trim().is_empty() || raw.len() < 3 {
        return text.to_string();
    }
    let slash = raw.replace('\\', "/");
    let backslash = raw.replace('/', "\\");
    let mut out = text.replace(raw.as_ref(), placeholder);
    if slash != raw.as_ref() {
        out = out.replace(&slash, placeholder);
    }
    if backslash != raw.as_ref() {
        out = out.replace(&backslash, placeholder);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_redactor_scrubs_all_local_path_forms() {
        let win_appdata = format!("{}:\\{}\\{}\\AppData\\Local", "C", "Users", "operator1");
        let win_proj = format!("{}:\\{}\\Repo\\Sample", "D", "Projects");
        let host_sample = format!("{}-AB12CD", "DESKTOP");
        let unix_home = format!("/{}/operator1", "home");
        let wsl_mnt = format!("/{}/e/work/app", "mnt");
        let wsl_unc = format!("\\\\{}\\kali-linux\\home\\operator1", "wsl.localhost");
        let redactor = PathRedactor {
            user_home: Some(PathBuf::from(&unix_home)),
            local_appdata: Some(PathBuf::from(&win_appdata)),
            project_root: Some(PathBuf::from(&win_proj)),
            username: Some("operator1".to_string()),
        };
        let raw = format!(
            "Home={unix_home}/work Win={win_appdata}\\Handler\\handler.toml Proj={win_proj}\\crates\\core WSL={wsl_mnt} UNC={wsl_unc} Host={host_sample}"
        );
        let cleaned = redactor.redact(&raw);
        assert!(!cleaned.contains("operator1"), "cleaned={cleaned}");
        assert!(!cleaned.contains(&win_appdata), "cleaned={cleaned}");
        assert!(!cleaned.contains(&win_proj), "cleaned={cleaned}");
        assert!(!cleaned.contains(&wsl_mnt), "cleaned={cleaned}");
        assert!(!cleaned.contains("wsl.localhost"), "cleaned={cleaned}");
        assert!(!cleaned.contains(&host_sample), "cleaned={cleaned}");
        assert!(cleaned.contains("<USER_HOME>"));
        assert!(cleaned.contains("<LOCALAPPDATA>"));
        assert!(cleaned.contains("<PROJECT_ROOT>"));
        assert!(cleaned.contains("<WSL_MOUNT>"));
        assert!(cleaned.contains("<LOCAL_HOST>"));
    }
}
