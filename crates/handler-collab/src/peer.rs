use std::path::PathBuf;
use std::sync::Arc;

use base64::engine::general_purpose::STANDARD as B64_STANDARD;
use base64::Engine;
use dashmap::DashMap;
use handler_core::{GraphEdge, GraphNode, RunMode, RunRecord, Verdict, Workspace};
use handler_store::GraphStore;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::{broadcast, mpsc};
use uuid::Uuid;

use crate::error::{CollabError, CollabResult};
use crate::protocol::{
    ClaimNodeRequest, JoinRoomRequest, JoinRoomResponse, NodeClaimLock, PeerClientMessage,
    PublishProjectRequest, SetProjectHiddenRequest, TeamEventLogEntry, TeamMember, TeamMeta,
    TeamSharedProject, TeamSyncEnvelope, TeamSyncEvent,
};
use crate::ws_codec::{read_ws_frame, write_ws_frame, WsFrame};

/// Peer-side LAN collaboration client maintaining a mirrored `GraphStore` and real-time `/ws/team` stream.
pub struct CollabPeerClient {
    pub host_http_base: String,
    pub room_id: String,
    pub project_slug: String,
    pub member_name: String,
    pub session_token: String,
    workspace_path: PathBuf,
    claims: Arc<DashMap<String, NodeClaimLock>>,
    members: Arc<DashMap<String, TeamMember>>,
    shared_projects: Arc<DashMap<String, TeamSharedProject>>,
    event_log: Arc<std::sync::Mutex<Vec<TeamEventLogEntry>>>,
    team_meta: Arc<std::sync::Mutex<Option<TeamMeta>>>,
    tx: broadcast::Sender<TeamSyncEnvelope>,
    outbound_tx: mpsc::Sender<PeerClientMessage>,
    http: reqwest::Client,
}

impl CollabPeerClient {
    /// Joins a Host room via `/v1/team/join` and opens a persistent bidirectional `/ws/team` stream.
    pub async fn connect(
        host_addr: &str,
        invite_code: &str,
        member_name: &str,
        workspace_path: PathBuf,
    ) -> CollabResult<Arc<Self>> {
        Self::connect_with_avatar(host_addr, invite_code, member_name, None, workspace_path).await
    }

    /// Joins a Host room carrying the operator's Profile avatar & nickname.
    pub async fn connect_with_avatar(
        host_addr: &str,
        invite_code: &str,
        member_name: &str,
        avatar_data_url: Option<String>,
        workspace_path: PathBuf,
    ) -> CollabResult<Arc<Self>> {
        let normalized_host = host_addr
            .trim()
            .trim_start_matches("http://")
            .trim_start_matches("https://")
            .trim_end_matches('/');
        let host_http_base = format!("http://{normalized_host}");

        let ws = Workspace::open(&workspace_path)
            .map_err(|e| CollabError::InvalidRequest(format!("invalid peer workspace: {e}")))?;
        let _ = GraphStore::open(&ws.graph_db_path())?;

        let http = reqwest::Client::new();
        let resp = http
            .post(format!("{host_http_base}/v1/team/join"))
            .json(&JoinRoomRequest {
                invite_code: invite_code.to_string(),
                member_name: member_name.to_string(),
                avatar_data_url,
            })
            .send()
            .await?;

        if resp.status() == reqwest::StatusCode::UNAUTHORIZED {
            return Err(CollabError::Unauthorized);
        }
        if resp.status() == reqwest::StatusCode::SERVICE_UNAVAILABLE {
            return Err(CollabError::RoomClosed);
        }
        if !resp.status().is_success() {
            let txt = resp.text().await.unwrap_or_default();
            return Err(CollabError::InvalidRequest(txt));
        }

        let joined: JoinRoomResponse = resp.json().await?;
        let claims = Arc::new(DashMap::new());
        for c in &joined.claims {
            claims.insert(c.node_id.clone(), c.clone());
        }
        let members = Arc::new(DashMap::new());
        for m in &joined.members {
            members.insert(m.member_id.clone(), m.clone());
        }
        let shared_projects = Arc::new(DashMap::new());
        for p in &joined.shared_projects {
            shared_projects.insert(p.slug.clone(), p.clone());
        }
        let event_log = Arc::new(std::sync::Mutex::new(joined.event_log.clone()));
        let team_meta = Arc::new(std::sync::Mutex::new(joined.team_meta.clone()));

        let (tx, _) = broadcast::channel(512);
        let (outbound_tx, mut outbound_rx) = mpsc::channel::<PeerClientMessage>(256);

        // Perform raw HTTP/1.1 WebSocket Upgrade to `/ws/team`
        let mut stream = TcpStream::connect(normalized_host).await?;
        let key_bytes = Uuid::new_v4().as_bytes().to_vec();
        let ws_key = B64_STANDARD.encode(&key_bytes[..16]);
        let req_path = format!("/ws/team?token={}&since_seq=0", joined.session_token);
        let upgrade_req = format!(
            "GET {req_path} HTTP/1.1\r\n\
             Host: {normalized_host}\r\n\
             Upgrade: websocket\r\n\
             Connection: Upgrade\r\n\
             Sec-WebSocket-Key: {ws_key}\r\n\
             Sec-WebSocket-Version: 13\r\n\r\n"
        );
        stream.write_all(upgrade_req.as_bytes()).await?;
        stream.flush().await?;

        let mut hdr_buf = Vec::with_capacity(1024);
        let mut byte = [0u8; 1];
        loop {
            let n = stream.read(&mut byte).await?;
            if n == 0 {
                return Err(CollabError::WebSocket(
                    "connection closed during websocket handshake".to_string(),
                ));
            }
            hdr_buf.push(byte[0]);
            if hdr_buf.ends_with(b"\r\n\r\n") {
                break;
            }
            if hdr_buf.len() > 8192 {
                return Err(CollabError::WebSocket(
                    "oversized websocket handshake response".to_string(),
                ));
            }
        }
        let hdr_str = String::from_utf8_lossy(&hdr_buf);
        if !hdr_str.starts_with("HTTP/1.1 101") {
            return Err(CollabError::WebSocket(format!(
                "unexpected upgrade status: {}",
                hdr_str.lines().next().unwrap_or("")
            )));
        }

        let client = Arc::new(Self {
            host_http_base,
            room_id: joined.room_id,
            project_slug: joined.project_slug,
            member_name: member_name.to_string(),
            session_token: joined.session_token,
            workspace_path: ws.root().to_path_buf(),
            claims: Arc::clone(&claims),
            members: Arc::clone(&members),
            shared_projects: Arc::clone(&shared_projects),
            event_log: Arc::clone(&event_log),
            team_meta: Arc::clone(&team_meta),
            tx: tx.clone(),
            outbound_tx,
            http,
        });

        let ws_root_bg = ws.root().to_path_buf();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    Some(out_msg) = outbound_rx.recv() => {
                        if let Ok(json) = serde_json::to_string(&out_msg) {
                            if write_ws_frame(&mut stream, &WsFrame::Text(json), true).await.is_err() {
                                break;
                            }
                        }
                    }
                    frame_res = read_ws_frame(&mut stream) => {
                        match frame_res {
                            Ok(Some(WsFrame::Text(txt))) => {
                                if let Ok(env) = serde_json::from_str::<TeamSyncEnvelope>(&txt) {
                                    apply_envelope_to_peer(
                                        &ws_root_bg,
                                        &claims,
                                        &members,
                                        &shared_projects,
                                        &event_log,
                                        &team_meta,
                                        &env,
                                    );
                                    let _ = tx.send(env);
                                }
                            }
                            Ok(Some(WsFrame::Ping(data))) => {
                                if write_ws_frame(&mut stream, &WsFrame::Pong(data), true).await.is_err() {
                                    break;
                                }
                            }
                            Ok(Some(WsFrame::Pong(_))) => {}
                            Ok(Some(WsFrame::Close)) | Ok(None) | Err(_) => break,
                        }
                    }
                }
            }
        });

        Ok(client)
    }

    pub fn subscribe(&self) -> broadcast::Receiver<TeamSyncEnvelope> {
        self.tx.subscribe()
    }

    pub fn current_claims(&self) -> Vec<NodeClaimLock> {
        self.claims.iter().map(|e| e.value().clone()).collect()
    }

    pub fn current_members(&self) -> Vec<TeamMember> {
        self.members.iter().map(|e| e.value().clone()).collect()
    }

    pub fn current_shared_projects(&self) -> Vec<TeamSharedProject> {
        let mut items: Vec<TeamSharedProject> =
            self.shared_projects.iter().map(|e| e.value().clone()).collect();
        items.sort_by(|a, b| a.display_name.cmp(&b.display_name));
        items
    }

    pub fn current_event_log(&self) -> Vec<TeamEventLogEntry> {
        self.event_log
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn current_team_meta(&self) -> Option<TeamMeta> {
        self.team_meta
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub async fn publish_project(
        &self,
        req: PublishProjectRequest,
    ) -> CollabResult<TeamSharedProject> {
        let resp = self
            .http
            .post(format!("{}/v1/team/projects/publish", self.host_http_base))
            .bearer_auth(&self.session_token)
            .json(&req)
            .send()
            .await?;
        if !resp.status().is_success() {
            let txt = resp.text().await.unwrap_or_default();
            return Err(CollabError::InvalidRequest(txt));
        }
        let proj: TeamSharedProject = resp.json().await?;
        self.shared_projects.insert(proj.slug.clone(), proj.clone());
        Ok(proj)
    }

    pub async fn set_project_hidden(&self, slug: &str, hidden: bool) -> CollabResult<bool> {
        let resp = self
            .http
            .post(format!("{}/v1/team/projects/hide", self.host_http_base))
            .bearer_auth(&self.session_token)
            .json(&SetProjectHiddenRequest {
                slug: slug.to_string(),
                hidden,
            })
            .send()
            .await?;
        if !resp.status().is_success() {
            return Ok(false);
        }
        if let Some(mut entry) = self.shared_projects.get_mut(slug) {
            entry.hidden = hidden;
        }
        Ok(true)
    }

    pub async fn claim_node(&self, node_id: &str) -> CollabResult<NodeClaimLock> {
        let resp = self
            .http
            .post(format!("{}/v1/team/claim", self.host_http_base))
            .bearer_auth(&self.session_token)
            .json(&ClaimNodeRequest {
                node_id: node_id.to_string(),
                member_name: Some(self.member_name.clone()),
            })
            .send()
            .await?;

        if resp.status() == reqwest::StatusCode::CONFLICT {
            let body: serde_json::Value = resp.json().await.unwrap_or_default();
            return Err(CollabError::ClaimConflict {
                node_id: node_id.to_string(),
                holder: body["error"]
                    .as_str()
                    .unwrap_or("another teammate")
                    .to_string(),
            });
        }
        if resp.status() == reqwest::StatusCode::UNAUTHORIZED {
            return Err(CollabError::Unauthorized);
        }
        let lock: NodeClaimLock = resp.json().await?;
        self.claims.insert(lock.node_id.clone(), lock.clone());
        Ok(lock)
    }

    pub async fn release_node(&self, node_id: &str) -> CollabResult<bool> {
        let resp = self
            .http
            .post(format!("{}/v1/team/release", self.host_http_base))
            .bearer_auth(&self.session_token)
            .json(&ClaimNodeRequest {
                node_id: node_id.to_string(),
                member_name: Some(self.member_name.clone()),
            })
            .send()
            .await?;
        if resp.status() == reqwest::StatusCode::CONFLICT {
            return Err(CollabError::ClaimConflict {
                node_id: node_id.to_string(),
                holder: "another teammate".to_string(),
            });
        }
        self.claims.remove(node_id);
        Ok(true)
    }

    pub async fn push_node(&self, node: GraphNode) -> CollabResult<()> {
        self.outbound_tx
            .send(PeerClientMessage::PushNode { node })
            .await
            .map_err(|e| CollabError::WebSocket(e.to_string()))
    }

    pub async fn push_edge(&self, edge: GraphEdge) -> CollabResult<()> {
        self.outbound_tx
            .send(PeerClientMessage::PushEdge { edge })
            .await
            .map_err(|e| CollabError::WebSocket(e.to_string()))
    }

    pub async fn push_revision(
        &self,
        node_id: &str,
        verdict: Verdict,
        reason: &str,
    ) -> CollabResult<()> {
        self.outbound_tx
            .send(PeerClientMessage::ReviseNode {
                node_id: node_id.to_string(),
                verdict,
                reason: reason.to_string(),
            })
            .await
            .map_err(|e| CollabError::WebSocket(e.to_string()))
    }

    pub async fn fetch_artifact_bytes(&self, artifact_id: &str) -> CollabResult<Vec<u8>> {
        let resp = self
            .http
            .get(format!(
                "{}/v1/team/artifacts/{}",
                self.host_http_base, artifact_id
            ))
            .bearer_auth(&self.session_token)
            .send()
            .await?;
        if resp.status() == reqwest::StatusCode::NOT_FOUND {
            return Err(CollabError::ArtifactNotFound(artifact_id.to_string()));
        }
        if resp.status() == reqwest::StatusCode::UNAUTHORIZED {
            return Err(CollabError::Unauthorized);
        }
        let bytes = resp.bytes().await?;
        Ok(bytes.to_vec())
    }

    pub fn workspace_path(&self) -> &PathBuf {
        &self.workspace_path
    }
}

fn apply_envelope_to_peer(
    ws_root: &std::path::Path,
    claims: &DashMap<String, NodeClaimLock>,
    members: &DashMap<String, TeamMember>,
    shared_projects: &DashMap<String, TeamSharedProject>,
    event_log: &std::sync::Mutex<Vec<TeamEventLogEntry>>,
    team_meta: &std::sync::Mutex<Option<TeamMeta>>,
    env: &TeamSyncEnvelope,
) {
    let Ok(ws) = Workspace::open(ws_root) else {
        return;
    };
    let Ok(store) = GraphStore::open(&ws.graph_db_path()) else {
        return;
    };

    match &env.event {
        TeamSyncEvent::Snapshot {
            runs,
            nodes,
            edges,
            claims: snap_claims,
            members: snap_members,
        } => {
            for r in runs {
                if store.get_run(&r.id).is_err() {
                    let _ = store.create_run(r);
                }
            }
            for n in nodes {
                if store.get_node(&n.id).is_err() {
                    let _ = store.insert_node(n);
                }
            }
            for e in edges {
                let existing = store.list_edges(&e.run_id).unwrap_or_default();
                if !existing.iter().any(|x| x.id == e.id) {
                    let _ = store.insert_edge(e);
                }
            }
            claims.clear();
            for c in snap_claims {
                claims.insert(c.node_id.clone(), c.clone());
            }
            members.clear();
            for m in snap_members {
                members.insert(m.member_id.clone(), m.clone());
            }
        }
        TeamSyncEvent::RunUpserted { run } => {
            if store.get_run(&run.id).is_err() {
                let _ = store.create_run(run);
            }
        }
        TeamSyncEvent::NodeUpserted { node } => {
            ensure_peer_run(&store, &node.run_id);
            if store.get_node(&node.id).is_err() {
                let _ = store.insert_node(node);
            }
        }
        TeamSyncEvent::EdgeInserted { edge } => {
            ensure_peer_run(&store, &edge.run_id);
            let existing = store.list_edges(&edge.run_id).unwrap_or_default();
            if !existing.iter().any(|x| x.id == edge.id) {
                let _ = store.insert_edge(edge);
            }
        }
        TeamSyncEvent::VerdictUpdated {
            node_id, verdict, ..
        } => {
            let _ = store.update_node_verdict(node_id, verdict);
        }
        TeamSyncEvent::NodeRevisedStale {
            run_id,
            root_node_id,
            stale_node_ids,
            reason,
            ..
        } => {
            let targets: Vec<String> = stale_node_ids
                .iter()
                .filter(|id| id.as_str() != root_node_id.as_str())
                .cloned()
                .collect();
            let _ = store.mark_nodes_stale_by_ids(run_id, &targets, reason);
        }
        TeamSyncEvent::ClaimLocked {
            node_id,
            member_name,
            locked_at,
        } => {
            claims.insert(
                node_id.clone(),
                NodeClaimLock {
                    node_id: node_id.clone(),
                    member_name: member_name.clone(),
                    locked_at: locked_at.clone(),
                },
            );
        }
        TeamSyncEvent::ClaimReleased { node_id, .. } => {
            claims.remove(node_id);
        }
        TeamSyncEvent::MemberJoined { member } => {
            members.insert(member.member_id.clone(), member.clone());
        }
        TeamSyncEvent::MemberLeft { member_id, .. } => {
            members.remove(member_id);
        }
        TeamSyncEvent::ProjectPublished { project } => {
            shared_projects.insert(project.slug.clone(), project.clone());
        }
        TeamSyncEvent::ProjectHiddenUpdated { slug, hidden } => {
            if let Some(mut entry) = shared_projects.get_mut(slug) {
                entry.hidden = *hidden;
            }
        }
        TeamSyncEvent::TeamMetaUpdated { meta } => {
            *team_meta.lock().unwrap_or_else(|e| e.into_inner()) = Some(meta.clone());
        }
        TeamSyncEvent::TeamEventLogged { entry } => {
            let mut log = event_log.lock().unwrap_or_else(|e| e.into_inner());
            if log.len() >= 512 {
                log.remove(0);
            }
            log.push(entry.clone());
        }
        TeamSyncEvent::TeamDissolved { .. } => {
            members.clear();
            claims.clear();
        }
        TeamSyncEvent::ArtifactSummaryShared { .. } => {}
    }
}

fn ensure_peer_run(store: &GraphStore, run_id: &str) {
    if store.get_run(run_id).is_err() {
        let run = RunRecord::new(
            "team-host",
            "Mirrored LAN investigation",
            RunMode::ClusterSrc,
            "team-sync",
        )
        .with_id(run_id);
        let _ = store.create_run(&run);
    }
}
