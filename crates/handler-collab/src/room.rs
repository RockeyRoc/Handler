use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use chrono::Utc;
use dashmap::DashMap;
use handler_core::{GraphEdge, GraphNode, RunRecord, Verdict, Workspace};
use handler_store::GraphStore;
use tokio::sync::broadcast;
use uuid::Uuid;

use crate::error::{CollabError, CollabResult};
use crate::protocol::{
    JoinRoomResponse, NodeClaimLock, PeerClientMessage, RoomHostInfo, TeamEventLogEntry,
    TeamMember, TeamMeta, TeamRoomStatus, TeamSharedProject, TeamSyncEnvelope, TeamSyncEvent,
};

const MAX_EVENT_LOG: usize = 2048;

#[derive(Debug, Clone)]
struct ActiveRoomMeta {
    room_id: String,
    project_slug: String,
    workspace_path: PathBuf,
    listen_addr: String,
    invite_code: String,
    host_name: String,
    team_name: String,
    team_icon: String,
    team_description: String,
    created_at: String,
}

/// Authoritative Host-side LAN collaboration hub backed by the Host's project SQLite `GraphStore`.
pub struct CollabHub {
    room: Mutex<Option<ActiveRoomMeta>>,
    seq: AtomicU64,
    tokens: DashMap<String, TeamMember>,
    claims: DashMap<String, NodeClaimLock>,
    artifacts: DashMap<String, PathBuf>,
    shared_projects: DashMap<String, TeamSharedProject>,
    red_team_log: Mutex<VecDeque<TeamEventLogEntry>>,
    event_log: Mutex<VecDeque<TeamSyncEnvelope>>,
    tx: broadcast::Sender<TeamSyncEnvelope>,
}

impl Default for CollabHub {
    fn default() -> Self {
        Self::new()
    }
}

impl CollabHub {
    pub fn new() -> Self {
        let (tx, _) = broadcast::channel(512);
        Self {
            room: Mutex::new(None),
            seq: AtomicU64::new(0),
            tokens: DashMap::new(),
            claims: DashMap::new(),
            artifacts: DashMap::new(),
            shared_projects: DashMap::new(),
            red_team_log: Mutex::new(VecDeque::with_capacity(256)),
            event_log: Mutex::new(VecDeque::with_capacity(256)),
            tx,
        }
    }

    pub fn is_room_open(&self) -> bool {
        self.room.lock().unwrap_or_else(|e| e.into_inner()).is_some()
    }

    pub fn subscribe(&self) -> broadcast::Receiver<TeamSyncEnvelope> {
        self.tx.subscribe()
    }

    /// Opens a LAN collaboration room on the Host machine and generates a 6-character invite code.
    pub fn open_room(
        &self,
        project_slug: impl Into<String>,
        workspace_path: impl AsRef<Path>,
        host_name: impl Into<String>,
        listen_addr: impl Into<String>,
    ) -> CollabResult<RoomHostInfo> {
        let slug = project_slug.into();
        self.open_room_with_meta(
            slug.clone(),
            workspace_path,
            host_name,
            None,
            listen_addr,
            slug,
            "shield".to_string(),
            String::new(),
        )
    }

    /// Opens a LAN Red Team Host room with full Cobalt Strike-style metadata & owner avatar.
    #[allow(clippy::too_many_arguments)]
    pub fn open_room_with_meta(
        &self,
        project_slug: impl Into<String>,
        workspace_path: impl AsRef<Path>,
        host_name: impl Into<String>,
        host_avatar: Option<String>,
        listen_addr: impl Into<String>,
        team_name: impl Into<String>,
        team_icon: impl Into<String>,
        team_description: impl Into<String>,
    ) -> CollabResult<RoomHostInfo> {
        let ws = Workspace::open(workspace_path.as_ref()).map_err(|e| {
            CollabError::InvalidRequest(format!("invalid workspace for team room: {e}"))
        })?;
        let _ = GraphStore::open(&ws.graph_db_path())?;

        let room_id = format!("room_{}", &Uuid::new_v4().simple().to_string()[..10]);
        let invite_code = generate_invite_code();
        let host_token = format!("htok_{}", Uuid::new_v4().simple());
        let host_name = host_name.into();
        let listen_addr = listen_addr.into();
        let project_slug = project_slug.into();
        let team_name = team_name.into();
        let team_icon = team_icon.into();
        let team_description = team_description.into();
        let created_at = Utc::now().to_rfc3339();

        self.tokens.clear();
        self.claims.clear();
        self.artifacts.clear();
        self.shared_projects.clear();
        self.seq.store(0, Ordering::SeqCst);
        self.event_log
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        self.red_team_log
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();

        let host_member = TeamMember {
            member_id: format!("mem_{}", &Uuid::new_v4().simple().to_string()[..8]),
            name: host_name.clone(),
            role: "host".to_string(),
            joined_at: created_at.clone(),
            avatar_data_url: host_avatar,
            online: true,
        };
        self.tokens.insert(host_token.clone(), host_member);

        let meta = ActiveRoomMeta {
            room_id: room_id.clone(),
            project_slug: project_slug.clone(),
            workspace_path: ws.root().to_path_buf(),
            listen_addr: listen_addr.clone(),
            invite_code: invite_code.clone(),
            host_name: host_name.clone(),
            team_name: if team_name.trim().is_empty() {
                "Red Team".to_string()
            } else {
                team_name.trim().to_string()
            },
            team_icon: if team_icon.trim().is_empty() {
                "shield".to_string()
            } else {
                team_icon.trim().to_string()
            },
            team_description: team_description.trim().to_string(),
            created_at: created_at.clone(),
        };
        *self.room.lock().unwrap_or_else(|e| e.into_inner()) = Some(meta.clone());

        self.index_workspace_artifacts(ws.root());
        let _ = self.append_red_team_log(
            &host_name,
            "team",
            &format!("Created LAN Teamserver `{}` at {}", meta.team_name, listen_addr),
        );

        Ok(RoomHostInfo {
            room_id,
            project_slug,
            listen_addr,
            invite_code,
            host_token,
            host_name,
        })
    }

    pub fn close_room(&self) {
        if let Some(meta) = self.room.lock().unwrap_or_else(|e| e.into_inner()).take() {
            self.append_and_broadcast(
                &meta.room_id,
                &meta.host_name,
                TeamSyncEvent::TeamDissolved {
                    reason: "Host dissolved the team room".to_string(),
                },
            );
        }
        self.tokens.clear();
        self.claims.clear();
        self.artifacts.clear();
        self.shared_projects.clear();
        self.event_log
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        self.red_team_log
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }

    /// Resets the dynamic 6-character invite code on the Host room.
    pub fn reset_invite_code(&self) -> CollabResult<String> {
        let mut guard = self.room.lock().unwrap_or_else(|e| e.into_inner());
        let meta = guard.as_mut().ok_or(CollabError::RoomClosed)?;
        let next_code = generate_invite_code();
        meta.invite_code = next_code.clone();
        let host_name = meta.host_name.clone();
        drop(guard);
        let _ = self.append_red_team_log(&host_name, "security", "Rotated 6-char LAN invite code");
        Ok(next_code)
    }

    /// Updates team display metadata (name, icon, description) and broadcasts to LAN peers.
    pub fn update_team_meta(
        &self,
        team_name: Option<String>,
        team_icon: Option<String>,
        team_description: Option<String>,
    ) -> CollabResult<TeamMeta> {
        let mut guard = self.room.lock().unwrap_or_else(|e| e.into_inner());
        let meta = guard.as_mut().ok_or(CollabError::RoomClosed)?;
        if let Some(n) = team_name {
            if !n.trim().is_empty() {
                meta.team_name = n.trim().to_string();
            }
        }
        if let Some(i) = team_icon {
            if !i.trim().is_empty() {
                meta.team_icon = i.trim().to_string();
            }
        }
        if let Some(d) = team_description {
            meta.team_description = d.trim().to_string();
        }
        let room_id = meta.room_id.clone();
        let actor = meta.host_name.clone();
        let dto = TeamMeta {
            team_name: meta.team_name.clone(),
            team_icon: meta.team_icon.clone(),
            team_description: meta.team_description.clone(),
            owner_name: meta.host_name.clone(),
            created_at: meta.created_at.clone(),
        };
        drop(guard);
        self.append_and_broadcast(&room_id, &actor, TeamSyncEvent::TeamMetaUpdated { meta: dto.clone() });
        Ok(dto)
    }

    /// Publishes or updates a shared project in the team resource pool and broadcasts to all LAN peers.
    pub fn publish_project(&self, project: TeamSharedProject) -> CollabResult<TeamSharedProject> {
        let meta = self
            .room
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .ok_or(CollabError::RoomClosed)?;
        self.shared_projects.insert(project.slug.clone(), project.clone());
        self.append_and_broadcast(
            &meta.room_id,
            &project.published_by,
            TeamSyncEvent::ProjectPublished {
                project: project.clone(),
            },
        );
        let _ = self.append_red_team_log(
            &project.published_by,
            "project",
            &format!("Published shared project `{}` ({})", project.display_name, project.project_mode),
        );
        Ok(project)
    }

    /// Toggles hidden/archived state of a shared team project and broadcasts to LAN peers.
    pub fn set_project_hidden(&self, slug: &str, hidden: bool, actor: &str) -> CollabResult<bool> {
        let meta = self
            .room
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .ok_or(CollabError::RoomClosed)?;
        if let Some(mut entry) = self.shared_projects.get_mut(slug) {
            entry.hidden = hidden;
            drop(entry);
            self.append_and_broadcast(
                &meta.room_id,
                actor,
                TeamSyncEvent::ProjectHiddenUpdated {
                    slug: slug.to_string(),
                    hidden,
                },
            );
            Ok(true)
        } else {
            Ok(false)
        }
    }

    pub fn list_shared_projects(&self) -> Vec<TeamSharedProject> {
        let mut items: Vec<TeamSharedProject> =
            self.shared_projects.iter().map(|e| e.value().clone()).collect();
        items.sort_by(|a, b| a.display_name.cmp(&b.display_name));
        items
    }

    pub fn append_red_team_log(
        &self,
        actor: &str,
        category: &str,
        message: &str,
    ) -> CollabResult<TeamEventLogEntry> {
        let meta = self
            .room
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .ok_or(CollabError::RoomClosed)?;
        let seq = self.seq.fetch_add(1, Ordering::SeqCst) + 1;
        let entry = TeamEventLogEntry {
            seq,
            timestamp: Utc::now().to_rfc3339(),
            actor: actor.to_string(),
            category: category.to_string(),
            message: message.to_string(),
        };
        {
            let mut log = self.red_team_log.lock().unwrap_or_else(|e| e.into_inner());
            if log.len() >= 512 {
                log.pop_front();
            }
            log.push_back(entry.clone());
        }
        self.append_and_broadcast(
            &meta.room_id,
            actor,
            TeamSyncEvent::TeamEventLogged {
                entry: entry.clone(),
            },
        );
        Ok(entry)
    }

    pub fn list_event_log(&self) -> Vec<TeamEventLogEntry> {
        self.red_team_log
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .cloned()
            .collect()
    }

    pub fn status(&self) -> TeamRoomStatus {
        let guard = self.room.lock().unwrap_or_else(|e| e.into_inner());
        let Some(ref meta) = *guard else {
            return TeamRoomStatus {
                active: false,
                room_id: None,
                project_slug: None,
                listen_addr: None,
                invite_code: None,
                host_name: None,
                current_seq: 0,
                members: Vec::new(),
                claims: Vec::new(),
                team_name: None,
                team_icon: None,
                team_description: None,
                owner_name: None,
                created_at: None,
                is_host: false,
                shared_projects: Vec::new(),
                event_log: Vec::new(),
            };
        };

        TeamRoomStatus {
            active: true,
            room_id: Some(meta.room_id.clone()),
            project_slug: Some(meta.project_slug.clone()),
            listen_addr: Some(meta.listen_addr.clone()),
            invite_code: Some(meta.invite_code.clone()),
            host_name: Some(meta.host_name.clone()),
            current_seq: self.seq.load(Ordering::SeqCst),
            members: self.tokens.iter().map(|e| e.value().clone()).collect(),
            claims: self.claims.iter().map(|e| e.value().clone()).collect(),
            team_name: Some(meta.team_name.clone()),
            team_icon: Some(meta.team_icon.clone()),
            team_description: Some(meta.team_description.clone()),
            owner_name: Some(meta.host_name.clone()),
            created_at: Some(meta.created_at.clone()),
            is_host: true,
            shared_projects: self.list_shared_projects(),
            event_log: self.list_event_log(),
        }
    }

    /// Exchanges a valid 6-character invite code for a session token.
    pub fn join_with_invite(
        &self,
        invite_code: &str,
        member_name: &str,
    ) -> CollabResult<JoinRoomResponse> {
        self.join_with_invite_and_avatar(invite_code, member_name, None)
    }

    /// Exchanges invite code + profile avatar for a Peer session token.
    pub fn join_with_invite_and_avatar(
        &self,
        invite_code: &str,
        member_name: &str,
        avatar_data_url: Option<String>,
    ) -> CollabResult<JoinRoomResponse> {
        let meta = self
            .room
            .lock()
            .unwrap()
            .clone()
            .ok_or(CollabError::RoomClosed)?;

        if !invite_code.trim().eq_ignore_ascii_case(&meta.invite_code) {
            return Err(CollabError::Unauthorized);
        }
        let clean_name = member_name.trim();
        if clean_name.is_empty() {
            return Err(CollabError::InvalidRequest(
                "member_name cannot be empty".to_string(),
            ));
        }

        let member = TeamMember {
            member_id: format!("mem_{}", &Uuid::new_v4().simple().to_string()[..8]),
            name: clean_name.to_string(),
            role: "peer".to_string(),
            joined_at: Utc::now().to_rfc3339(),
            avatar_data_url,
            online: true,
        };
        let session_token = format!("ptok_{}", Uuid::new_v4().simple());
        self.tokens.insert(session_token.clone(), member.clone());

        self.append_and_broadcast(
            &meta.room_id,
            clean_name,
            TeamSyncEvent::MemberJoined {
                member: member.clone(),
            },
        );
        let _ = self.append_red_team_log(clean_name, "member", "Joined LAN Red Team room");

        Ok(JoinRoomResponse {
            room_id: meta.room_id,
            project_slug: meta.project_slug,
            session_token,
            member_id: member.member_id,
            current_seq: self.seq.load(Ordering::SeqCst),
            members: self.tokens.iter().map(|e| e.value().clone()).collect(),
            claims: self.claims.iter().map(|e| e.value().clone()).collect(),
            team_meta: Some(TeamMeta {
                team_name: meta.team_name,
                team_icon: meta.team_icon,
                team_description: meta.team_description,
                owner_name: meta.host_name,
                created_at: meta.created_at,
            }),
            shared_projects: self.list_shared_projects(),
            event_log: self.list_event_log(),
        })
    }

    pub fn authenticate_token(&self, token: &str) -> CollabResult<TeamMember> {
        if !self.is_room_open() {
            return Err(CollabError::RoomClosed);
        }
        self.tokens
            .get(token.trim())
            .map(|entry| entry.value().clone())
            .ok_or(CollabError::Unauthorized)
    }

    pub fn build_snapshot_envelope(&self) -> CollabResult<TeamSyncEnvelope> {
        let meta = self
            .room
            .lock()
            .unwrap()
            .clone()
            .ok_or(CollabError::RoomClosed)?;
        let store = self.open_host_store(&meta.workspace_path)?;
        let runs = store.list_runs()?;
        let mut nodes = Vec::new();
        let mut edges = Vec::new();
        for r in &runs {
            nodes.extend(store.list_nodes(&r.id)?);
            edges.extend(store.list_edges(&r.id)?);
        }

        Ok(TeamSyncEnvelope {
            seq: self.seq.load(Ordering::SeqCst),
            room_id: meta.room_id,
            actor: meta.host_name,
            timestamp: Utc::now().to_rfc3339(),
            event: TeamSyncEvent::Snapshot {
                runs,
                nodes,
                edges,
                claims: self.claims.iter().map(|e| e.value().clone()).collect(),
                members: self.tokens.iter().map(|e| e.value().clone()).collect(),
            },
        })
    }

    pub fn events_since(&self, since_seq: u64) -> Vec<TeamSyncEnvelope> {
        let log = self.event_log.lock().unwrap_or_else(|e| e.into_inner());
        log.iter()
            .filter(|e| e.seq > since_seq)
            .cloned()
            .collect()
    }

    /// Atomically claims a graph node/branch for `member_name`, rejecting conflicts if already held by someone else.
    pub fn claim_node(&self, node_id: &str, member_name: &str) -> CollabResult<NodeClaimLock> {
        let meta = self
            .room
            .lock()
            .unwrap()
            .clone()
            .ok_or(CollabError::RoomClosed)?;
        let clean_node = node_id.trim();
        let clean_member = member_name.trim();
        if clean_node.is_empty() || clean_member.is_empty() {
            return Err(CollabError::InvalidRequest(
                "node_id and member_name are required".to_string(),
            ));
        }

        if let Some(existing) = self.claims.get(clean_node) {
            if existing.member_name != clean_member {
                return Err(CollabError::ClaimConflict {
                    node_id: clean_node.to_string(),
                    holder: existing.member_name.clone(),
                });
            }
            return Ok(existing.value().clone());
        }

        let lock = NodeClaimLock {
            node_id: clean_node.to_string(),
            member_name: clean_member.to_string(),
            locked_at: Utc::now().to_rfc3339(),
        };
        self.claims.insert(clean_node.to_string(), lock.clone());

        self.append_and_broadcast(
            &meta.room_id,
            clean_member,
            TeamSyncEvent::ClaimLocked {
                node_id: lock.node_id.clone(),
                member_name: lock.member_name.clone(),
                locked_at: lock.locked_at.clone(),
            },
        );
        Ok(lock)
    }

    pub fn release_node(&self, node_id: &str, member_name: &str) -> CollabResult<bool> {
        let meta = self
            .room
            .lock()
            .unwrap()
            .clone()
            .ok_or(CollabError::RoomClosed)?;
        let clean_node = node_id.trim();
        if let Some(existing) = self.claims.get(clean_node) {
            if existing.member_name != member_name && member_name != meta.host_name {
                return Err(CollabError::ClaimConflict {
                    node_id: clean_node.to_string(),
                    holder: existing.member_name.clone(),
                });
            }
        }
        let removed = self.claims.remove(clean_node).is_some();
        if removed {
            self.append_and_broadcast(
                &meta.room_id,
                member_name,
                TeamSyncEvent::ClaimReleased {
                    node_id: clean_node.to_string(),
                    member_name: member_name.to_string(),
                },
            );
        }
        Ok(removed)
    }

    pub fn publish_run(&self, actor: &str, run: &RunRecord) -> CollabResult<TeamSyncEnvelope> {
        let meta = self
            .room
            .lock()
            .unwrap()
            .clone()
            .ok_or(CollabError::RoomClosed)?;
        let store = self.open_host_store(&meta.workspace_path)?;
        if store.get_run(&run.id).is_err() {
            store.create_run(run)?;
        }
        Ok(self.append_and_broadcast(
            &meta.room_id,
            actor,
            TeamSyncEvent::RunUpserted { run: run.clone() },
        ))
    }

    pub fn publish_node(&self, actor: &str, node: &GraphNode) -> CollabResult<TeamSyncEnvelope> {
        let meta = self
            .room
            .lock()
            .unwrap()
            .clone()
            .ok_or(CollabError::RoomClosed)?;
        let store = self.open_host_store(&meta.workspace_path)?;
        self.ensure_run_exists(&store, &node.run_id, actor)?;
        if store.get_node(&node.id).is_err() {
            store.insert_node(node)?;
        }
        if let Some(ref ev_path) = node.evidence_path {
            self.register_artifact_path(ev_path, &meta.workspace_path);
        }
        Ok(self.append_and_broadcast(
            &meta.room_id,
            actor,
            TeamSyncEvent::NodeUpserted { node: node.clone() },
        ))
    }

    pub fn publish_edge(&self, actor: &str, edge: &GraphEdge) -> CollabResult<TeamSyncEnvelope> {
        let meta = self
            .room
            .lock()
            .unwrap()
            .clone()
            .ok_or(CollabError::RoomClosed)?;
        let store = self.open_host_store(&meta.workspace_path)?;
        self.ensure_run_exists(&store, &edge.run_id, actor)?;
        let existing_edges = store.list_edges(&edge.run_id)?;
        if !existing_edges.iter().any(|e| e.id == edge.id) {
            store.insert_edge(edge)?;
        }
        Ok(self.append_and_broadcast(
            &meta.room_id,
            actor,
            TeamSyncEvent::EdgeInserted { edge: edge.clone() },
        ))
    }

    pub fn publish_revision(
        &self,
        actor: &str,
        node_id: &str,
        verdict: &Verdict,
        reason: &str,
    ) -> CollabResult<TeamSyncEnvelope> {
        let meta = self
            .room
            .lock()
            .unwrap()
            .clone()
            .ok_or(CollabError::RoomClosed)?;
        let store = self.open_host_store(&meta.workspace_path)?;
        let stale_node_ids = store.revise_node_and_propagate(node_id, verdict, reason)?;
        let updated = store.get_node(node_id)?;

        self.append_and_broadcast(
            &meta.room_id,
            actor,
            TeamSyncEvent::VerdictUpdated {
                run_id: updated.run_id.clone(),
                node_id: node_id.to_string(),
                verdict: verdict.clone(),
            },
        );
        Ok(self.append_and_broadcast(
            &meta.room_id,
            actor,
            TeamSyncEvent::NodeRevisedStale {
                run_id: updated.run_id,
                root_node_id: node_id.to_string(),
                new_revision: updated.revision,
                stale_node_ids,
                reason: reason.to_string(),
            },
        ))
    }

    pub fn handle_peer_message(
        &self,
        member: &TeamMember,
        msg: PeerClientMessage,
    ) -> CollabResult<Option<TeamSyncEnvelope>> {
        match msg {
            PeerClientMessage::PushRun { run } => {
                let env = self.publish_run(&member.name, &run)?;
                Ok(Some(env))
            }
            PeerClientMessage::PushNode { node } => {
                let env = self.publish_node(&member.name, &node)?;
                Ok(Some(env))
            }
            PeerClientMessage::PushEdge { edge } => {
                let env = self.publish_edge(&member.name, &edge)?;
                Ok(Some(env))
            }
            PeerClientMessage::ReviseNode {
                node_id,
                verdict,
                reason,
            } => {
                let env = self.publish_revision(&member.name, &node_id, &verdict, &reason)?;
                Ok(Some(env))
            }
            PeerClientMessage::ClaimNode { node_id } => {
                self.claim_node(&node_id, &member.name)?;
                Ok(None)
            }
            PeerClientMessage::ReleaseNode { node_id } => {
                self.release_node(&node_id, &member.name)?;
                Ok(None)
            }
            PeerClientMessage::ShareArtifactSummary {
                artifact_id,
                run_id,
                node_id,
                title,
                summary,
                byte_len,
            } => {
                let meta = self
                    .room
                    .lock()
                    .unwrap()
                    .clone()
                    .ok_or(CollabError::RoomClosed)?;
                let env = self.append_and_broadcast(
                    &meta.room_id,
                    &member.name,
                    TeamSyncEvent::ArtifactSummaryShared {
                        artifact_id,
                        run_id,
                        node_id,
                        title,
                        summary,
                        byte_len,
                    },
                );
                Ok(Some(env))
            }
            PeerClientMessage::SyncSince { .. } => Ok(None),
        }
    }

    /// Registers an artifact file by a safe deterministic ID and returns that ID.
    pub fn register_artifact_file(&self, path: &Path) -> Option<String> {
        if !path.is_file() {
            return None;
        }
        let id = path
            .file_name()
            .and_then(|n| n.to_str())
            .map(sanitize_artifact_id)
            .filter(|s| !s.is_empty())?;
        self.artifacts.insert(id.clone(), path.to_path_buf());
        Some(id)
    }

    /// Streams raw artifact content on demand for `GET /v1/team/artifacts/<id>`.
    pub fn read_artifact_bytes(&self, artifact_id: &str) -> CollabResult<(String, Vec<u8>)> {
        let meta = self
            .room
            .lock()
            .unwrap()
            .clone()
            .ok_or(CollabError::RoomClosed)?;

        let clean_id = sanitize_artifact_id(artifact_id);
        if let Some(entry) = self.artifacts.get(&clean_id) {
            if entry.value().is_file() {
                let bytes = fs::read(entry.value()).map_err(|source| CollabError::Io {
                    path: entry.value().clone(),
                    source,
                })?;
                return Ok((clean_id, bytes));
            }
        }

        // Fallback recursive search inside workspace artifacts/ & reports/
        self.index_workspace_artifacts(&meta.workspace_path);
        if let Some(entry) = self.artifacts.get(&clean_id) {
            if entry.value().is_file() {
                let bytes = fs::read(entry.value()).map_err(|source| CollabError::Io {
                    path: entry.value().clone(),
                    source,
                })?;
                return Ok((clean_id, bytes));
            }
        }

        Err(CollabError::ArtifactNotFound(artifact_id.to_string()))
    }

    fn register_artifact_path(&self, raw_path: &str, ws_root: &Path) {
        let p = PathBuf::from(raw_path);
        let candidate = if p.is_absolute() {
            p
        } else {
            ws_root.join(p)
        };
        let _ = self.register_artifact_file(&candidate);
    }

    fn index_workspace_artifacts(&self, ws_root: &Path) {
        for sub in ["artifacts", "reports", "scratch"] {
            let dir = ws_root.join(sub);
            if dir.is_dir() {
                collect_files_recursive(&dir, &self.artifacts);
            }
        }
    }

    fn open_host_store(&self, ws_root: &Path) -> CollabResult<GraphStore> {
        let ws = Workspace::open(ws_root).map_err(|e| {
            CollabError::InvalidRequest(format!("workspace error: {e}"))
        })?;
        Ok(GraphStore::open(&ws.graph_db_path())?)
    }

    fn ensure_run_exists(
        &self,
        store: &GraphStore,
        run_id: &str,
        actor: &str,
    ) -> CollabResult<()> {
        if store.get_run(run_id).is_err() {
            let run = RunRecord::new(
                format!("team-peer:{actor}"),
                "Collaborative LAN investigation",
                handler_core::RunMode::ClusterSrc,
                "team-sync",
            )
            .with_id(run_id);
            store.create_run(&run)?;
        }
        Ok(())
    }

    fn append_and_broadcast(
        &self,
        room_id: &str,
        actor: &str,
        event: TeamSyncEvent,
    ) -> TeamSyncEnvelope {
        let seq = self.seq.fetch_add(1, Ordering::SeqCst) + 1;
        let env = TeamSyncEnvelope {
            seq,
            room_id: room_id.to_string(),
            actor: actor.to_string(),
            timestamp: Utc::now().to_rfc3339(),
            event,
        };
        {
            let mut log = self.event_log.lock().unwrap_or_else(|e| e.into_inner());
            if log.len() >= MAX_EVENT_LOG {
                log.pop_front();
            }
            log.push_back(env.clone());
        }
        let _ = self.tx.send(env.clone());
        env
    }
}

fn collect_files_recursive(dir: &Path, map: &DashMap<String, PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            collect_files_recursive(&p, map);
        } else if p.is_file() {
            if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                let id = sanitize_artifact_id(name);
                if !id.is_empty() {
                    map.insert(id, p);
                }
            }
        }
    }
}

fn sanitize_artifact_id(raw: &str) -> String {
    raw.chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_' || *c == '.')
        .collect()
}

fn generate_invite_code() -> String {
    let raw = Uuid::new_v4().simple().to_string();
    raw.chars().take(6).collect::<String>().to_ascii_uppercase()
}
