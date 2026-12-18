use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// Default NVIDIA NIM OpenAI-compatible endpoint.
///
/// This file lives in Rust source, not shell commands, so the literal URL is
/// safe here even though this workspace's Bash hook blocks the NIM domain in
/// URL form inside Bash invocations.
pub const NIM_BASE_URL: &str = "https://integrate.api.nvidia.com/v1";
pub const DEFAULT_MODEL: &str = "meta/llama-3.3-70b-instruct";
pub const DEFAULT_PORT: u16 = 8090;
pub const MAX_REQUESTS_PER_WINDOW: usize = 40;
pub const RATE_WINDOW_SECONDS: u64 = 60;

/// User-editable proxy configuration, persisted to `~/.nim-claude/config.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProxySettings {
    pub base_url: String,
    pub api_key: String,
    pub model: String,
    pub port: u16,
}

impl Default for ProxySettings {
    fn default() -> Self {
        Self {
            base_url: NIM_BASE_URL.to_string(),
            api_key: String::new(),
            model: DEFAULT_MODEL.to_string(),
            port: DEFAULT_PORT,
        }
    }
}

impl ProxySettings {
    /// True when every field needed to reach the provider is filled in —
    /// gates the startup reachability check.
    pub fn is_complete(&self) -> bool {
        !self.base_url.trim().is_empty()
            && !self.api_key.trim().is_empty()
            && !self.model.trim().is_empty()
            && self.port != 0
    }
}

#[derive(Debug)]
pub enum ConfigError {
    Io(std::io::Error),
    Parse(serde_json::Error),
    Serialize(serde_json::Error),
}

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => write!(f, "config file I/O failed: {error}"),
            Self::Parse(error) => write!(f, "config file is not valid JSON: {error}"),
            Self::Serialize(error) => write!(f, "config could not be serialized: {error}"),
        }
    }
}

impl std::error::Error for ConfigError {}

impl From<std::io::Error> for ConfigError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<serde_json::Error> for ConfigError {
    fn from(error: serde_json::Error) -> Self {
        if error.is_io() {
            Self::Io(std::io::Error::other(error))
        } else {
            Self::Parse(error)
        }
    }
}

/// Load settings from `config_path()`; missing files yield `Default::default()`.
pub fn load(path: &std::path::Path) -> Result<ProxySettings, ConfigError> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(ProxySettings::default());
        }
        Err(error) => return Err(error.into()),
    };
    Ok(serde_json::from_slice(&bytes)?)
}

/// Persist settings to `path`, creating parent directories as needed.
pub fn save(path: &std::path::Path, settings: &ProxySettings) -> Result<(), ConfigError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let bytes = serde_json::to_vec_pretty(settings).map_err(ConfigError::Serialize)?;
    std::fs::write(path, bytes)?;
    Ok(())
}

/// Per-user configuration directory (`~/.nim-claude`).
pub fn config_dir() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)?;
    Some(home.join(".nim-claude"))
}

/// Full path of the settings file (`~/.nim-claude/config.json`).
pub fn config_path() -> Option<PathBuf> {
    config_dir().map(|dir| dir.join("config.json"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unique_temp_path(label: &str) -> PathBuf {
        let unique = format!(
            "nim-claude-test-{}-{}-{}",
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
    fn load_returns_defaults_for_missing_file() {
        let path = unique_temp_path("missing");
        let settings = load(&path).unwrap();
        assert_eq!(settings, ProxySettings::default());
    }

    #[test]
    fn save_then_load_round_trips_settings() {
        let path = unique_temp_path("roundtrip")
            .join("nested")
            .join("config.json");
        let original = ProxySettings {
            base_url: "http://127.0.0.1:9999/v1".to_string(),
            api_key: "nvapi-test".to_string(),
            model: "test-model".to_string(),
            port: 9999,
        };

        save(&path, &original).unwrap();
        let loaded = load(&path).unwrap();

        assert_eq!(loaded, original);
        let _ = std::fs::remove_dir_all(path.ancestors().nth(2).unwrap_or(&path));
    }

    #[test]
    fn load_reports_invalid_json_as_parse_error() {
        let path = unique_temp_path("invalid");
        std::fs::write(&path, b"{not json").unwrap();

        match load(&path) {
            Err(ConfigError::Parse(_)) => {}
            other => panic!("expected parse error, got {other:?}"),
        }
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn is_complete_requires_every_provider_field() {
        let complete = ProxySettings {
            base_url: "https://example.invalid/v1".to_string(),
            api_key: "key".to_string(),
            model: "model".to_string(),
            port: 8090,
        };
        assert!(complete.is_complete());

        assert!(!ProxySettings::default().is_complete());

        let blank_key = ProxySettings {
            api_key: "   ".to_string(),
            ..complete.clone()
        };
        assert!(!blank_key.is_complete());

        let blank_model = ProxySettings {
            model: "".to_string(),
            ..complete.clone()
        };
        assert!(!blank_model.is_complete());

        let zero_port = ProxySettings {
            port: 0,
            ..complete
        };
        assert!(!zero_port.is_complete());
    }
}
