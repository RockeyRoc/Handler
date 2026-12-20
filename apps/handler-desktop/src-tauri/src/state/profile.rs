//! User Profile persistence (`~/.handler/profile/profile.json` & `~/.handler/profile/avatar.png`).
//!
//! Eliminates all hardcoded `"Captain"` / `"Rockey"` defaults across Welcome greetings,
//! Host Recent Activity, Project creator badges, Chat user avatars, and LAN Red Team Operator identity.

use base64::engine::general_purpose::STANDARD as B64_STANDARD;
use base64::Engine;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserProfileDto {
    pub nickname: String,
    #[serde(default)]
    pub avatar_data_url: Option<String>,
    #[serde(default)]
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ProfileDiskJson {
    nickname: String,
    #[serde(default)]
    has_avatar: bool,
    #[serde(default)]
    updated_at: String,
}

fn default_operator_nickname() -> String {
    std::env::var("USERNAME")
        .or_else(|_| std::env::var("USER"))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Operator".to_string())
}

fn profile_dir(handler_home: &Path) -> PathBuf {
    handler_home.join("profile")
}

fn profile_json_path(handler_home: &Path) -> PathBuf {
    profile_dir(handler_home).join("profile.json")
}

fn avatar_png_path(handler_home: &Path) -> PathBuf {
    profile_dir(handler_home).join("avatar.png")
}

pub fn load_user_profile(handler_home: &Path) -> UserProfileDto {
    let json_path = profile_json_path(handler_home);
    let png_path = avatar_png_path(handler_home);

    let disk: Option<ProfileDiskJson> = fs::read_to_string(&json_path)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok());

    let nickname = disk
        .as_ref()
        .map(|d| d.nickname.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(default_operator_nickname);

    let avatar_data_url = if png_path.exists() {
        fs::read(&png_path)
            .ok()
            .filter(|b| !b.is_empty())
            .map(|bytes| format!("data:image/png;base64,{}", B64_STANDARD.encode(&bytes)))
    } else {
        None
    };

    UserProfileDto {
        nickname,
        avatar_data_url,
        updated_at: disk
            .map(|d| d.updated_at)
            .unwrap_or_else(|| chrono::Utc::now().to_rfc3339()),
    }
}

pub fn save_user_profile(
    handler_home: &Path,
    nickname: &str,
    avatar_data_url: Option<String>,
) -> anyhow::Result<UserProfileDto> {
    let dir = profile_dir(handler_home);
    fs::create_dir_all(&dir)?;

    let clean_name = nickname.trim();
    let final_name = if clean_name.is_empty() {
        default_operator_nickname()
    } else {
        clean_name.chars().take(48).collect()
    };

    let png_path = avatar_png_path(handler_home);
    let mut final_avatar_url: Option<String> = None;

    if let Some(raw_url) = avatar_data_url {
        let trimmed = raw_url.trim();
        if trimmed.is_empty() {
            if png_path.exists() {
                let _ = fs::remove_file(&png_path);
            }
        } else {
            let b64_part = trimmed
                .split_once("base64,")
                .map(|(_, b)| b)
                .unwrap_or(trimmed);
            let bytes = B64_STANDARD
                .decode(b64_part)
                .map_err(|e| anyhow::anyhow!("头像 PNG Base64 解码失败: {e}"))?;
            if bytes.len() > 2 * 1024 * 1024 {
                anyhow::bail!("头像图片过大（上限 2MB）");
            }
            fs::write(&png_path, &bytes)?;
            final_avatar_url = Some(format!(
                "data:image/png;base64,{}",
                B64_STANDARD.encode(&bytes)
            ));
        }
    } else if png_path.exists() {
        if let Ok(bytes) = fs::read(&png_path) {
            if !bytes.is_empty() {
                final_avatar_url = Some(format!(
                    "data:image/png;base64,{}",
                    B64_STANDARD.encode(&bytes)
                ));
            }
        }
    }

    let updated_at = chrono::Utc::now().to_rfc3339();
    let disk = ProfileDiskJson {
        nickname: final_name.clone(),
        has_avatar: final_avatar_url.is_some(),
        updated_at: updated_at.clone(),
    };
    fs::write(
        profile_json_path(handler_home),
        serde_json::to_string_pretty(&disk)?,
    )?;

    Ok(UserProfileDto {
        nickname: final_name,
        avatar_data_url: final_avatar_url,
        updated_at,
    })
}
