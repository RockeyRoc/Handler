use std::sync::Arc;

use axum::extract::State;
use axum::http::{header::CONTENT_TYPE, HeaderMap, HeaderValue};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Value};

use crate::error::GatewayResult;
use crate::server::GatewayState;

/// Converts an OpenAI Responses API (`POST /v1/responses`) request payload into standard
/// OpenAI `/v1/chat/completions` format so Codex CLI (v0.171+ `wire_api = "responses"`) can run
/// seamlessly over ANY Handler-connected model/route (DeepSeek, Gemini, Qwen, Ollama, OpenAI, etc.).
pub fn responses_request_to_chat(payload: &Value) -> Value {
    let mut messages: Vec<Value> = Vec::new();

    if let Some(instr) = payload
        .get("instructions")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        messages.push(json!({ "role": "system", "content": instr }));
    }

    match payload.get("input") {
        Some(Value::String(s)) => {
            messages.push(json!({ "role": "user", "content": s }));
        }
        Some(Value::Array(items)) => {
            for item in items {
                let item_type = item.get("type").and_then(Value::as_str).unwrap_or("message");
                match item_type {
                    "message" => {
                        let raw_role = item.get("role").and_then(Value::as_str).unwrap_or("user");
                        let role = match raw_role {
                            "developer" | "system" => "system",
                            "assistant" => "assistant",
                            _ => "user",
                        };
                        let text = extract_responses_content(item.get("content"));
                        if !text.is_empty() {
                            messages.push(json!({ "role": role, "content": text }));
                        }
                    }
                    "function_call" => {
                        let call_id = item
                            .get("call_id")
                            .or_else(|| item.get("id"))
                            .and_then(Value::as_str)
                            .unwrap_or("call_1");
                        let name = item.get("name").and_then(Value::as_str).unwrap_or("tool");
                        let args = match item.get("arguments") {
                            Some(Value::String(s)) => s.clone(),
                            Some(other) => other.to_string(),
                            None => "{}".to_string(),
                        };
                        let tc = json!({
                            "id": call_id,
                            "type": "function",
                            "function": { "name": name, "arguments": args }
                        });
                        // Coalesce consecutive assistant function_calls into one assistant turn
                        if let Some(last) = messages.last_mut() {
                            if last.get("role").and_then(Value::as_str) == Some("assistant")
                                && last.get("tool_calls").is_some()
                            {
                                if let Some(arr) = last["tool_calls"].as_array_mut() {
                                    arr.push(tc);
                                    continue;
                                }
                            }
                        }
                        messages.push(json!({
                            "role": "assistant",
                            "content": Value::Null,
                            "tool_calls": [tc]
                        }));
                    }
                    "function_call_output" => {
                        let call_id = item
                            .get("call_id")
                            .and_then(Value::as_str)
                            .unwrap_or("call_1");
                        let output = match item.get("output") {
                            Some(Value::String(s)) => s.clone(),
                            Some(other) => extract_responses_content(Some(other)),
                            None => String::new(),
                        };
                        messages.push(json!({
                            "role": "tool",
                            "tool_call_id": call_id,
                            "content": output
                        }));
                    }
                    _ => {
                        // Ignore reasoning/summary items or convert fallback text if present
                        if let Some(text) = item.get("text").and_then(Value::as_str) {
                            if !text.trim().is_empty() {
                                messages.push(json!({ "role": "user", "content": text }));
                            }
                        }
                    }
                }
            }
        }
        _ => {}
    }

    if messages.is_empty() {
        messages.push(json!({ "role": "user", "content": "Hello" }));
    }

    let mut out = json!({
        "model": payload.get("model").and_then(Value::as_str).unwrap_or("active"),
        "messages": messages,
        "stream": false,
    });

    if let Some(max_tok) = payload
        .get("max_output_tokens")
        .or_else(|| payload.get("max_tokens"))
        .and_then(Value::as_u64)
    {
        out["max_tokens"] = json!(max_tok);
    }
    if let Some(temp) = payload.get("temperature").and_then(Value::as_f64) {
        out["temperature"] = json!(temp);
    }

    if let Some(tools) = payload.get("tools").and_then(Value::as_array) {
        let mut mapped_tools: Vec<Value> = Vec::new();
        for t in tools {
            let ttype = t.get("type").and_then(Value::as_str).unwrap_or("");
            if ttype == "function" {
                let name = t.get("name").and_then(Value::as_str).unwrap_or("");
                if name.is_empty() {
                    continue;
                }
                mapped_tools.push(json!({
                    "type": "function",
                    "function": {
                        "name": name,
                        "description": t.get("description").and_then(Value::as_str).unwrap_or(""),
                        "parameters": t.get("parameters").cloned().unwrap_or_else(|| json!({"type": "object", "properties": {}})),
                    }
                }));
            }
        }
        if !mapped_tools.is_empty() {
            out["tools"] = Value::Array(mapped_tools);
        }
    }

    out
}

fn extract_responses_content(content: Option<&Value>) -> String {
    let Some(val) = content else {
        return String::new();
    };
    if let Some(s) = val.as_str() {
        return s.to_string();
    }
    if let Some(arr) = val.as_array() {
        let parts: Vec<String> = arr
            .iter()
            .filter_map(|p| {
                p.get("text")
                    .and_then(Value::as_str)
                    .map(ToString::to_string)
                    .or_else(|| p.as_str().map(ToString::to_string))
            })
            .collect();
        return parts.join("\n");
    }
    val.to_string()
}

/// Converts a standard OpenAI Chat Completion response into an OpenAI Responses API JSON object
/// (supporting both text output and function tool calls).
pub fn chat_response_to_responses(chat_resp: &Value, requested_model: &str) -> Value {
    let resp_id = chat_resp
        .get("id")
        .and_then(Value::as_str)
        .map(|s| format!("resp_{}", s.trim_start_matches("chatcmpl-")))
        .unwrap_or_else(|| format!("resp_{}", &uuid::Uuid::new_v4().simple().to_string()[..12]));
    let choice = chat_resp
        .get("choices")
        .and_then(Value::as_array)
        .and_then(|a| a.first());
    let msg = choice.and_then(|c| c.get("message"));

    let mut output_items: Vec<Value> = Vec::new();
    let mut output_text_joined = String::new();

    if let Some(text) = msg
        .and_then(|m| m.get("content"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
    {
        output_text_joined.push_str(text);
        output_items.push(json!({
            "id": format!("msg_{}", &uuid::Uuid::new_v4().simple().to_string()[..10]),
            "type": "message",
            "status": "completed",
            "role": "assistant",
            "content": [{
                "type": "output_text",
                "text": text,
                "annotations": []
            }]
        }));
    }

    if let Some(tcs) = msg.and_then(|m| m.get("tool_calls")).and_then(Value::as_array) {
        for (idx, tc) in tcs.iter().enumerate() {
            let call_id = tc
                .get("id")
                .and_then(Value::as_str)
                .map(ToString::to_string)
                .unwrap_or_else(|| format!("call_{idx}"));
            let name = tc
                .get("function")
                .and_then(|f| f.get("name"))
                .and_then(Value::as_str)
                .unwrap_or("tool");
            let arguments = tc
                .get("function")
                .and_then(|f| f.get("arguments"))
                .and_then(Value::as_str)
                .unwrap_or("{}");
            output_items.push(json!({
                "id": format!("fc_{}", &uuid::Uuid::new_v4().simple().to_string()[..10]),
                "type": "function_call",
                "status": "completed",
                "call_id": call_id,
                "name": name,
                "arguments": arguments
            }));
        }
    }

    let in_tok = chat_resp
        .get("usage")
        .and_then(|u| u.get("prompt_tokens"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let out_tok = chat_resp
        .get("usage")
        .and_then(|u| u.get("completion_tokens"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let tot_tok = chat_resp
        .get("usage")
        .and_then(|u| u.get("total_tokens"))
        .and_then(Value::as_u64)
        .unwrap_or(in_tok + out_tok);

    json!({
        "id": resp_id,
        "object": "response",
        "status": "completed",
        "model": requested_model,
        "output": output_items,
        "output_text": output_text_joined,
        "usage": {
            "input_tokens": in_tok,
            "output_tokens": out_tok,
            "total_tokens": tot_tok
        }
    })
}

/// Renders a completed Responses API object as the exact SSE event stream expected by Codex CLI.
pub fn format_responses_sse(resp_obj: &Value) -> String {
    let mut out = String::new();
    let resp_id = resp_obj
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or("resp_1");
    let model = resp_obj
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or("active");

    let created = json!({
        "type": "response.created",
        "response": {
            "id": resp_id,
            "object": "response",
            "status": "in_progress",
            "model": model,
            "output": []
        }
    });
    out.push_str(&format!("event: response.created\ndata: {created}\n\n"));

    if let Some(items) = resp_obj.get("output").and_then(Value::as_array) {
        for (out_idx, item) in items.iter().enumerate() {
            let item_id = item
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or("item_0");
            match item.get("type").and_then(Value::as_str) {
                Some("message") => {
                    let text = item
                        .get("content")
                        .and_then(Value::as_array)
                        .and_then(|a| a.first())
                        .and_then(|c| c.get("text"))
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    let added = json!({
                        "type": "response.output_item.added",
                        "output_index": out_idx,
                        "item": {
                            "id": item_id,
                            "type": "message",
                            "status": "in_progress",
                            "role": "assistant",
                            "content": []
                        }
                    });
                    let part_added = json!({
                        "type": "response.content_part.added",
                        "item_id": item_id,
                        "output_index": out_idx,
                        "content_index": 0,
                        "part": { "type": "output_text", "text": "", "annotations": [] }
                    });
                    let delta = json!({
                        "type": "response.output_text.delta",
                        "item_id": item_id,
                        "output_index": out_idx,
                        "content_index": 0,
                        "delta": text
                    });
                    let text_done = json!({
                        "type": "response.output_text.done",
                        "item_id": item_id,
                        "output_index": out_idx,
                        "content_index": 0,
                        "text": text
                    });
                    let part_done = json!({
                        "type": "response.content_part.done",
                        "item_id": item_id,
                        "output_index": out_idx,
                        "content_index": 0,
                        "part": { "type": "output_text", "text": text, "annotations": [] }
                    });
                    let item_done = json!({
                        "type": "response.output_item.done",
                        "output_index": out_idx,
                        "item": item
                    });
                    out.push_str(&format!("event: response.output_item.added\ndata: {added}\n\n"));
                    out.push_str(&format!("event: response.content_part.added\ndata: {part_added}\n\n"));
                    out.push_str(&format!("event: response.output_text.delta\ndata: {delta}\n\n"));
                    out.push_str(&format!("event: response.output_text.done\ndata: {text_done}\n\n"));
                    out.push_str(&format!("event: response.content_part.done\ndata: {part_done}\n\n"));
                    out.push_str(&format!("event: response.output_item.done\ndata: {item_done}\n\n"));
                }
                Some("function_call") => {
                    let call_id = item.get("call_id").and_then(Value::as_str).unwrap_or("call_0");
                    let name = item.get("name").and_then(Value::as_str).unwrap_or("tool");
                    let args = item.get("arguments").and_then(Value::as_str).unwrap_or("{}");
                    let added = json!({
                        "type": "response.output_item.added",
                        "output_index": out_idx,
                        "item": {
                            "id": item_id,
                            "type": "function_call",
                            "status": "in_progress",
                            "call_id": call_id,
                            "name": name,
                            "arguments": ""
                        }
                    });
                    let delta = json!({
                        "type": "response.function_call_arguments.delta",
                        "item_id": item_id,
                        "output_index": out_idx,
                        "delta": args
                    });
                    let args_done = json!({
                        "type": "response.function_call_arguments.done",
                        "item_id": item_id,
                        "output_index": out_idx,
                        "arguments": args
                    });
                    let item_done = json!({
                        "type": "response.output_item.done",
                        "output_index": out_idx,
                        "item": item
                    });
                    out.push_str(&format!("event: response.output_item.added\ndata: {added}\n\n"));
                    out.push_str(&format!("event: response.function_call_arguments.delta\ndata: {delta}\n\n"));
                    out.push_str(&format!("event: response.function_call_arguments.done\ndata: {args_done}\n\n"));
                    out.push_str(&format!("event: response.output_item.done\ndata: {item_done}\n\n"));
                }
                _ => {}
            }
        }
    }

    let completed = json!({
        "type": "response.completed",
        "response": resp_obj
    });
    out.push_str(&format!("event: response.completed\ndata: {completed}\n\n"));
    out
}

/// Axum handler implementing `POST /v1/responses` (OpenAI Responses API <-> Handler Unified Gateway).
pub async fn handle_openai_responses(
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
        .unwrap_or("active")
        .to_string();

    let group_or_model = headers
        .get("x-handler-group")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .unwrap_or_else(|| requested_model.clone());

    let specialty = headers
        .get("x-handler-specialty")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let chat_payload = responses_request_to_chat(&payload);
    let res = state
        .forward_chat_completion(&group_or_model, specialty, chat_payload)
        .await?;

    let resp_obj = chat_response_to_responses(&res.response, &requested_model);
    let mut resp = if want_stream {
        let sse = format_responses_sse(&resp_obj);
        ([(CONTENT_TYPE, "text/event-stream; charset=utf-8")], sse).into_response()
    } else {
        Json(resp_obj).into_response()
    };

    let hdrs = resp.headers_mut();
    if let Ok(v) = HeaderValue::from_str(&res.group) {
        hdrs.insert("x-handler-group", v);
    }
    if let Ok(v) = HeaderValue::from_str(&res.model) {
        hdrs.insert("x-handler-model", v);
    }
    if let Ok(v) = HeaderValue::from_str(&res.masked_replacements.to_string()) {
        hdrs.insert("x-handler-masked-count", v);
    }
    Ok(resp)
}
