use crate::error::{RunnerError, RunnerResult};

/// Converts a Windows path (e.g. `C:\Workspaces\Handler` or `\\wsl.localhost\kali-linux\home\kali`)
/// into its corresponding WSL2 Linux path.
pub fn win_to_wsl_path(win_path: &str) -> RunnerResult<String> {
    let trimmed = win_path.trim();
    if trimmed.is_empty() {
        return Err(RunnerError::PathConversionFailed(win_path.to_string()));
    }

    // Already a POSIX path.
    if trimmed.starts_with('/') {
        return Ok(trimmed.to_string());
    }

    let cleaned = trimmed.strip_prefix(r"\\?\").unwrap_or(trimmed);
    let normalized = cleaned.replace('\\', "/");

    // UNC WSL network path: //wsl.localhost/<distro>/... or //wsl$/<distro>/...
    for prefix in ["//wsl.localhost/", "//wsl$/"] {
        if let Some(rest) = strip_ascii_prefix_ignore_case(&normalized, prefix) {
            let mut parts = rest.splitn(2, '/');
            let _distro = parts.next().unwrap_or("");
            let sub = parts.next().unwrap_or("");
            return if sub.is_empty() {
                Ok("/".to_string())
            } else {
                Ok(format!("/{}", sub.trim_start_matches('/')))
            };
        }
    }

    // Drive letter path: `C:/Workspaces/...` -> `/mnt/c/Workspaces/...`
    let bytes = normalized.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        let drive = (bytes[0] as char).to_ascii_lowercase();
        let tail = normalized[2..].trim_start_matches('/');
        return if tail.is_empty() {
            Ok(format!("/mnt/{drive}"))
        } else {
            Ok(format!("/mnt/{drive}/{tail}"))
        };
    }

    Err(RunnerError::PathConversionFailed(win_path.to_string()))
}

/// Converts a WSL2 Linux path into a Windows path usable on the host.
pub fn wsl_to_win_path(wsl_path: &str, distro: &str) -> RunnerResult<String> {
    let trimmed = wsl_path.trim();
    if trimmed.is_empty() {
        return Err(RunnerError::PathConversionFailed(wsl_path.to_string()));
    }

    // Already a Windows drive path or UNC path.
    let bytes = trimmed.as_bytes();
    if (bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
        || trimmed.starts_with(r"\\")
    {
        return Ok(trimmed.replace('/', "\\"));
    }

    if !trimmed.starts_with('/') {
        return Err(RunnerError::PathConversionFailed(wsl_path.to_string()));
    }

    if let Some(rest) = trimmed.strip_prefix("/mnt/") {
        let mut parts = rest.splitn(2, '/');
        let drive_part = parts.next().unwrap_or("");
        if drive_part.len() == 1 && drive_part.as_bytes()[0].is_ascii_alphabetic() {
            let drive = drive_part.to_ascii_uppercase();
            let tail = parts.next().unwrap_or("").replace('/', "\\");
            return if tail.is_empty() {
                Ok(format!("{drive}:\\"))
            } else {
                Ok(format!("{drive}:\\{tail}"))
            };
        }
    }

    let distro_clean = if distro.trim().is_empty() {
        "kali-linux"
    } else {
        distro.trim()
    };
    let tail = trimmed.trim_start_matches('/').replace('/', "\\");
    if tail.is_empty() {
        Ok(format!(r"\\wsl.localhost\{distro_clean}\"))
    } else {
        Ok(format!(r"\\wsl.localhost\{distro_clean}\{tail}"))
    }
}

fn strip_ascii_prefix_ignore_case<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    if s.len() < prefix.len() {
        return None;
    }
    let head = &s[..prefix.len()];
    if head.eq_ignore_ascii_case(prefix) {
        Some(&s[prefix.len()..])
    } else {
        None
    }
}
