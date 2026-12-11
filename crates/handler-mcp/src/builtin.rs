use async_trait::async_trait;
use serde_json::Value;

use crate::error::McpResult;
use crate::protocol::{McpCallResult, McpContentItem, McpToolInfo};

/// Native in-process Rust MCP server trait (zero Python/Node subprocess dependency).
#[async_trait]
pub trait BuiltinMcpServer: Send + Sync {
    fn name(&self) -> &str;
    fn list_tools(&self) -> Vec<McpToolInfo>;
    async fn call_tool(&self, tool_name: &str, arguments: Value) -> McpResult<McpCallResult>;
}

pub fn text_ok(payload: Value) -> McpCallResult {
    McpCallResult {
        content: vec![McpContentItem {
            kind: "text".to_string(),
            text: Some(serde_json::to_string_pretty(&payload).unwrap_or_else(|_| payload.to_string())),
        }],
        is_error: false,
    }
}

pub fn text_err(message: impl Into<String>) -> McpCallResult {
    McpCallResult {
        content: vec![McpContentItem {
            kind: "text".to_string(),
            text: Some(message.into()),
        }],
        is_error: true,
    }
}
