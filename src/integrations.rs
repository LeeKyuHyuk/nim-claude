//! Client integrations: point Claude Code surfaces at the local proxy.
//!
//! Modeled on free-claude-code's harnesses, simplified for nim-claude's
//! single-provider world: one proxy port, no proxy-side auth (the proxy holds
//! the NIM key itself), so integrations install a fixed placeholder token.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

/// Placeholder bearer token for surfaces that require one. The proxy ignores
/// incoming auth headers; the real NIM key never leaves this app's config.
pub const PROXY_AUTH_TOKEN: &str = "nim-claude-local";

pub const ENV_BASE_URL: &str = "ANTHROPIC_BASE_URL";
pub const ENV_AUTH_TOKEN: &str = "ANTHROPIC_AUTH_TOKEN";

const VSCODE_ENV_KEY: &str = "claudeCode.environmentVariables";
const VSCODE_LOGIN_KEY: &str = "claudeCode.disableLoginPrompt";

/// Keys this app owns inside the Claude Desktop third-party gateway config.
const DESKTOP_KEYS: [&str; 6] = [
    "inferenceProvider",
    "inferenceGatewayBaseUrl",
    "inferenceCredentialKind",
    "inferenceGatewayApiKey",
    "inferenceGatewayAuthScheme",
    "modelDiscoveryEnabled",
];

const ONBOARDING_KEY: &str = "hasCompletedOnboarding";

/// Well-known client config locations for the current platform.
#[derive(Debug, Clone)]
pub struct IntegrationPaths {
    pub claude_state: PathBuf,
    pub vscode_settings: PathBuf,
    pub desktop_config: PathBuf,
}

impl IntegrationPaths {
    /// Platform-aware defaults (macOS, Windows, Linux/XDG), mirroring the
    /// layouts the real clients use.
    pub fn detect() -> Option<Self> {
        let home = std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from)?;
        let roaming = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join("AppData").join("Roaming"));
        let app_support = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| {
                if cfg!(target_os = "macos") {
                    home.join("Library").join("Application Support")
                } else if cfg!(target_os = "windows") {
                    roaming
                } else {
                    home.join(".config")
                }
            });
        Some(Self {
            claude_state: home.join(".claude.json"),
            vscode_settings: app_support.join("Code").join("User").join("settings.json"),
            desktop_config: app_support
                .join("Claude-3p")
                .join("claude_desktop_config.json"),
        })
    }
}

#[derive(Debug)]
pub enum IntegrationError {
    Io(std::io::Error),
    /// The target file exists but is not a strict JSON object (e.g. JSONC
    /// with comments) or has an unexpected shape.
    Shape(String),
}

impl std::fmt::Display for IntegrationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => write!(f, "config file I/O failed: {error}"),
            Self::Shape(message) => write!(f, "{message}"),
        }
    }
}

impl std::error::Error for IntegrationError {}

impl From<std::io::Error> for IntegrationError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

fn from_json(error: serde_json::Error, path: &Path) -> IntegrationError {
    IntegrationError::Shape(format!(
        "{} is not valid strict JSON (comments are not supported): {error}",
        path.display()
    ))
}

/// Read a JSON object; a missing file reads as an empty object.
fn read_object(path: &Path) -> Result<serde_json::Map<String, Value>, IntegrationError> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(serde_json::Map::new());
        }
        Err(error) => return Err(error.into()),
    };
    // Tolerate a UTF-8 BOM, which Windows editors prepend.
    let text = String::from_utf8_lossy(&bytes);
    let text = text.trim_start_matches('\u{feff}');
    let document: Value = serde_json::from_str(text).map_err(|error| from_json(error, path))?;
    match document {
        Value::Object(map) => Ok(map),
        _ => Err(IntegrationError::Shape(format!(
            "{} must contain a JSON object",
            path.display()
        ))),
    }
}

/// Write a JSON object atomically (temp file + rename) with 2-space indent.
fn write_json_atomic(
    path: &Path,
    document: &serde_json::Map<String, Value>,
) -> Result<(), IntegrationError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let body = format!(
        "{}\n",
        serde_json::to_string_pretty(document).unwrap_or_default()
    );
    let tmp = path.with_extension("json.nim-claude-tmp");
    std::fs::write(&tmp, body)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// Environment a Claude Code surface needs to route through the proxy.
pub fn proxy_env_values(port: u16) -> Vec<(&'static str, String)> {
    vec![
        (ENV_BASE_URL, format!("http://127.0.0.1:{port}")),
        (ENV_AUTH_TOKEN, PROXY_AUTH_TOKEN.to_string()),
    ]
}

/// One-line shell command that launches `claude` pointed at the local proxy,
/// written for the current OS's default shell (POSIX-style on macOS/Linux,
/// PowerShell on Windows).
pub fn cli_launch_command(port: u16) -> String {
    let base_url = format!("http://127.0.0.1:{port}");
    if cfg!(target_os = "windows") {
        format!(
            "$env:{ENV_BASE_URL}=\"{base_url}\"; $env:{ENV_AUTH_TOKEN}=\"{PROXY_AUTH_TOKEN}\"; claude"
        )
    } else {
        format!("{ENV_BASE_URL}={base_url} {ENV_AUTH_TOKEN}={PROXY_AUTH_TOKEN} claude")
    }
}

// -- Claude Code onboarding ---------------------------------------------------

/// True when Claude Code's first-run setup is already marked complete.
pub fn onboarding_status_at(path: &Path) -> Result<bool, IntegrationError> {
    Ok(read_object(path)?
        .get(ONBOARDING_KEY)
        .and_then(Value::as_bool)
        == Some(true))
}

/// Mark first-run setup complete; returns whether the file changed.
pub fn complete_onboarding_at(path: &Path) -> Result<bool, IntegrationError> {
    let mut document = read_object(path)?;
    if document.get(ONBOARDING_KEY).and_then(Value::as_bool) == Some(true) {
        return Ok(false);
    }
    document.insert(ONBOARDING_KEY.to_string(), json!(true));
    write_json_atomic(path, &document)?;
    Ok(true)
}

// -- Claude Code in VS Code ---------------------------------------------------

fn vscode_entries(
    document: &serde_json::Map<String, Value>,
    path: &Path,
) -> Result<Vec<Value>, IntegrationError> {
    match document.get(VSCODE_ENV_KEY) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(entries)) => {
            for entry in entries {
                let valid = entry.as_object().is_some_and(|entry| {
                    entry.get("name").is_some_and(Value::is_string)
                        && entry.get("value").is_some_and(Value::is_string)
                });
                if !valid {
                    return Err(IntegrationError::Shape(format!(
                        "{}: {} entries require string name and value",
                        path.display(),
                        VSCODE_ENV_KEY
                    )));
                }
            }
            Ok(entries.clone())
        }
        Some(_) => Err(IntegrationError::Shape(format!(
            "{}: {} must be an array",
            path.display(),
            VSCODE_ENV_KEY
        ))),
    }
}

fn vscode_env_map(entries: &[Value]) -> Vec<(String, String)> {
    entries
        .iter()
        .filter_map(|entry| {
            let name = entry.get("name")?.as_str()?.to_string();
            let value = entry.get("value")?.as_str()?.to_string();
            Some((name, value))
        })
        .collect()
}

fn vscode_expected(port: u16) -> Vec<(String, String)> {
    proxy_env_values(port)
        .into_iter()
        .map(|(name, value)| (name.to_string(), value))
        .collect()
}

/// True when the login prompt is disabled and every expected env entry matches.
pub fn vscode_connected_at(path: &Path, port: u16) -> Result<bool, IntegrationError> {
    let document = read_object(path)?;
    if document.get(VSCODE_LOGIN_KEY).and_then(Value::as_bool) != Some(true) {
        return Ok(false);
    }
    let current = vscode_env_map(&vscode_entries(&document, path)?);
    Ok(vscode_expected(port)
        .iter()
        .all(|(name, value)| current.iter().any(|(n, v)| n == name && v == value)))
}

/// Install (or refresh) the proxy environment in VS Code settings; preserves
/// unrelated entries. Returns whether the file changed.
pub fn vscode_connect_at(path: &Path, port: u16) -> Result<bool, IntegrationError> {
    let mut document = read_object(path)?;
    let mut entries = vscode_entries(&document, path)?;
    let before = serde_json::to_string(&document).unwrap_or_default();

    document.insert(VSCODE_LOGIN_KEY.to_string(), json!(true));
    let expected = vscode_expected(port);
    for (name, value) in &expected {
        match entries
            .iter_mut()
            .find(|entry| entry.get("name").and_then(Value::as_str) == Some(name))
        {
            Some(entry) => entry["value"] = json!(value),
            None => entries.push(json!({ "name": name, "value": value })),
        }
    }
    document.insert(VSCODE_ENV_KEY.to_string(), Value::Array(entries));

    let changed = serde_json::to_string(&document).unwrap_or_default() != before;
    if changed {
        write_json_atomic(path, &document)?;
    }
    Ok(changed)
}

/// Remove the proxy environment from VS Code settings; unrelated entries are
/// preserved. Returns whether the file changed.
pub fn vscode_disconnect_at(path: &Path, port: u16) -> Result<bool, IntegrationError> {
    let mut document = read_object(path)?;
    let entries = vscode_entries(&document, path)?;
    let before = serde_json::to_string(&document).unwrap_or_default();

    document.remove(VSCODE_LOGIN_KEY);
    let expected: Vec<String> = vscode_expected(port)
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    let retained: Vec<Value> = entries
        .into_iter()
        .filter(|entry| {
            let name = entry.get("name").and_then(Value::as_str).unwrap_or("");
            !expected.iter().any(|expected| expected == name)
        })
        .collect();
    if retained.is_empty() {
        document.remove(VSCODE_ENV_KEY);
    } else {
        document.insert(VSCODE_ENV_KEY.to_string(), Value::Array(retained));
    }

    let changed = serde_json::to_string(&document).unwrap_or_default() != before;
    if changed {
        write_json_atomic(path, &document)?;
    }
    Ok(changed)
}

// -- Claude Code in the Claude desktop app ------------------------------------

fn desktop_values(port: u16) -> serde_json::Map<String, Value> {
    let mut values = serde_json::Map::new();
    values.insert("inferenceProvider".to_string(), json!("gateway"));
    values.insert(
        "inferenceGatewayBaseUrl".to_string(),
        json!(format!("http://127.0.0.1:{port}")),
    );
    values.insert("inferenceCredentialKind".to_string(), json!("static"));
    values.insert(
        "inferenceGatewayApiKey".to_string(),
        json!(PROXY_AUTH_TOKEN),
    );
    values.insert("inferenceGatewayAuthScheme".to_string(), json!("bearer"));
    values.insert("modelDiscoveryEnabled".to_string(), json!(true));
    values
}

/// True when every gateway key in the Desktop config matches the proxy.
pub fn desktop_connected_at(path: &Path, port: u16) -> Result<bool, IntegrationError> {
    let document = read_object(path)?;
    let expected = desktop_values(port);
    Ok(expected
        .iter()
        .all(|(key, value)| document.get(key) == Some(value)))
}

/// Write the third-party gateway config for the Claude desktop app; merges
/// into any existing config. Returns whether the file changed.
pub fn desktop_connect_at(path: &Path, port: u16) -> Result<bool, IntegrationError> {
    let mut document = read_object(path)?;
    let values = desktop_values(port);
    let changed = values
        .iter()
        .any(|(key, value)| document.get(key) != Some(value));
    if changed {
        for (key, value) in values {
            document.insert(key, value);
        }
        write_json_atomic(path, &document)?;
    }
    Ok(changed)
}

/// Remove the gateway keys; unrelated Desktop settings are preserved.
/// Returns whether the file changed.
pub fn desktop_disconnect_at(path: &Path) -> Result<bool, IntegrationError> {
    let mut document = read_object(path)?;
    let changed = DESKTOP_KEYS.iter().any(|key| document.get(*key).is_some());
    if changed {
        for key in DESKTOP_KEYS {
            document.remove(key);
        }
        write_json_atomic(path, &document)?;
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(label: &str) -> PathBuf {
        let unique = format!(
            "nim-claude-int-{}-{}-{}",
            label,
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or_default(),
        );
        std::env::temp_dir().join(unique)
    }

    #[test]
    fn onboarding_completes_idempotently() {
        let path = temp_path("onboarding");

        assert!(!onboarding_status_at(&path).unwrap());
        assert!(complete_onboarding_at(&path).unwrap());
        assert!(!complete_onboarding_at(&path).unwrap());
        assert!(onboarding_status_at(&path).unwrap());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn onboarding_preserves_existing_document_keys() {
        let path = temp_path("onboarding-keep");
        std::fs::write(&path, r#"{"projects": {}, "theme": "dark"}"#).unwrap();

        complete_onboarding_at(&path).unwrap();
        let document = read_object(&path).unwrap();

        assert_eq!(document["theme"], "dark");
        assert_eq!(document["hasCompletedOnboarding"], true);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn vscode_connect_then_status_then_disconnect() {
        let path = temp_path("vscode");

        assert!(!vscode_connected_at(&path, 8090).unwrap());
        assert!(vscode_connect_at(&path, 8090).unwrap());
        // Refreshing with the same port is a no-op.
        assert!(!vscode_connect_at(&path, 8090).unwrap());
        assert!(vscode_connected_at(&path, 8090).unwrap());
        // A port change is detected and re-applied.
        assert!(!vscode_connected_at(&path, 9000).unwrap());
        assert!(vscode_connect_at(&path, 9000).unwrap());
        assert!(vscode_connected_at(&path, 9000).unwrap());

        assert!(vscode_disconnect_at(&path, 9000).unwrap());
        assert!(!vscode_disconnect_at(&path, 9000).unwrap());
        assert!(!vscode_connected_at(&path, 9000).unwrap());
        let document = read_object(&path).unwrap();
        assert!(document.get(VSCODE_ENV_KEY).is_none());
        assert!(document.get(VSCODE_LOGIN_KEY).is_none());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn vscode_connect_preserves_unrelated_entries() {
        let path = temp_path("vscode-keep");
        std::fs::write(
            &path,
            r#"{"editor.fontSize": 14, "claudeCode.environmentVariables": [
                {"name": "MY_VAR", "value": "keep"}]}"#,
        )
        .unwrap();

        vscode_connect_at(&path, 8090).unwrap();
        let document = read_object(&path).unwrap();
        let entries = document[VSCODE_ENV_KEY].as_array().unwrap();

        assert_eq!(document["editor.fontSize"], 14);
        assert!(
            entries
                .iter()
                .any(|e| e["name"] == "MY_VAR" && e["value"] == "keep")
        );
        assert!(entries.iter().any(|e| e["name"] == ENV_BASE_URL));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn vscode_rejects_malformed_env_entries() {
        let path = temp_path("vscode-bad");
        std::fs::write(
            &path,
            r#"{"claudeCode.environmentVariables": [{"name": 1}]}"#,
        )
        .unwrap();

        let error = vscode_connect_at(&path, 8090).unwrap_err();
        assert!(matches!(error, IntegrationError::Shape(_)));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn vscode_reports_jsonc_files_as_unsupported() {
        let path = temp_path("vscode-jsonc");
        std::fs::write(&path, "{ // comment\n\"a\": 1\n}").unwrap();

        let error = vscode_connected_at(&path, 8090).unwrap_err();
        assert!(error.to_string().contains("strict JSON"));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn desktop_connect_then_status_then_disconnect() {
        let path = temp_path("desktop");

        assert!(!desktop_connected_at(&path, 8090).unwrap());
        assert!(desktop_connect_at(&path, 8090).unwrap());
        assert!(!desktop_connect_at(&path, 8090).unwrap());
        assert!(desktop_connected_at(&path, 8090).unwrap());
        let document = read_object(&path).unwrap();
        assert_eq!(document["inferenceProvider"], "gateway");
        assert_eq!(document["inferenceGatewayBaseUrl"], "http://127.0.0.1:8090");
        assert_eq!(document["inferenceGatewayAuthScheme"], "bearer");

        assert!(desktop_disconnect_at(&path).unwrap());
        assert!(!desktop_disconnect_at(&path).unwrap());
        let document = read_object(&path).unwrap();
        assert!(document.is_empty());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn desktop_connect_preserves_unrelated_keys() {
        let path = temp_path("desktop-keep");
        std::fs::write(&path, r#"{"userSetting": "keep"}"#).unwrap();

        desktop_connect_at(&path, 8090).unwrap();
        desktop_disconnect_at(&path).unwrap();
        let document = read_object(&path).unwrap();

        assert_eq!(document["userSetting"], "keep");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn read_object_tolerates_a_utf8_bom() {
        let path = temp_path("bom");
        let mut body = "\u{feff}".to_string();
        body.push_str(r#"{"hasCompletedOnboarding": true}"#);
        std::fs::write(&path, body).unwrap();

        assert!(onboarding_status_at(&path).unwrap());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn proxy_env_values_target_the_local_proxy() {
        let values = proxy_env_values(8090);

        assert_eq!(
            values[0],
            (ENV_BASE_URL, "http://127.0.0.1:8090".to_string())
        );
        assert_eq!(values[1].0, ENV_AUTH_TOKEN);
        assert_eq!(values[1].1, PROXY_AUTH_TOKEN);
    }

    #[test]
    fn cli_launch_command_points_claude_at_the_proxy() {
        let command = cli_launch_command(8090);

        assert!(command.contains("http://127.0.0.1:8090"));
        assert!(command.contains(ENV_BASE_URL));
        assert!(command.contains(ENV_AUTH_TOKEN));
        assert!(command.contains(PROXY_AUTH_TOKEN));
        assert!(command.ends_with("claude"));
    }
}
