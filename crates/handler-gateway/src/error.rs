use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::json;
use thiserror::Error;

/// Unified error type for `handler-gateway`.
#[derive(Debug, Error)]
pub enum GatewayError {
    #[error("secret store error: {0}")]
    SecretStore(String),

    #[error("secret '{0}' not found in configured secret store or environment")]
    SecretNotFound(String),

    #[error("outbound egress blocked by offline / privacy lock policy: {0}")]
    EgressBlocked(String),

    #[error("agent routing group not found: {0}")]
    GroupNotFound(String),

    #[error("no healthy routing group member available for '{0}'")]
    NoHealthyMember(String),

    #[error("upstream returned HTTP {status}: {body}")]
    UpstreamError { status: u16, body: String },

    #[error("HTTP client error: {0}")]
    Http(#[from] reqwest::Error),

    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("invalid gateway configuration: {0}")]
    InvalidConfig(String),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

pub type GatewayResult<T> = Result<T, GatewayError>;

impl IntoResponse for GatewayError {
    fn into_response(self) -> Response {
        let status = match &self {
            Self::EgressBlocked(_) => StatusCode::FORBIDDEN,
            Self::GroupNotFound(_) => StatusCode::NOT_FOUND,
            Self::NoHealthyMember(_) => StatusCode::SERVICE_UNAVAILABLE,
            Self::SecretNotFound(_) => StatusCode::UNAUTHORIZED,
            Self::InvalidConfig(_) => StatusCode::BAD_REQUEST,
            Self::UpstreamError { .. } | Self::Http(_) => StatusCode::BAD_GATEWAY,
            Self::SecretStore(_) | Self::Json(_) | Self::Io(_) => {
                StatusCode::INTERNAL_SERVER_ERROR
            }
        };

        let body = Json(json!({
            "error": {
                "message": self.to_string(),
                "code": status.as_u16()
            }
        }));
        (status, body).into_response()
    }
}
