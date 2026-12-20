use std::collections::HashMap;
use std::sync::Arc;

use axum::body::Body;
use axum::extract::{Path, Query, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use hyper_util::rt::TokioIo;
use serde::Deserialize;
use serde_json::json;

use crate::error::CollabError;
use crate::protocol::{
    ClaimNodeRequest, JoinRoomRequest, PeerClientMessage, PublishProjectRequest,
    SetProjectHiddenRequest, TeamMember, TeamSharedProject, TeamSyncEnvelope,
};
use crate::room::CollabHub;
use crate::ws_codec::{compute_websocket_accept, read_ws_frame, write_ws_frame, WsFrame};

/// Mounts `/ws/team` and `/v1/team/*` collaboration endpoints onto `handler-gateway`.
pub fn collab_routes(hub: Arc<CollabHub>) -> Router {
    Router::new()
        .route("/v1/team/status", get(handle_team_status))
        .route("/v1/team/join", post(handle_team_join))
        .route("/v1/team/claim", post(handle_team_claim))
        .route("/v1/team/release", post(handle_team_release))
        .route("/v1/team/projects", get(handle_team_projects))
        .route("/v1/team/projects/publish", post(handle_team_project_publish))
        .route("/v1/team/projects/hide", post(handle_team_project_hide))
        .route("/v1/team/event-log", get(handle_team_event_log))
        .route("/v1/team/events", get(handle_team_events))
        .route("/v1/team/artifacts/{artifact_id}", get(handle_team_artifact))
        .route("/ws/team", get(handle_team_ws))
        .with_state(hub)
}

fn map_collab_err(err: CollabError) -> Response {
    let status = match &err {
        CollabError::RoomClosed => StatusCode::SERVICE_UNAVAILABLE,
        CollabError::Unauthorized => StatusCode::UNAUTHORIZED,
        CollabError::ClaimConflict { .. } => StatusCode::CONFLICT,
        CollabError::ArtifactNotFound(_) => StatusCode::NOT_FOUND,
        CollabError::InvalidRequest(_) => StatusCode::BAD_REQUEST,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    };
    (status, Json(json!({ "error": err.to_string() }))).into_response()
}

fn extract_bearer_token(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer ").or_else(|| s.strip_prefix("bearer ")))
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

async fn handle_team_status(State(hub): State<Arc<CollabHub>>) -> impl IntoResponse {
    Json(hub.status())
}

async fn handle_team_join(
    State(hub): State<Arc<CollabHub>>,
    Json(req): Json<JoinRoomRequest>,
) -> Response {
    match hub.join_with_invite_and_avatar(&req.invite_code, &req.member_name, req.avatar_data_url) {
        Ok(resp) => (StatusCode::OK, Json(resp)).into_response(),
        Err(err) => map_collab_err(err),
    }
}

async fn handle_team_projects(
    State(hub): State<Arc<CollabHub>>,
    headers: HeaderMap,
) -> Response {
    let Some(token) = extract_bearer_token(&headers) else {
        return map_collab_err(CollabError::Unauthorized);
    };
    if let Err(err) = hub.authenticate_token(token) {
        return map_collab_err(err);
    }
    (StatusCode::OK, Json(hub.list_shared_projects())).into_response()
}

async fn handle_team_project_publish(
    State(hub): State<Arc<CollabHub>>,
    headers: HeaderMap,
    Json(req): Json<PublishProjectRequest>,
) -> Response {
    let Some(token) = extract_bearer_token(&headers) else {
        return map_collab_err(CollabError::Unauthorized);
    };
    let member = match hub.authenticate_token(token) {
        Ok(m) => m,
        Err(err) => return map_collab_err(err),
    };
    let proj = TeamSharedProject {
        slug: req.slug,
        display_name: req.display_name,
        project_mode: req.project_mode,
        path: req.path,
        hidden: false,
        published_by: member.name,
        published_at: chrono::Utc::now().to_rfc3339(),
        run_count: req.run_count,
    };
    match hub.publish_project(proj) {
        Ok(saved) => (StatusCode::OK, Json(saved)).into_response(),
        Err(err) => map_collab_err(err),
    }
}

async fn handle_team_project_hide(
    State(hub): State<Arc<CollabHub>>,
    headers: HeaderMap,
    Json(req): Json<SetProjectHiddenRequest>,
) -> Response {
    let Some(token) = extract_bearer_token(&headers) else {
        return map_collab_err(CollabError::Unauthorized);
    };
    let member = match hub.authenticate_token(token) {
        Ok(m) => m,
        Err(err) => return map_collab_err(err),
    };
    match hub.set_project_hidden(&req.slug, req.hidden, &member.name) {
        Ok(updated) => (StatusCode::OK, Json(json!({ "updated": updated }))).into_response(),
        Err(err) => map_collab_err(err),
    }
}

async fn handle_team_event_log(
    State(hub): State<Arc<CollabHub>>,
    headers: HeaderMap,
) -> Response {
    let Some(token) = extract_bearer_token(&headers) else {
        return map_collab_err(CollabError::Unauthorized);
    };
    if let Err(err) = hub.authenticate_token(token) {
        return map_collab_err(err);
    }
    (StatusCode::OK, Json(hub.list_event_log())).into_response()
}

async fn handle_team_claim(
    State(hub): State<Arc<CollabHub>>,
    headers: HeaderMap,
    Json(req): Json<ClaimNodeRequest>,
) -> Response {
    let Some(token) = extract_bearer_token(&headers) else {
        return map_collab_err(CollabError::Unauthorized);
    };
    let member = match hub.authenticate_token(token) {
        Ok(m) => m,
        Err(err) => return map_collab_err(err),
    };
    let actor = req.member_name.unwrap_or(member.name);
    match hub.claim_node(&req.node_id, &actor) {
        Ok(lock) => (StatusCode::OK, Json(lock)).into_response(),
        Err(err) => map_collab_err(err),
    }
}

async fn handle_team_release(
    State(hub): State<Arc<CollabHub>>,
    headers: HeaderMap,
    Json(req): Json<ClaimNodeRequest>,
) -> Response {
    let Some(token) = extract_bearer_token(&headers) else {
        return map_collab_err(CollabError::Unauthorized);
    };
    let member = match hub.authenticate_token(token) {
        Ok(m) => m,
        Err(err) => return map_collab_err(err),
    };
    let actor = req.member_name.unwrap_or(member.name);
    match hub.release_node(&req.node_id, &actor) {
        Ok(released) => (StatusCode::OK, Json(json!({ "released": released }))).into_response(),
        Err(err) => map_collab_err(err),
    }
}

#[derive(Debug, Deserialize)]
struct EventsQuery {
    #[serde(default)]
    since_seq: u64,
}

async fn handle_team_events(
    State(hub): State<Arc<CollabHub>>,
    headers: HeaderMap,
    Query(q): Query<EventsQuery>,
) -> Response {
    let Some(token) = extract_bearer_token(&headers) else {
        return map_collab_err(CollabError::Unauthorized);
    };
    if let Err(err) = hub.authenticate_token(token) {
        return map_collab_err(err);
    }
    Json(hub.events_since(q.since_seq)).into_response()
}

async fn handle_team_artifact(
    State(hub): State<Arc<CollabHub>>,
    headers: HeaderMap,
    Path(artifact_id): Path<String>,
) -> Response {
    let Some(token) = extract_bearer_token(&headers) else {
        return map_collab_err(CollabError::Unauthorized);
    };
    if let Err(err) = hub.authenticate_token(token) {
        return map_collab_err(err);
    }
    match hub.read_artifact_bytes(&artifact_id) {
        Ok((_id, bytes)) => Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "application/octet-stream")
            .body(Body::from(bytes))
            .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response()),
        Err(err) => map_collab_err(err),
    }
}

async fn handle_team_ws(
    State(hub): State<Arc<CollabHub>>,
    Query(params): Query<HashMap<String, String>>,
    req: Request,
) -> Response {
    let token = params
        .get("token")
        .map(String::as_str)
        .or_else(|| extract_bearer_token(req.headers()))
        .unwrap_or("");
    let member = match hub.authenticate_token(token) {
        Ok(m) => m,
        Err(err) => return map_collab_err(err),
    };
    let since_seq: u64 = params
        .get("since_seq")
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);

    let Some(ws_key) = req
        .headers()
        .get("sec-websocket-key")
        .and_then(|v| v.to_str().ok())
        .map(ToString::to_string)
    else {
        return map_collab_err(CollabError::WebSocket(
            "missing Sec-WebSocket-Key header".to_string(),
        ));
    };

    let accept = compute_websocket_accept(&ws_key);

    tokio::spawn(async move {
        match hyper::upgrade::on(req).await {
            Ok(upgraded) => {
                let io = TokioIo::new(upgraded);
                if let Err(err) = serve_ws_session(io, hub, member, since_seq).await {
                    tracing::debug!(error = %err, "team websocket session ended");
                }
            }
            Err(err) => {
                tracing::warn!(error = %err, "team websocket upgrade failed");
            }
        }
    });

    let mut resp = Response::new(Body::empty());
    *resp.status_mut() = StatusCode::SWITCHING_PROTOCOLS;
    let hdrs = resp.headers_mut();
    hdrs.insert(header::UPGRADE, HeaderValue::from_static("websocket"));
    hdrs.insert(header::CONNECTION, HeaderValue::from_static("Upgrade"));
    if let Ok(val) = HeaderValue::from_str(&accept) {
        hdrs.insert("sec-websocket-accept", val);
    }
    resp
}

async fn serve_ws_session<S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin>(
    mut stream: S,
    hub: Arc<CollabHub>,
    member: TeamMember,
    since_seq: u64,
) -> crate::error::CollabResult<()> {
    let mut rx = hub.subscribe();

    // 1. Send authoritative Snapshot first.
    let snapshot = hub.build_snapshot_envelope()?;
    send_envelope(&mut stream, &snapshot).await?;

    // 2. Replay missed envelopes since `since_seq`.
    for env in hub.events_since(since_seq) {
        if env.seq > snapshot.seq {
            send_envelope(&mut stream, &env).await?;
        }
    }

    loop {
        tokio::select! {
            recv_res = rx.recv() => {
                match recv_res {
                    Ok(env) => {
                        send_envelope(&mut stream, &env).await?;
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
            frame_res = read_ws_frame(&mut stream) => {
                match frame_res? {
                    Some(WsFrame::Text(txt)) => {
                        if let Ok(msg) = serde_json::from_str::<PeerClientMessage>(&txt) {
                            match msg {
                                PeerClientMessage::SyncSince { since_seq } => {
                                    for env in hub.events_since(since_seq) {
                                        send_envelope(&mut stream, &env).await?;
                                    }
                                }
                                other => {
                                    if let Err(err) = hub.handle_peer_message(&member, other) {
                                        tracing::debug!(error = %err, member = %member.name, "peer message rejected");
                                    }
                                }
                            }
                        }
                    }
                    Some(WsFrame::Ping(data)) => {
                        write_ws_frame(&mut stream, &WsFrame::Pong(data), false).await?;
                    }
                    Some(WsFrame::Pong(_)) => {}
                    Some(WsFrame::Close) | None => break,
                }
            }
        }
    }

    Ok(())
}

async fn send_envelope<S: tokio::io::AsyncWrite + Unpin>(
    stream: &mut S,
    env: &TeamSyncEnvelope,
) -> crate::error::CollabResult<()> {
    let json = serde_json::to_string(env)?;
    write_ws_frame(stream, &WsFrame::Text(json), false).await
}
