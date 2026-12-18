//! HTTP client for the NVIDIA NIM OpenAI-compatible endpoint.
//!
//! All NIM traffic funnels through this module so the 40 RPM limiter and the
//! provider settings have a single enforcement point.

use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::proxy::translate::TranslateError;

/// HTTP client timeout for upstream NIM calls.
pub const UPSTREAM_TIMEOUT: Duration = Duration::from_secs(300);

/// Errors raised while talking to the NIM endpoint.
#[derive(Debug)]
pub enum NimError {
    /// The request body could not be translated.
    Translate(TranslateError),
    /// The HTTP call itself failed (network, timeout, DNS, TLS).
    Transport(String),
    /// NIM answered with a non-2xx status.
    Status { status: u16, body: String },
    /// The response could not be decoded (invalid JSON/SSE).
    Decode(String),
}

impl std::fmt::Display for NimError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Translate(error) => write!(f, "{error}"),
            Self::Transport(message) => write!(f, "upstream request failed: {message}"),
            Self::Status { status, body } => write!(f, "upstream returned {status}: {body}"),
            Self::Decode(message) => write!(f, "upstream response could not be decoded: {message}"),
        }
    }
}

impl std::error::Error for NimError {}

impl From<TranslateError> for NimError {
    fn from(error: TranslateError) -> Self {
        Self::Translate(error)
    }
}

/// Typed view over the provider settings needed to reach NIM.
#[derive(Debug, Clone)]
pub struct NimTarget {
    pub base_url: String,
    pub api_key: String,
}

impl NimTarget {
    /// NIM endpoint URL for `path` (e.g. `/chat/completions`).
    pub fn url(&self, path: &str) -> String {
        let base = self.base_url.trim_end_matches('/');
        format!("{base}{path}")
    }
}

/// Build a configured HTTP client for upstream calls.
pub fn http_client() -> Result<reqwest::Client, NimError> {
    reqwest::Client::builder()
        .timeout(UPSTREAM_TIMEOUT)
        .build()
        .map_err(|error| NimError::Transport(error.to_string()))
}

async fn send_json(
    client: &reqwest::Client,
    target: &NimTarget,
    path: &str,
    body: &Value,
) -> Result<Value, NimError> {
    let response = client
        .post(target.url(path))
        .bearer_auth(&target.api_key)
        .json(body)
        .send()
        .await
        .map_err(|error| NimError::Transport(error.to_string()))?;
    let status = response.status().as_u16();
    let text = response
        .text()
        .await
        .map_err(|error| NimError::Transport(error.to_string()))?;
    if !(200..300).contains(&status) {
        return Err(NimError::Status {
            status,
            body: truncate_body(&text),
        });
    }
    serde_json::from_str(&text).map_err(|error| NimError::Decode(error.to_string()))
}

/// Call `GET /models` and return the model id list; powers the GUI Test button.
pub async fn list_models(
    client: &reqwest::Client,
    target: &NimTarget,
) -> Result<Vec<String>, NimError> {
    let response = client
        .get(target.url("/models"))
        .bearer_auth(&target.api_key)
        .send()
        .await
        .map_err(|error| NimError::Transport(error.to_string()))?;
    let status = response.status().as_u16();
    let text = response
        .text()
        .await
        .map_err(|error| NimError::Transport(error.to_string()))?;
    if !(200..300).contains(&status) {
        return Err(NimError::Status {
            status,
            body: truncate_body(&text),
        });
    }
    let parsed: Value =
        serde_json::from_str(&text).map_err(|error| NimError::Decode(error.to_string()))?;
    let models = parsed
        .get("data")
        .and_then(Value::as_array)
        .ok_or_else(|| NimError::Decode("model list has no data array".to_string()))?;
    Ok(models
        .iter()
        .filter_map(|model| model.get("id").and_then(Value::as_str).map(str::to_string))
        .collect())
}

/// Issue a non-streaming chat completion; returns the raw OpenAI response.
pub async fn complete(
    client: &reqwest::Client,
    target: &NimTarget,
    request: &Value,
) -> Result<Value, NimError> {
    send_json(client, target, "/chat/completions", request).await
}

/// Pure throughput estimate for the provider speed probe.
pub fn tokens_per_second(completion_tokens: u64, elapsed: Duration) -> f64 {
    let seconds = elapsed.as_secs_f64();
    if seconds <= 0.0 {
        0.0
    } else {
        completion_tokens as f64 / seconds
    }
}

/// Tiny completion probe used to answer "how many tok/s right now?": issues a
/// bounded-length completion and divides reported output tokens by wall time.
pub async fn speed_probe(
    client: &reqwest::Client,
    target: &NimTarget,
    model: &str,
) -> Result<f64, NimError> {
    let request = json!({
        "model": model,
        "messages": [{ "role": "user", "content": "Count from 1 to 20, separated by spaces." }],
        "max_tokens": 128,
    });
    let start = Instant::now();
    let response = send_json(client, target, "/chat/completions", &request).await?;
    let elapsed = start.elapsed();
    let tokens = response
        .get("usage")
        .and_then(|usage| usage.get("completion_tokens"))
        .and_then(Value::as_u64)
        .ok_or_else(|| NimError::Decode("probe response has no usage".to_string()))?;
    Ok(tokens_per_second(tokens, elapsed))
}

/// Clamp an upstream error body so logs stay readable.
fn truncate_body(body: &str) -> String {
    const MAX: usize = 500;
    if body.chars().count() <= MAX {
        body.to_string()
    } else {
        let mut truncated: String = body.chars().take(MAX).collect();
        truncated.push('…');
        truncated
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_urls_from_base_without_double_slashes() {
        let target = NimTarget {
            base_url: "https://example.invalid/v1/".to_string(),
            api_key: "key".to_string(),
        };
        assert_eq!(
            target.url("/chat/completions"),
            "https://example.invalid/v1/chat/completions"
        );
        assert_eq!(target.url("/models"), "https://example.invalid/v1/models");
    }

    #[test]
    fn truncates_long_error_bodies() {
        let long = "x".repeat(1000);
        let truncated = truncate_body(&long);
        assert_eq!(truncated.chars().count(), 501);
        assert!(truncated.ends_with('…'));
        assert_eq!(truncate_body("short"), "short");
    }

    #[test]
    fn tokens_per_second_divides_tokens_by_elapsed_time() {
        let rate = tokens_per_second(100, Duration::from_millis(500));
        assert!((rate - 200.0).abs() < f64::EPSILON);
    }

    #[test]
    fn tokens_per_second_never_divides_by_zero() {
        assert_eq!(tokens_per_second(100, Duration::ZERO), 0.0);
    }
}
