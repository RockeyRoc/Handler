use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use axum::body::Body;
use axum::extract::State;
use axum::http::{header::CONTENT_TYPE, HeaderMap, HeaderValue};
use axum::response::{IntoResponse, Response};
use axum::Json;
use bytes::Bytes;
use futures_core::Stream;
use serde_json::{json, Value};

use crate::error::GatewayResult;
use crate::server::GatewayState;

struct AnthropicSseStream(tokio::sync::mpsc::Receiver<Result<Bytes, std::io::Error>>);

impl Stream for AnthropicSseStream {
    type Item = Result<Bytes, std::io::Error>;
    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.0.poll_recv(cx)
    }
}

/// Translates an Anthropic Messages API request (`POST /v1/messages`) into an OpenAI Chat Completions JSON payload.
pub fn anthropic_request_to_openai(anthropic_req: &Value) -> Value {
    let model = anthropic_req
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or("default-model");
    let max_tokens = anthropic_req
        .get("max_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(4096)
        .clamp(256, 16384);

    let mut messages: Vec<Value> = Vec::new();

    if let Some(sys_val) = anthropic_req.get("system") {
        let sys_text = extract_anthropic_text_blocks(sys_val);
        if !sys_text.trim().is_empty() {
            messages.push(json!({
                "role": "system",
                "content": sys_text,
            }));
        }
    }

    if let Some(arr) = anthropic_req.get("messages").and_then(Value::as_array) {
        for msg in arr {
            let role = msg.get("role").and_then(Value::as_str).unwrap_or("user");
            let content_val = msg.get("content").cloned().unwrap_or(Value::Null);

            if let Some(s) = content_val.as_str() {
                messages.push(json!({ "role": role, "content": s }));
                continue;
            }

            if let Some(blocks) = content_val.as_array() {
                if role == "assistant" {
                    let mut text_parts = Vec::new();
                    let mut tool_calls = Vec::new();
                    for b in blocks {
                        match b.get("type").and_then(Value::as_str) {
                            Some("text") => {
                                if let Some(t) = b.get("text").and_then(Value::as_str) {
                                    text_parts.push(t.to_string());
                                }
                            }
                            Some("tool_use") => {
                                let id = b
                                    .get("id")
                                    .and_then(Value::as_str)
                                    .unwrap_or("call_1");
                                let name = b
                                    .get("name")
                                    .and_then(Value::as_str)
                                    .unwrap_or("tool");
                                let input_json = b
                                    .get("input")
                                    .cloned()
                                    .unwrap_or_else(|| json!({}))
                                    .to_string();
                                tool_calls.push(json!({
                                    "id": id,
                                    "type": "function",
                                    "function": {
                                        "name": name,
                                        "arguments": input_json,
                                    }
                                }));
                            }
                            _ => {}
                        }
                    }
                    let mut out = json!({
                        "role": "assistant",
                        "content": if text_parts.is_empty() { Value::Null } else { Value::String(text_parts.join("\n")) },
                    });
                    if !tool_calls.is_empty() {
                        out["tool_calls"] = Value::Array(tool_calls);
                    }
                    messages.push(out);
                } else {
                    // User message may interleave text & tool_result blocks
                    let mut text_parts = Vec::new();
                    for b in blocks {
                        match b.get("type").and_then(Value::as_str) {
                            Some("tool_result") => {
                                let tool_use_id = b
                                    .get("tool_use_id")
                                    .and_then(Value::as_str)
                                    .unwrap_or("");
                                let result_text = b
                                    .get("content")
                                    .map(extract_anthropic_text_blocks)
                                    .unwrap_or_default();
                                let safe_result = if result_text.trim().is_empty() {
                                    "(ok)".to_string()
                                } else {
                                    result_text
                                };
                                messages.push(json!({
                                    "role": "tool",
                                    "tool_call_id": tool_use_id,
                                    "content": safe_result,
                                }));
                            }
                            Some("text") => {
                                if let Some(t) = b.get("text").and_then(Value::as_str) {
                                    text_parts.push(t.to_string());
                                }
                            }
                            _ => {}
                        }
                    }
                    if !text_parts.is_empty() {
                        messages.push(json!({
                            "role": role,
                            "content": text_parts.join("\n"),
                        }));
                    }
                }
            }
        }
    }

    let mut out = json!({
        "model": model,
        "messages": messages,
        "max_tokens": max_tokens,
        "stream": false,
    });

    if let Some(temp) = anthropic_req.get("temperature") {
        out["temperature"] = temp.clone();
    }
    if let Some(top_p) = anthropic_req.get("top_p") {
        out["top_p"] = top_p.clone();
    }
    if let Some(tools) = anthropic_req.get("tools").and_then(Value::as_array) {
        let converted: Vec<Value> = tools
            .iter()
            .filter_map(|t| {
                let name = t.get("name")?.as_str()?;
                let desc = t.get("description").and_then(Value::as_str).unwrap_or("");
                let params = t
                    .get("input_schema")
                    .cloned()
                    .unwrap_or_else(|| json!({"type":"object","properties":{}}));
                Some(json!({
                    "type": "function",
                    "function": {
                        "name": name,
                        "description": desc,
                        "parameters": params,
                    }
                }))
            })
            .collect();
        if !converted.is_empty() {
            out["tools"] = Value::Array(converted);
        }
    }
    out
}

/// Translates an OpenAI Chat Completions JSON response into an Anthropic Messages response JSON.
pub fn openai_response_to_anthropic(openai_resp: &Value, requested_model: &str) -> Value {
    let msg = openai_resp
        .get("choices")
        .and_then(Value::as_array)
        .and_then(|c| c.first())
        .and_then(|c| c.get("message"));

    let mut content_blocks = Vec::new();
    if let Some(text) = msg.and_then(|m| m.get("content")).and_then(Value::as_str) {
        if !text.is_empty() {
            content_blocks.push(json!({
                "type": "text",
                "text": text,
            }));
        }
    }

    let mut has_tool_use = false;
    if let Some(tcs) = msg
        .and_then(|m| m.get("tool_calls"))
        .and_then(Value::as_array)
    {
        for tc in tcs {
            has_tool_use = true;
            let id = tc.get("id").and_then(Value::as_str).unwrap_or("toolu_1");
            let name = tc
                .get("function")
                .and_then(|f| f.get("name"))
                .and_then(Value::as_str)
                .unwrap_or("tool");
            let args_raw = tc
                .get("function")
                .and_then(|f| f.get("arguments"))
                .and_then(Value::as_str)
                .unwrap_or("{}");
            let input_val: Value = serde_json::from_str(args_raw).unwrap_or_else(|_| json!({}));
            content_blocks.push(json!({
                "type": "tool_use",
                "id": id,
                "name": name,
                "input": input_val,
            }));
        }
    }

    let finish = openai_resp
        .get("choices")
        .and_then(Value::as_array)
        .and_then(|c| c.first())
        .and_then(|c| c.get("finish_reason"))
        .and_then(Value::as_str)
        .unwrap_or("stop");
    let stop_reason = if has_tool_use || finish == "tool_calls" {
        "tool_use"
    } else if finish == "length" {
        "max_tokens"
    } else {
        "end_turn"
    };

    let input_tokens = openai_resp
        .get("usage")
        .and_then(|u| u.get("prompt_tokens"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let output_tokens = openai_resp
        .get("usage")
        .and_then(|u| u.get("completion_tokens"))
        .and_then(Value::as_u64)
        .unwrap_or(0);

    json!({
        "id": openai_resp.get("id").and_then(Value::as_str).unwrap_or("msg_handler_01"),
        "type": "message",
        "role": "assistant",
        "model": requested_model,
        "content": content_blocks,
        "stop_reason": stop_reason,
        "stop_sequence": Value::Null,
        "usage": {
            "input_tokens": input_tokens,
            "output_tokens": output_tokens,
        }
    })
}

fn format_anthropic_sse(anthropic_msg: &Value) -> String {
    let mut out = String::new();
    let msg_id = anthropic_msg
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or("msg_handler_01");
    let model = anthropic_msg
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or("handler");

    let start_ev = json!({
        "type": "message_start",
        "message": {
            "id": msg_id,
            "type": "message",
            "role": "assistant",
            "model": model,
            "content": [],
            "stop_reason": null,
            "stop_sequence": null,
            "usage": {
                "input_tokens": anthropic_msg["usage"]["input_tokens"].as_u64().unwrap_or(0),
                "output_tokens": 0,
            }
        }
    });
    out.push_str(&format!("event: message_start\ndata: {start_ev}\n\n"));

    if let Some(blocks) = anthropic_msg.get("content").and_then(Value::as_array) {
        for (idx, b) in blocks.iter().enumerate() {
            match b.get("type").and_then(Value::as_str) {
                Some("text") => {
                    let text = b.get("text").and_then(Value::as_str).unwrap_or("");
                    let s = json!({
                        "type": "content_block_start",
                        "index": idx,
                        "content_block": { "type": "text", "text": "" }
                    });
                    let d = json!({
                        "type": "content_block_delta",
                        "index": idx,
                        "delta": { "type": "text_delta", "text": text }
                    });
                    let e = json!({ "type": "content_block_stop", "index": idx });
                    out.push_str(&format!("event: content_block_start\ndata: {s}\n\n"));
                    out.push_str(&format!("event: content_block_delta\ndata: {d}\n\n"));
                    out.push_str(&format!("event: content_block_stop\ndata: {e}\n\n"));
                }
                Some("tool_use") => {
                    let s = json!({
                        "type": "content_block_start",
                        "index": idx,
                        "content_block": {
                            "type": "tool_use",
                            "id": b.get("id").and_then(Value::as_str).unwrap_or("toolu_1"),
                            "name": b.get("name").and_then(Value::as_str).unwrap_or("tool"),
                            "input": {}
                        }
                    });
                    let partial = b.get("input").cloned().unwrap_or_else(|| json!({})).to_string();
                    let d = json!({
                        "type": "content_block_delta",
                        "index": idx,
                        "delta": { "type": "input_json_delta", "partial_json": partial }
                    });
                    let e = json!({ "type": "content_block_stop", "index": idx });
                    out.push_str(&format!("event: content_block_start\ndata: {s}\n\n"));
                    out.push_str(&format!("event: content_block_delta\ndata: {d}\n\n"));
                    out.push_str(&format!("event: content_block_stop\ndata: {e}\n\n"));
                }
                _ => {}
            }
        }
    }

    let delta_ev = json!({
        "type": "message_delta",
        "delta": {
            "stop_reason": anthropic_msg.get("stop_reason").and_then(Value::as_str).unwrap_or("end_turn"),
            "stop_sequence": null,
        },
        "usage": {
            "output_tokens": anthropic_msg["usage"]["output_tokens"].as_u64().unwrap_or(0),
        }
    });
    out.push_str(&format!("event: message_delta\ndata: {delta_ev}\n\n"));
    out.push_str("event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n");
    out
}

fn extract_anthropic_text_blocks(v: &Value) -> String {
    if let Some(s) = v.as_str() {
        return s.to_string();
    }
    if let Some(arr) = v.as_array() {
        return arr
            .iter()
            .filter_map(|item| {
                item.get("text")
                    .and_then(Value::as_str)
                    .map(ToString::to_string)
                    .or_else(|| item.as_str().map(ToString::to_string))
            })
            .collect::<Vec<_>>()
            .join("\n");
    }
    v.to_string()
}

/// Axum handler implementing `POST /v1/messages` (sapper-v2 Anthropic <-> OpenAI unified gateway).
pub async fn handle_anthropic_messages(
    State(state): State<Arc<GatewayState>>,
    headers: HeaderMap,
    Json(payload): Json<Value>,
) -> GatewayResult<Response> {
    let want_stream = payload
        .get("stream")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let requested_model = payload
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or("default-model")
        .to_string();

    let group_or_model = headers
        .get("x-handler-group")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .unwrap_or_else(|| requested_model.clone());

    let specialty_owned = headers
        .get("x-handler-specialty")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);

    let openai_payload = anthropic_request_to_openai(&payload);

    if want_stream {
        // Stream SSE keepalive pings every 5s while waiting on upstream reasoning models so Claude Code never hits read-idle timeouts!
        let (tx, rx) = tokio::sync::mpsc::channel::<Result<Bytes, std::io::Error>>(16);
        let state_c = Arc::clone(&state);
        let req_model_c = requested_model.clone();
        tokio::spawn(async move {
            let fut = state_c.forward_chat_completion(
                &group_or_model,
                specialty_owned.as_deref(),
                openai_payload,
            );
            tokio::pin!(fut);
            let mut ping = tokio::time::interval(Duration::from_secs(5));
            ping.tick().await;
            let result = loop {
                tokio::select! {
                    res = &mut fut => break res,
                    _ = ping.tick() => {
                        if tx.send(Ok(Bytes::from_static(b"event: ping\ndata: {\"type\":\"ping\"}\n\n"))).await.is_err() {
                            return;
                        }
                    }
                }
            };
            match result {
                Ok(res) => {
                    let anthropic_json = openai_response_to_anthropic(&res.response, &req_model_c);
                    let sse = format_anthropic_sse(&anthropic_json);
                    let _ = tx.send(Ok(Bytes::from(sse))).await;
                }
                Err(err) => {
                    let err_ev = json!({
                        "type": "error",
                        "error": { "type": "api_error", "message": err.to_string() }
                    });
                    let _ = tx
                        .send(Ok(Bytes::from(format!("event: error\ndata: {err_ev}\n\n"))))
                        .await;
                }
            }
        });
        let mut resp = Response::new(Body::from_stream(AnthropicSseStream(rx)));
        let hdrs = resp.headers_mut();
        hdrs.insert(
            CONTENT_TYPE,
            HeaderValue::from_static("text/event-stream; charset=utf-8"),
        );
        hdrs.insert("cache-control", HeaderValue::from_static("no-cache"));
        return Ok(resp);
    }

    let res = state
        .forward_chat_completion(&group_or_model, specialty_owned.as_deref(), openai_payload)
        .await?;

    let anthropic_json = openai_response_to_anthropic(&res.response, &requested_model);
    let mut resp = Json(anthropic_json).into_response();

    let hdrs = resp.headers_mut();
    if let Ok(v) = HeaderValue::from_str(&res.group) {
        hdrs.insert("x-handler-group", v);
    }
    if let Ok(v) = HeaderValue::from_str(&res.masked_replacements.to_string()) {
        hdrs.insert("x-handler-masked-count", v);
    }
    Ok(resp)
}
