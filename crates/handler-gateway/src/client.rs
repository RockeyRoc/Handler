use std::sync::Arc;

use async_trait::async_trait;
use handler_llm::{ChatCompletionRequest, ChatCompletionResponse, LlmClient, LlmError, LlmResult};

use crate::error::GatewayError;
use crate::server::GatewayState;

/// In-process `LlmClient` backed by `GatewayState` (routing groups, DPAPI secrets, 429 failover, privacy masking).
#[derive(Clone)]
pub struct GatewayLlmClient {
    state: Arc<GatewayState>,
    group_name: String,
    specialty: Option<String>,
    max_ctx: usize,
    max_output_tokens: usize,
}

impl GatewayLlmClient {
    pub fn new(
        state: Arc<GatewayState>,
        group_name: impl Into<String>,
        max_ctx: usize,
        max_output_tokens: usize,
    ) -> Self {
        Self {
            state,
            group_name: group_name.into(),
            specialty: None,
            max_ctx,
            max_output_tokens,
        }
    }

    pub fn with_specialty(mut self, specialty: impl Into<String>) -> Self {
        self.specialty = Some(specialty.into());
        self
    }
}

#[async_trait]
impl LlmClient for GatewayLlmClient {
    async fn chat(&self, request: &ChatCompletionRequest) -> LlmResult<ChatCompletionResponse> {
        let payload = serde_json::to_value(request).map_err(|source| LlmError::JsonParse {
            source,
            raw: "serialize ChatCompletionRequest".to_string(),
        })?;
        let res = self
            .state
            .forward_chat_completion(&self.group_name, self.specialty.as_deref(), payload)
            .await
            .map_err(map_gateway_err)?;

        let raw_resp = res.response.to_string();
        let parsed: ChatCompletionResponse =
            serde_json::from_value(res.response).map_err(|source| LlmError::JsonParse {
                source,
                raw: raw_resp,
            })?;
        if parsed.first_content().is_none() {
            return Err(LlmError::EmptyResponse);
        }
        Ok(parsed)
    }

    fn model_name(&self) -> &str {
        &self.group_name
    }

    fn max_ctx(&self) -> usize {
        self.max_ctx
    }

    fn max_output_tokens(&self) -> usize {
        self.max_output_tokens
    }
}

fn map_gateway_err(err: GatewayError) -> LlmError {
    match err {
        GatewayError::UpstreamError { status, body } => LlmError::ApiError { status, body },
        other => LlmError::Config(other.to_string()),
    }
}
