//! Axum server exposing the Anthropic Messages API on `127.0.0.1`.
//!
//! Streaming design: requests are translated and sent to NIM with
//! `stream: false`; when the client asked for streaming, the complete answer
//! is replayed as a standard Anthropic SSE event stream. This keeps the proxy
//! free of extra stream-utility dependencies while remaining fully compatible
//! with Claude Code.

use std::sync::Arc;

use axum::Json;
use axum::body::Body;
use axum::extract::State;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use serde_json::{Value, json};

use crate::proxy::nim::{self, NimError, NimTarget};
use crate::proxy::state::AppState;
use crate::proxy::translate::{
    self, TranslateError, anthropic_to_openai_request, count_tokens_response, error_body,
    streamed_events_from_response,
};

/// Build the axum application with all proxy routes.
pub fn build_router(state: Arc<AppState>) -> axum::Router {
    axum::Router::new()
        .route("/v1/messages", post(messages))
        .route("/v1/messages/count_tokens", post(count_tokens))
        .route("/v1/models", get(models))
        .route("/health", get(health))
        .with_state(state)
}

/// Run the server until the process exits; resolves when the listener fails.
pub async fn run(state: Arc<AppState>, port: u16) -> std::io::Result<()> {
    let router = build_router(state.clone());
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
    let addr = listener.local_addr()?.to_string();
    log::info!("proxy listening on http://{addr}/v1/messages");
    state.set_status(crate::proxy::state::ServerStatus::Running { addr });
    axum::serve(listener, router).await
}

/// Serve the configured model as an OpenAI-style list; powers gateway model
/// discovery in integrations without spending any of the NIM quota.
async fn models(State(state): State<Arc<AppState>>) -> Json<Value> {
    let settings = state.snapshot_settings();
    Json(json!({
        "object": "list",
        "data": [
            { "id": settings.model, "object": "model", "owned_by": "nim-claude" }
        ],
    }))
}

async fn health(State(state): State<Arc<AppState>>) -> Json<Value> {
    let settings = state.snapshot_settings();
    Json(json!({
        "ok": true,
        "status": state.status().to_label(),
        "model": settings.model,
        "rpm_in_window": state.limiter.in_window().await,
        "rpm_limit": crate::config::MAX_REQUESTS_PER_WINDOW,
    }))
}

async fn count_tokens(State(_state): State<Arc<AppState>>, body: String) -> Response {
    match serde_json::from_str::<Value>(&body) {
        Ok(parsed) => (StatusCode::OK, Json(count_tokens_response(&parsed))).into_response(),
        Err(_) => error_response(
            StatusCode::BAD_REQUEST,
            "invalid_request_error",
            "request body is not valid JSON",
        ),
    }
}

async fn messages(State(state): State<Arc<AppState>>, body: String) -> Response {
    handle_messages(state, body).await
}

async fn handle_messages(state: Arc<AppState>, body: String) -> Response {
    let parsed = match serde_json::from_str::<Value>(&body) {
        Ok(parsed) => parsed,
        Err(_) => {
            state.counters.failed();
            return error_response(
                StatusCode::BAD_REQUEST,
                "invalid_request_error",
                "request body is not valid JSON",
            );
        }
    };
    let wants_stream = parsed
        .get("stream")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let requested_model = parsed
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or("claude")
        .to_string();

    let settings = state.snapshot_settings();
    if settings.api_key.trim().is_empty() {
        state.counters.failed();
        log::warn!("rejected request: no NIM API key configured");
        return error_response(
            StatusCode::UNAUTHORIZED,
            "authentication_error",
            "no NIM API key configured; set it on the Provider tab",
        );
    }

    // Every upstream attempt passes the 40 RPM sliding window here.
    let in_window = state.limiter.acquire().await;
    state.set_rpm_in_window(in_window);
    log::info!(
        "POST /v1/messages model={requested_model} stream={wants_stream} rpm_in_window={in_window}"
    );

    let mut request = match anthropic_to_openai_request(&parsed, &settings.model) {
        Ok(request) => request,
        Err(error) => {
            state.counters.failed();
            log::warn!("translation failed: {error}");
            return translate_error_response(&error);
        }
    };
    // The upstream call is always buffered; replay decides the wire format.
    if let Some(request_obj) = request.as_object_mut() {
        request_obj.insert("stream".to_string(), json!(false));
    }

    let target = NimTarget {
        base_url: settings.base_url.clone(),
        api_key: settings.api_key.clone(),
    };
    let client = match nim::http_client() {
        Ok(client) => client,
        Err(error) => {
            state.counters.failed();
            log::error!("client build failed: {error}");
            return nim_error_response(&error);
        }
    };
    let start = std::time::Instant::now();
    let response = match nim::complete(&client, &target, &request).await {
        Ok(response) => response,
        Err(error) => {
            state.counters.failed();
            log::error!("upstream failed: {error}");
            return nim_error_response(&error);
        }
    };
    // Record the upstream-reported usage for the Status tab metrics.
    let usage = response.get("usage");
    state.counters.record_usage(
        usage
            .and_then(|u| u.get("prompt_tokens"))
            .and_then(Value::as_u64)
            .unwrap_or(0),
        usage
            .and_then(|u| u.get("completion_tokens"))
            .and_then(Value::as_u64)
            .unwrap_or(0),
        start.elapsed(),
    );

    let estimated = translate::estimate_input_tokens(&parsed);
    if wants_stream {
        match streamed_events_from_response(&response, &requested_model, estimated) {
            Ok(events) => {
                state.counters.ok();
                sse_response(&events)
            }
            Err(error) => {
                state.counters.failed();
                log::warn!("response translation failed: {error}");
                translate_error_response(&error)
            }
        }
    } else {
        match translate::openai_response_to_anthropic(&response, &requested_model) {
            Ok(message) => {
                state.counters.ok();
                (StatusCode::OK, Json(message)).into_response()
            }
            Err(error) => {
                state.counters.failed();
                log::warn!("response translation failed: {error}");
                translate_error_response(&error)
            }
        }
    }
}

/// Render Anthropic SSE events as a complete `text/event-stream` body.
fn sse_response(events: &[(String, Value)]) -> Response {
    let mut body = String::new();
    for (name, data) in events {
        body.push_str("event: ");
        body.push_str(name);
        body.push('\n');
        body.push_str("data: ");
        body.push_str(&data.to_string());
        body.push_str("\n\n");
    }
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "text/event-stream")
        .header(header::CACHE_CONTROL, "no-cache")
        .body(Body::from(body))
        .unwrap_or_default()
}

fn translate_error_response(error: &TranslateError) -> Response {
    error_response(
        StatusCode::BAD_REQUEST,
        "invalid_request_error",
        &error.to_string(),
    )
}

fn nim_error_response(error: &NimError) -> Response {
    match error {
        NimError::Translate(inner) => translate_error_response(inner),
        NimError::Status { status, body } => {
            let status = StatusCode::from_u16(*status).unwrap_or(StatusCode::BAD_GATEWAY);
            let error_type = match status.as_u16() {
                401 | 403 => "authentication_error",
                404 => "not_found_error",
                429 => "rate_limit_error",
                400..=499 => "invalid_request_error",
                _ => "api_error",
            };
            error_response(status, error_type, body)
        }
        NimError::Transport(_) | NimError::Decode(_) => {
            error_response(StatusCode::BAD_GATEWAY, "api_error", &error.to_string())
        }
    }
}

fn error_response(status: StatusCode, error_type: &str, message: &str) -> Response {
    (
        status,
        Json(error_body(error_type, message, status.as_u16())),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sse_body_renders_anthropic_event_frames() {
        let events = vec![
            (
                "message_start".to_string(),
                json!({ "type": "message_start" }),
            ),
            (
                "message_stop".to_string(),
                json!({ "type": "message_stop" }),
            ),
        ];

        let response = sse_response(&events);

        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response.headers().get(header::CONTENT_TYPE).unwrap(),
            "text/event-stream"
        );
    }

    #[test]
    fn nim_status_errors_map_to_anthropic_error_types() {
        let unauthorized = nim_error_response(&NimError::Status {
            status: 401,
            body: "bad key".to_string(),
        });
        assert_eq!(unauthorized.status(), StatusCode::UNAUTHORIZED);

        let throttled = nim_error_response(&NimError::Status {
            status: 429,
            body: "slow down".to_string(),
        });
        assert_eq!(throttled.status(), StatusCode::TOO_MANY_REQUESTS);

        let upstream_down = nim_error_response(&NimError::Transport("refused".to_string()));
        assert_eq!(upstream_down.status(), StatusCode::BAD_GATEWAY);
    }

    /// Spawn the real router on an OS-assigned localhost port.
    async fn spawn_test_server(state: Arc<AppState>) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, build_router(state)).await;
        });
        format!("http://{addr}")
    }

    #[tokio::test]
    async fn router_serves_health_endpoint() {
        let state = AppState::new(crate::config::ProxySettings::default());
        let base = spawn_test_server(state).await;

        let response = reqwest::get(format!("{base}/health")).await.unwrap();

        assert_eq!(response.status(), StatusCode::OK);
        let body: Value = response.json().await.unwrap();
        assert_eq!(body["ok"], true);
        assert_eq!(
            body["rpm_limit"],
            crate::config::MAX_REQUESTS_PER_WINDOW as u64
        );
    }

    #[tokio::test]
    async fn messages_rejects_missing_api_key_without_upstream_call() {
        let state = AppState::new(crate::config::ProxySettings::default());
        let base = spawn_test_server(state).await;
        let client = reqwest::Client::new();

        let response = client
            .post(format!("{base}/v1/messages"))
            .json(&json!({ "model": "claude", "max_tokens": 10, "messages": [] }))
            .send()
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        let body: Value = response.json().await.unwrap();
        assert_eq!(body["error"]["type"], "authentication_error");
    }

    #[tokio::test]
    async fn models_lists_the_configured_model() {
        let state = AppState::new(crate::config::ProxySettings {
            model: "test-model".to_string(),
            ..Default::default()
        });
        let base = spawn_test_server(state).await;

        let response = reqwest::get(format!("{base}/v1/models")).await.unwrap();

        assert_eq!(response.status(), StatusCode::OK);
        let body: Value = response.json().await.unwrap();
        assert_eq!(body["object"], "list");
        assert_eq!(body["data"][0]["id"], "test-model");
    }

    #[tokio::test]
    async fn count_tokens_returns_estimate_for_valid_body() {
        let state = AppState::new(crate::config::ProxySettings::default());
        let base = spawn_test_server(state).await;
        let client = reqwest::Client::new();

        let response = client
            .post(format!("{base}/v1/messages/count_tokens"))
            .json(&json!({ "messages": [{ "role": "user", "content": "hi" }] }))
            .send()
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::OK);
        let body: Value = response.json().await.unwrap();
        assert!(body["input_tokens"].is_u64());
    }
}
