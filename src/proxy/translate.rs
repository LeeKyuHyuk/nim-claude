//! Protocol translation between the Anthropic Messages API and OpenAI
//! Chat Completions, the wire dialect NVIDIA NIM speaks.
//!
//! Transformations operate on `serde_json::Value` rather than typed models:
//! unknown fields from either side are dropped at the boundary instead of
//! causing request rejections, which keeps Claude Code upgrades from breaking
//! the proxy.

use serde_json::{Value, json};

/// A request could not be translated; safe to report to the client.
#[derive(Debug)]
pub struct TranslateError(pub String);

impl std::fmt::Display for TranslateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "request translation failed: {}", self.0)
    }
}

impl std::error::Error for TranslateError {}

fn text_of(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Array(blocks) => blocks
            .iter()
            .filter_map(|block| {
                let block = block.as_object()?;
                if block.get("type")?.as_str()? == "text" {
                    block
                        .get("text")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                } else {
                    None
                }
            })
            .collect::<Vec<_>>()
            .join(""),
        _ => String::new(),
    }
}

fn system_message(body: &Value) -> Option<Value> {
    let system = body.get("system")?;
    let text = text_of(system);
    if text.is_empty() {
        None
    } else {
        Some(json!({ "role": "system", "content": text }))
    }
}

/// Convert a `tool_use` / `tool_result` content block stream into OpenAI
/// messages, preserving order: an assistant message's `tool_calls` must be
/// answered by `role: "tool"` messages before any later user content.
fn message_to_openai(message: &Value, out: &mut Vec<Value>) -> Result<(), TranslateError> {
    let role = message
        .get("role")
        .and_then(Value::as_str)
        .ok_or_else(|| TranslateError("message is missing a role".to_string()))?
        .to_string();
    let content = message.get("content").cloned().unwrap_or(Value::Null);
    // Normalize plain-string content into a single text block so the loop
    // below only ever sees typed blocks.
    let blocks: Vec<Value> = match &content {
        Value::Array(blocks) => blocks.clone(),
        Value::String(text) => vec![json!({ "type": "text", "text": text })],
        Value::Null => Vec::new(),
        _ => {
            return Err(TranslateError(format!(
                "unsupported content shape in {role} message"
            )));
        }
    };

    let mut text_parts: Vec<Value> = Vec::new();
    let mut tool_calls: Vec<Value> = Vec::new();
    let flush_text = |text_parts: &mut Vec<Value>, out: &mut Vec<Value>| {
        if !text_parts.is_empty() {
            // Text-only turns read best as a plain string; mixed content
            // (e.g. images) keeps the typed part array.
            let text_only = text_parts.iter().all(|part| part["type"] == "text");
            let content = if text_only {
                Value::String(
                    text_parts
                        .iter()
                        .filter_map(|part| part["text"].as_str())
                        .collect::<Vec<_>>()
                        .join(""),
                )
            } else {
                Value::Array(std::mem::take(text_parts))
            };
            out.push(json!({
                "role": role,
                "content": content,
            }));
            text_parts.clear();
        }
    };

    for block in blocks {
        let block_type = block.get("type").and_then(Value::as_str).unwrap_or("");
        match block_type {
            // Reasoning blocks never replay to OpenAI-compatible providers.
            "thinking" | "redacted_thinking" => {}
            "text" => {
                if let Some(text) = block.get("text").and_then(Value::as_str) {
                    text_parts.push(json!({ "type": "text", "text": text }));
                }
            }
            "image" => {
                if let Some(part) = image_part(&block) {
                    text_parts.push(part);
                }
            }
            "tool_use" => {
                flush_text(&mut text_parts, out);
                tool_calls.push(json!({
                    "id": block.get("id").cloned().unwrap_or(Value::Null),
                    "type": "function",
                    "function": {
                        "name": block.get("name").cloned().unwrap_or(Value::Null),
                        "arguments": block
                            .get("input")
                            .map(|input| input.to_string())
                            .unwrap_or_else(|| "{}".to_string()),
                    },
                }));
            }
            "tool_result" => {
                flush_text(&mut text_parts, out);
                flush_tool_calls(&mut tool_calls, out);
                out.push(json!({
                    "role": "tool",
                    "tool_call_id": block.get("tool_use_id").cloned().unwrap_or(Value::Null),
                    "content": text_of(block.get("content").unwrap_or(&Value::Null)),
                }));
            }
            other => {
                return Err(TranslateError(format!(
                    "unsupported content block type '{other}'"
                )));
            }
        }
    }
    flush_text(&mut text_parts, out);
    flush_tool_calls(&mut tool_calls, out);
    Ok(())
}

fn flush_tool_calls(tool_calls: &mut Vec<Value>, out: &mut Vec<Value>) {
    if !tool_calls.is_empty() {
        out.push(json!({
            "role": "assistant",
            "content": Value::Null,
            "tool_calls": tool_calls,
        }));
        tool_calls.clear();
    }
}

fn image_part(block: &Value) -> Option<Value> {
    let source = block.get("source")?;
    if source.get("type")?.as_str()? != "base64" {
        return None;
    }
    let media_type = source.get("media_type")?.as_str()?;
    let data = source.get("data")?.as_str()?;
    Some(json!({
        "type": "image_url",
        "image_url": { "url": format!("data:{media_type};base64,{data}") },
    }))
}

fn tool_choice_openai(body: &Value) -> Option<Value> {
    let choice = body.get("tool_choice")?;
    match choice.get("type").and_then(Value::as_str)? {
        "auto" => Some(json!("auto")),
        "any" => Some(json!("required")),
        "none" => Some(json!("none")),
        "tool" => Some(json!({
            "type": "function",
            "function": { "name": choice.get("name").cloned().unwrap_or(Value::Null) },
        })),
        _ => None,
    }
}

/// Translate an Anthropic Messages request body into an OpenAI Chat
/// Completions body targeting `target_model`.
pub fn anthropic_to_openai_request(
    body: &Value,
    target_model: &str,
) -> Result<Value, TranslateError> {
    if !body.is_object() {
        return Err(TranslateError(
            "request body must be a JSON object".to_string(),
        ));
    }
    let mut messages: Vec<Value> = Vec::new();
    if let Some(system) = system_message(body) {
        messages.push(system);
    }
    let history = body
        .get("messages")
        .and_then(Value::as_array)
        .ok_or_else(|| TranslateError("request is missing a messages array".to_string()))?;
    for message in history {
        message_to_openai(message, &mut messages)?;
    }

    let mut request = json!({
        "model": target_model,
        "messages": messages,
        "max_tokens": body.get("max_tokens").cloned().unwrap_or(json!(4096)),
    });
    let request_obj = request
        .as_object_mut()
        .expect("request was just built as an object");
    for (anthropic_key, openai_key) in [
        ("temperature", "temperature"),
        ("top_p", "top_p"),
        ("top_k", "top_k"),
    ] {
        if let Some(value) = body.get(anthropic_key) {
            request_obj.insert(openai_key.to_string(), value.clone());
        }
    }
    if let Some(stop) = body.get("stop_sequences") {
        request_obj.insert("stop".to_string(), stop.clone());
    }
    if let Some(stream) = body.get("stream") {
        request_obj.insert("stream".to_string(), stream.clone());
    }
    if let Some(tools) = body.get("tools").and_then(Value::as_array) {
        let openai_tools: Vec<Value> = tools
            .iter()
            .filter(|tool| tool.get("input_schema").is_some())
            .map(|tool| {
                json!({
                    "type": "function",
                    "function": {
                        "name": tool.get("name").cloned().unwrap_or(Value::Null),
                        "description": tool.get("description").cloned().unwrap_or(Value::Null),
                        "parameters": tool.get("input_schema").cloned().unwrap_or(Value::Null),
                    },
                })
            })
            .collect();
        if !openai_tools.is_empty() {
            request_obj.insert("tools".to_string(), Value::Array(openai_tools));
        }
    }
    if let Some(choice) = tool_choice_openai(body) {
        request_obj.insert("tool_choice".to_string(), choice);
    }
    Ok(request)
}

/// Anthropic JSON error body for non-streaming failures.
pub fn error_body(error_type: &str, message: &str, status: u16) -> Value {
    json!({
        "type": "error",
        "error": { "type": error_type, "message": message },
        "status": status,
    })
}

/// Translate a complete OpenAI Chat Completions response into one Anthropic
/// Messages response (non-streaming path).
pub fn openai_response_to_anthropic(
    response: &Value,
    requested_model: &str,
) -> Result<Value, TranslateError> {
    let choice = response
        .get("choices")
        .and_then(Value::as_array)
        .and_then(|choices| choices.first())
        .ok_or_else(|| TranslateError("response has no choices".to_string()))?;
    let message = choice.get("message").cloned().unwrap_or(Value::Null);

    let mut blocks: Vec<Value> = Vec::new();
    if let Some(text) = message.get("content").and_then(Value::as_str)
        && !text.is_empty()
    {
        blocks.push(json!({ "type": "text", "text": text }));
    }
    if let Some(tool_calls) = message.get("tool_calls").and_then(Value::as_array) {
        for call in tool_calls {
            let input = call
                .get("function")
                .and_then(|function| function.get("arguments"))
                .and_then(|arguments| serde_json::from_str::<Value>(arguments.as_str()?).ok())
                .unwrap_or_else(|| json!({}));
            blocks.push(json!({
                "type": "tool_use",
                "id": call.get("id").cloned().unwrap_or(Value::Null),
                "name": call
                    .get("function")
                    .and_then(|function| function.get("name"))
                    .cloned()
                    .unwrap_or(Value::Null),
                "input": input,
            }));
        }
    }

    let stop_reason = match choice.get("finish_reason").and_then(Value::as_str) {
        Some("tool_calls") | Some("function_call") => "tool_use",
        Some("length") => "max_tokens",
        _ => "end_turn",
    };
    let usage = response.get("usage");
    let input_tokens = usage
        .and_then(|usage| usage.get("prompt_tokens"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let output_tokens = usage
        .and_then(|usage| usage.get("completion_tokens"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    Ok(json!({
        "id": response.get("id").cloned().unwrap_or(json!("msg_nim")),
        "type": "message",
        "role": "assistant",
        "model": requested_model,
        "content": blocks,
        "stop_reason": stop_reason,
        "stop_sequence": Value::Null,
        "usage": {
            "input_tokens": input_tokens,
            "output_tokens": output_tokens,
        },
    }))
}

/// Build the full Anthropic SSE event sequence for a *complete* OpenAI
/// response, for the buffered streaming path: the proxy waits for the whole
/// upstream answer, then replays it as a standard event stream.
pub fn streamed_events_from_response(
    response: &Value,
    requested_model: &str,
    estimated_input_tokens: u64,
) -> Result<Vec<(String, Value)>, TranslateError> {
    let message = openai_response_to_anthropic(response, requested_model)?;
    let mut events = vec![(
        "message_start".to_string(),
        json!({
            "type": "message_start",
            "message": {
                "id": message["id"].clone(),
                "type": "message",
                "role": "assistant",
                "model": requested_model,
                "content": [],
                "stop_reason": Value::Null,
                "stop_sequence": Value::Null,
                "usage": { "input_tokens": estimated_input_tokens, "output_tokens": 0 },
            },
        }),
    )];
    if let Some(blocks) = message.get("content").and_then(Value::as_array) {
        for (index, block) in blocks.iter().enumerate() {
            events.push((
                "content_block_start".to_string(),
                json!({
                    "type": "content_block_start",
                    "index": index,
                    "content_block": block,
                }),
            ));
            match block.get("type").and_then(Value::as_str) {
                Some("text") => {
                    events.push((
                        "content_block_delta".to_string(),
                        json!({
                            "type": "content_block_delta",
                            "index": index,
                            "delta": {
                                "type": "text_delta",
                                "text": block.get("text").cloned().unwrap_or(Value::Null),
                            },
                        }),
                    ));
                }
                Some("tool_use") => {
                    events.push((
                        "content_block_delta".to_string(),
                        json!({
                            "type": "content_block_delta",
                            "index": index,
                            "delta": {
                                "type": "input_json_delta",
                                "partial_json": block
                                    .get("input")
                                    .map(|input| input.to_string())
                                    .unwrap_or_else(|| "{}".to_string()),
                            },
                        }),
                    ));
                }
                _ => {}
            }
            events.push((
                "content_block_stop".to_string(),
                json!({ "type": "content_block_stop", "index": index }),
            ));
        }
    }
    events.push((
        "message_delta".to_string(),
        json!({
            "type": "message_delta",
            "delta": {
                "stop_reason": message["stop_reason"].clone(),
                "stop_sequence": Value::Null,
            },
            "usage": { "output_tokens": message["usage"]["output_tokens"].clone() },
        }),
    ));
    events.push((
        "message_stop".to_string(),
        json!({ "type": "message_stop" }),
    ));
    Ok(events)
}

/// Rough token estimate for `count_tokens`: ~4 characters per token over the
/// serialized request content. Good enough for UI hints; NIM has no
/// server-side counting endpoint.
pub fn estimate_input_tokens(body: &Value) -> u64 {
    let chars = body
        .get("messages")
        .and_then(Value::as_array)
        .map(|messages| {
            messages
                .iter()
                .filter_map(|message| message.get("content"))
                .map(|content| text_of(content).chars().count() as u64)
                .sum::<u64>()
        })
        .unwrap_or(0);
    let system = body
        .get("system")
        .map(|system| text_of(system).chars().count() as u64)
        .unwrap_or(0);
    let tools = body
        .get("tools")
        .map(|tools| tools.to_string().chars().count() as u64)
        .unwrap_or(0);
    chars / 4 + system / 4 + tools / 4
}

/// Anthropic `count_tokens` response body.
pub fn count_tokens_response(body: &Value) -> Value {
    json!({ "input_tokens": estimate_input_tokens(body) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_system_and_text_messages() {
        let body = json!({
            "model": "claude-sonnet-5",
            "max_tokens": 1024,
            "system": "You are helpful.",
            "messages": [
                { "role": "user", "content": "Hello" },
                { "role": "assistant", "content": "Hi there." },
                { "role": "user", "content": [{ "type": "text", "text": "Bye" }] },
            ],
        });

        let request = anthropic_to_openai_request(&body, "nim-model").unwrap();

        assert_eq!(request["model"], "nim-model");
        assert_eq!(request["max_tokens"], 1024);
        assert_eq!(request["messages"][0]["role"], "system");
        assert_eq!(request["messages"][0]["content"], "You are helpful.");
        assert_eq!(request["messages"][1]["content"], "Hello");
        assert_eq!(request["messages"][3]["content"], "Bye");
    }

    #[test]
    fn converts_tool_use_and_tool_result_history() {
        let body = json!({
            "model": "claude-sonnet-5",
            "max_tokens": 1024,
            "messages": [
                { "role": "user", "content": "List files" },
                { "role": "assistant", "content": [
                    { "type": "text", "text": "Checking." },
                    { "type": "tool_use", "id": "toolu_1", "name": "ls", "input": { "path": "/" } },
                ]},
                { "role": "user", "content": [
                    { "type": "tool_result", "tool_use_id": "toolu_1", "content": "a.txt" },
                ]},
            ],
        });

        let request = anthropic_to_openai_request(&body, "nim-model").unwrap();
        let messages = request["messages"].as_array().unwrap();

        // Order: user text, assistant text, assistant tool_calls, tool result.
        assert_eq!(messages[0]["content"], "List files");
        assert_eq!(messages[1]["content"], "Checking.");
        assert_eq!(messages[2]["tool_calls"][0]["id"], "toolu_1");
        assert_eq!(messages[2]["tool_calls"][0]["function"]["name"], "ls");
        assert_eq!(
            messages[2]["tool_calls"][0]["function"]["arguments"],
            r#"{"path":"/"}"#
        );
        assert_eq!(messages[3]["role"], "tool");
        assert_eq!(messages[3]["tool_call_id"], "toolu_1");
        assert_eq!(messages[3]["content"], "a.txt");
    }

    #[test]
    fn drops_thinking_blocks_from_history() {
        let body = json!({
            "model": "claude-sonnet-5",
            "max_tokens": 1024,
            "messages": [
                { "role": "assistant", "content": [
                    { "type": "thinking", "thinking": "internal", "signature": "sig" },
                    { "type": "redacted_thinking", "data": "x" },
                    { "type": "text", "text": "Visible" },
                ]},
            ],
        });

        let request = anthropic_to_openai_request(&body, "nim-model").unwrap();

        assert_eq!(request["messages"].as_array().unwrap().len(), 1);
        assert_eq!(request["messages"][0]["content"], "Visible");
    }

    #[test]
    fn maps_tools_and_tool_choice() {
        let body = json!({
            "model": "claude-sonnet-5",
            "max_tokens": 1024,
            "messages": [{ "role": "user", "content": "hi" }],
            "tools": [
                { "name": "ls", "description": "List", "input_schema": { "type": "object" } },
                { "name": "bad", "description": "No schema" },
            ],
            "tool_choice": { "type": "tool", "name": "ls" },
        });

        let request = anthropic_to_openai_request(&body, "nim-model").unwrap();

        assert_eq!(request["tools"].as_array().unwrap().len(), 1);
        assert_eq!(request["tools"][0]["type"], "function");
        assert_eq!(
            request["tools"][0]["function"]["parameters"]["type"],
            "object"
        );
        assert_eq!(request["tool_choice"]["function"]["name"], "ls");
    }

    #[test]
    fn translates_non_streaming_response() {
        let response = json!({
            "id": "chatcmpl-1",
            "choices": [{
                "message": {
                    "role": "assistant",
                    "content": "Hi",
                    "tool_calls": [
                        { "id": "call_1", "function": { "name": "ls", "arguments": "{\"path\":\"/\"}" } }
                    ],
                },
                "finish_reason": "tool_calls",
            }],
            "usage": { "prompt_tokens": 5, "completion_tokens": 7 },
        });

        let message = openai_response_to_anthropic(&response, "claude-sonnet-5").unwrap();

        assert_eq!(message["type"], "message");
        assert_eq!(message["stop_reason"], "tool_use");
        assert_eq!(message["content"][0]["type"], "text");
        assert_eq!(message["content"][1]["type"], "tool_use");
        assert_eq!(message["content"][1]["input"]["path"], "/");
        assert_eq!(message["usage"]["input_tokens"], 5);
        assert_eq!(message["usage"]["output_tokens"], 7);
    }

    #[test]
    fn estimates_tokens_from_messages_and_tools() {
        let body = json!({
            "messages": [{ "role": "user", "content": "abcdefgh ijklmnop" }],
            "tools": [{ "name": "ls" }],
        });

        let tokens = estimate_input_tokens(&body);

        // 16 message chars -> 4 tokens, tools JSON -> at least 1 token.
        assert!(tokens >= 5);
    }

    #[test]
    fn replays_complete_response_as_full_event_stream() {
        let response = json!({
            "id": "chatcmpl-1",
            "choices": [{
                "message": {
                    "role": "assistant",
                    "content": "Hi",
                    "tool_calls": [
                        { "id": "call_1", "function": { "name": "ls", "arguments": "{}" } }
                    ],
                },
                "finish_reason": "tool_calls",
            }],
            "usage": { "prompt_tokens": 5, "completion_tokens": 7 },
        });

        let events = streamed_events_from_response(&response, "claude-sonnet-5", 5).unwrap();
        let names: Vec<&str> = events.iter().map(|(name, _)| name.as_str()).collect();

        assert_eq!(
            names,
            vec![
                "message_start",
                "content_block_start",
                "content_block_delta",
                "content_block_stop",
                "content_block_start",
                "content_block_delta",
                "content_block_stop",
                "message_delta",
                "message_stop",
            ]
        );
        assert_eq!(events[0].1["message"]["usage"]["input_tokens"], 5);
        assert_eq!(events[2].1["delta"]["text"], "Hi");
        assert_eq!(events[5].1["delta"]["partial_json"], "{}");
        assert_eq!(events[7].1["delta"]["stop_reason"], "tool_use");
        assert_eq!(events[7].1["usage"]["output_tokens"], 7);
    }

    #[test]
    fn count_tokens_response_wraps_estimate() {
        let body = json!({ "messages": [{ "role": "user", "content": "hi" }] });

        let response = count_tokens_response(&body);

        assert_eq!(response["input_tokens"], 0);
    }
}
