//! Cobalt Strike-style LAN Red Team Collaboration Helpers (Host Teamserver & Peer Operator).
//!
//! Supports:
//! - Auto-detecting local LAN IPv4 address + gateway port (`default 0.0.0.0:6520`)
//! - Unified Create Team (Host) & Join Team (Peer) using real UserProfile nickname & avatar
//! - Shared Team Projects pool (`资源 -> 项目列表` / `已隐藏`) with real-time peer sync
//! - Global Red Team Event Log & invite code rotation

use handler_collab::{
    CollabPeerClient, PublishProjectRequest, TeamEventLogEntry, TeamMeta, TeamRoomStatus,
    TeamSharedProject,
};
use handler_core::{ProjectMode, Workspace};
use serde::{Deserialize, Serialize};
use std::net::UdpSocket;
use std::path::Path;
use tauri::Emitter;

use super::profile::load_user_profile;
use super::DesktopState;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LanEndpointDto {
    pub lan_ip: String,
    pub bind_addr: String,
    pub port: u16,
    pub suggested_connect_addr: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateLanTeamRequest {
    pub team_name: String,
    #[serde(default = "default_team_icon")]
    pub team_icon: String,
    #[serde(default)]
    pub team_description: String,
    #[serde(default)]
    pub workspace_path: Option<String>,
}

fn default_team_icon() -> String {
    "shield".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JoinLanTeamRequest {
    pub host_addr: String,
    pub invite_code: String,
    #[serde(default)]
    pub workspace_path: Option<String>,
}

/// Detects the machine's primary non-loopback LAN IPv4 address without sending any network packets.
pub fn detect_lan_ipv4() -> String {
    if let Ok(sock) = UdpSocket::bind("0.0.0.0:0") {
        if sock.connect("8.8.8.8:80").is_ok() {
            if let Ok(addr) = sock.local_addr() {
                let ip = addr.ip().to_string();
                if !ip.starts_with("127.") && ip != "0.0.0.0" {
                    return ip;
                }
            }
        }
    }
    "127.0.0.1".to_string()
}

impl DesktopState {
    pub fn detect_lan_endpoint(&self) -> LanEndpointDto {
        let lan_ip = detect_lan_ipv4();
        let listen = self
            .gateway_listen
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let port = listen
            .rsplit(':')
            .next()
            .and_then(|p| p.parse::<u16>().ok())
            .unwrap_or(6520);
        LanEndpointDto {
            lan_ip: lan_ip.clone(),
            bind_addr: format!("0.0.0.0:{port}"),
            port,
            suggested_connect_addr: format!("{lan_ip}:{port}"),
        }
    }

    pub async fn create_lan_team(
        &self,
        req: CreateLanTeamRequest,
    ) -> anyhow::Result<TeamRoomStatus> {
        let profile = load_user_profile(&self.handler_home());
        let ws_path = if let Some(ref p) = req.workspace_path {
            if !p.trim().is_empty() {
                std::path::PathBuf::from(p)
            } else {
                self.ensure_default_team_workspace(&req.team_name)?
            }
        } else {
            self.ensure_default_team_workspace(&req.team_name)?
        };
        let ws = Workspace::open(&ws_path)?;
        let lan = self.detect_lan_endpoint();
        *self.peer_client.lock().await = None;

        let _info = self.gateway.collab.open_room_with_meta(
            ws.config().project_slug.clone(),
            ws.root(),
            profile.nickname.clone(),
            profile.avatar_data_url.clone(),
            lan.suggested_connect_addr.clone(),
            req.team_name.clone(),
            req.team_icon.clone(),
            req.team_description.clone(),
        )?;

        // Automatically publish the initial workspace if it's a non-standalone project
        if !ws.config().is_standalone {
            let _ = self.gateway.collab.publish_project(TeamSharedProject {
                slug: ws.config().project_slug.clone(),
                display_name: ws
                    .config()
                    .display_name
                    .clone()
                    .unwrap_or_else(|| ws.config().project_slug.clone()),
                project_mode: ws.config().project_mode.as_str().to_string(),
                path: ws.root().to_string_lossy().to_string(),
                hidden: false,
                published_by: profile.nickname,
                published_at: chrono::Utc::now().to_rfc3339(),
                run_count: 0,
            });
        }

        Ok(self.gateway.collab.status())
    }

    pub async fn join_lan_team(
        &self,
        app: tauri::AppHandle,
        req: JoinLanTeamRequest,
    ) -> anyhow::Result<TeamRoomStatus> {
        let profile = load_user_profile(&self.handler_home());
        let ws_path = if let Some(ref p) = req.workspace_path {
            if !p.trim().is_empty() {
                std::path::PathBuf::from(p)
            } else {
                self.ensure_default_team_workspace("team-peer-mirror")?
            }
        } else {
            self.ensure_default_team_workspace("team-peer-mirror")?
        };
        let _ = Workspace::open(&ws_path)?;
        self.gateway.collab.close_room();

        let client = CollabPeerClient::connect_with_avatar(
            &req.host_addr,
            &req.invite_code,
            &profile.nickname,
            profile.avatar_data_url.clone(),
            ws_path,
        )
        .await?;

        let mut rx = client.subscribe();
        let app_clone = app.clone();
        tokio::spawn(async move {
            while let Ok(env) = rx.recv().await {
                let _ = app_clone.emit("handler://team-event", &env);
            }
        });

        let meta = client.current_team_meta();
        let status = TeamRoomStatus {
            active: true,
            room_id: Some(client.room_id.clone()),
            project_slug: Some(client.project_slug.clone()),
            listen_addr: Some(client.host_http_base.clone()),
            invite_code: Some(req.invite_code.to_uppercase()),
            host_name: meta.as_ref().map(|m| m.owner_name.clone()),
            current_seq: 0,
            members: client.current_members(),
            claims: client.current_claims(),
            team_name: meta.as_ref().map(|m| m.team_name.clone()),
            team_icon: meta.as_ref().map(|m| m.team_icon.clone()),
            team_description: meta.as_ref().map(|m| m.team_description.clone()),
            owner_name: meta.as_ref().map(|m| m.owner_name.clone()),
            created_at: meta.as_ref().map(|m| m.created_at.clone()),
            is_host: false,
            shared_projects: client.current_shared_projects(),
            event_log: client.current_event_log(),
        };
        *self.peer_client.lock().await = Some(client);
        Ok(status)
    }

    pub async fn reset_team_invite_code(&self) -> anyhow::Result<TeamRoomStatus> {
        let _ = self.gateway.collab.reset_invite_code()?;
        Ok(self.gateway.collab.status())
    }

    pub async fn update_team_meta(
        &self,
        team_name: Option<String>,
        team_icon: Option<String>,
        team_description: Option<String>,
    ) -> anyhow::Result<TeamMeta> {
        Ok(self
            .gateway
            .collab
            .update_team_meta(team_name, team_icon, team_description)?)
    }

    pub async fn publish_project_to_team(
        &self,
        workspace_path: &Path,
    ) -> anyhow::Result<TeamSharedProject> {
        let profile = load_user_profile(&self.handler_home());
        let ws = Workspace::open(workspace_path)?;
        let slug = ws.config().project_slug.clone();
        let display_name = ws
            .config()
            .display_name
            .clone()
            .unwrap_or_else(|| slug.clone());
        let mode = ws.config().project_mode.as_str().to_string();
        let path_str = ws.root().to_string_lossy().to_string();

        if self.gateway.collab.is_room_open() {
            return Ok(self.gateway.collab.publish_project(TeamSharedProject {
                slug,
                display_name,
                project_mode: mode,
                path: path_str,
                hidden: false,
                published_by: profile.nickname,
                published_at: chrono::Utc::now().to_rfc3339(),
                run_count: 0,
            })?);
        }
        if let Some(peer) = self.peer_client.lock().await.clone() {
            return Ok(peer
                .publish_project(PublishProjectRequest {
                    slug,
                    display_name,
                    project_mode: mode,
                    path: path_str,
                    run_count: 0,
                })
                .await?);
        }
        anyhow::bail!("当前未加入或创建局域网团队空间")
    }

    pub async fn create_team_project(
        &self,
        display_name: &str,
        project_mode: &str,
    ) -> anyhow::Result<TeamSharedProject> {
        let mode = match project_mode.trim().to_ascii_lowercase().as_str() {
            "src" => ProjectMode::Src,
            "ctf" => ProjectMode::Ctf,
            "audit" => ProjectMode::Audit,
            _ => ProjectMode::Pentest,
        };
        let slug = Workspace::sanitize_task_folder_name(display_name);
        let team_root = self.handler_home().join("team_projects");
        std::fs::create_dir_all(&team_root)?;
        let ws_dir = team_root.join(&slug);
        let mut ws = Workspace::open(&ws_dir).or_else(|_| Workspace::init(&ws_dir, &slug))?;
        let _ = ws.set_project_mode(mode);
        let _ = self.rename_workspace(ws.root(), display_name);
        self.publish_project_to_team(ws.root()).await
    }

    pub async fn set_team_project_hidden(&self, slug: &str, hidden: bool) -> anyhow::Result<bool> {
        let profile = load_user_profile(&self.handler_home());
        if self.gateway.collab.is_room_open() {
            return Ok(self
                .gateway
                .collab
                .set_project_hidden(slug, hidden, &profile.nickname)?);
        }
        if let Some(peer) = self.peer_client.lock().await.clone() {
            return Ok(peer.set_project_hidden(slug, hidden).await?);
        }
        Ok(false)
    }

    pub async fn list_team_projects(&self) -> Vec<TeamSharedProject> {
        if self.gateway.collab.is_room_open() {
            return self.gateway.collab.list_shared_projects();
        }
        if let Some(peer) = self.peer_client.lock().await.clone() {
            return peer.current_shared_projects();
        }
        Vec::new()
    }

    pub async fn list_team_event_log(&self) -> Vec<TeamEventLogEntry> {
        if self.gateway.collab.is_room_open() {
            return self.gateway.collab.list_event_log();
        }
        if let Some(peer) = self.peer_client.lock().await.clone() {
            return peer.current_event_log();
        }
        Vec::new()
    }

    fn ensure_default_team_workspace(&self, label: &str) -> anyhow::Result<std::path::PathBuf> {
        let slug = Workspace::sanitize_task_folder_name(label);
        let team_root = self.handler_home().join("team_rooms");
        std::fs::create_dir_all(&team_root)?;
        let ws_dir = team_root.join(&slug);
        if Workspace::open(&ws_dir).is_err() {
            let _ = Workspace::init(&ws_dir, &slug)?;
        }
        Ok(ws_dir)
    }
}
