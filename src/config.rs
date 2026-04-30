use crate::error::{CliError, Result};
use crate::secure_storage::SecureStorage;
use reqwest::Url;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AuthKind {
    #[default]
    Jwt,
    ApiKey,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Config {
    pub host: String,
    #[serde(default)]
    pub auth_kind: AuthKind,
    #[serde(default, skip_serializing)]
    pub token: Option<String>,
    #[serde(default, skip_serializing)]
    pub refresh_token: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
}

impl Config {
    fn default_host() -> String {
        "http://localhost:3001".to_string()
    }

    fn home_config_path() -> Result<PathBuf> {
        let home_dir = dirs::home_dir()
            .ok_or_else(|| CliError::Config("Could not determine home directory".to_string()))?;
        Ok(home_dir.join(".aelion").join("config.json"))
    }

    fn resolve_path(path: Option<&Path>) -> Result<PathBuf> {
        Ok(path
            .map(|value| value.to_path_buf())
            .unwrap_or(Self::home_config_path()?))
    }

    pub fn resolved_path(path: Option<&Path>) -> Result<PathBuf> {
        Self::resolve_path(path)
    }

    fn ensure_parent_dir(path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }

        Ok(())
    }

    fn allows_insecure_http(url: &Url) -> bool {
        let Some(host) = url.host_str() else {
            return false;
        };

        if host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1" || host == "::1" {
            return true;
        }

        if host.starts_with("10.") || host.starts_with("192.168.") || host.starts_with("127.") {
            return true;
        }

        if let Some(rest) = host.strip_prefix("172.") {
            if let Some(segment) = rest.split('.').next() {
                if let Ok(octet) = segment.parse::<u8>() {
                    return (16..=31).contains(&octet);
                }
            }
        }

        false
    }

    fn normalize_host(host: &str) -> Result<String> {
        let trimmed = host.trim();
        if trimmed.is_empty() {
            return Err(CliError::Config("Host cannot be empty".to_string()));
        }

        let url = Url::parse(trimmed).map_err(|_| {
            CliError::Config(
                "Host must be a valid absolute URL, such as http://localhost:3001".to_string(),
            )
        })?;

        match url.scheme() {
            "http" | "https" => {}
            _ => return Err(CliError::Config("Host must use http or https".to_string())),
        }

        if url.host_str().is_none() {
            return Err(CliError::Config(
                "Host must include a valid hostname".to_string(),
            ));
        }

        if url.scheme() == "http" && !Self::allows_insecure_http(&url) {
            return Err(CliError::Config(
                "Use https for non-local hosts".to_string(),
            ));
        }

        let normalized = url.to_string().trim_end_matches('/').to_string();
        Ok(normalized)
    }

    fn apply_security_permissions(path: &Path) -> Result<()> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;

            let permissions = fs::Permissions::from_mode(0o600);
            fs::set_permissions(path, permissions)?;
        }

        #[cfg(not(unix))]
        {
            let _ = path;
        }

        Ok(())
    }

    fn atomic_write(path: &Path, content: &str) -> Result<()> {
        Self::ensure_parent_dir(path)?;

        let parent = path.parent().ok_or_else(|| {
            CliError::Config("Config path is missing a parent directory".to_string())
        })?;

        let file_name = path
            .file_name()
            .and_then(|value| value.to_str())
            .ok_or_else(|| CliError::Config("Config file name is invalid".to_string()))?;

        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|value| value.as_nanos())
            .unwrap_or_default();
        let temp_path = parent.join(format!(".{}.{}.tmp", file_name, stamp));

        fs::write(&temp_path, content)?;
        Self::apply_security_permissions(&temp_path)?;

        #[cfg(windows)]
        if path.exists() {
            fs::remove_file(path)?;
        }

        fs::rename(&temp_path, path)?;
        Self::apply_security_permissions(path)?;
        Ok(())
    }

    pub fn set_host(&mut self, host: &str) -> Result<()> {
        self.host = Self::normalize_host(host)?;
        Ok(())
    }

    pub fn load_with_path(path: Option<&Path>) -> Result<Self> {
        let path = Self::resolve_path(path)?;
        if !path.exists() {
            let mut config = Self {
                host: Self::default_host(),
                ..Default::default()
            };
            config.load_secure_tokens(path.as_path())?;
            return Ok(config);
        }

        let content = fs::read_to_string(&path)?;
        let mut config: Config = serde_json::from_str(&content)?;
        if config.host.trim().is_empty() {
            config.host = Self::default_host();
        }
        config.host = Self::normalize_host(&config.host)?;

        let legacy_token = config.token.take();
        let legacy_refresh_token = config.refresh_token.take();
        let had_legacy_token = legacy_token.is_some();
        let had_legacy_refresh_token = legacy_refresh_token.is_some();

        config.load_secure_tokens(path.as_path())?;

        if config.token.is_none() && legacy_token.is_some() {
            config.token = legacy_token;
        }

        if config.refresh_token.is_none() && legacy_refresh_token.is_some() {
            config.refresh_token = legacy_refresh_token;
        }

        if had_legacy_token || had_legacy_refresh_token {
            config.save_with_path(Some(path.as_path()))?;
        }

        Ok(config)
    }

    pub fn save_with_path(&self, path: Option<&Path>) -> Result<()> {
        let path = path
            .map(|value| value.to_path_buf())
            .unwrap_or(Self::home_config_path()?);
        let mut normalized = self.clone();
        normalized.host = Self::normalize_host(&normalized.host)?;
        normalized.token = None;
        normalized.refresh_token = None;

        let content = serde_json::to_string_pretty(&normalized)?;
        Self::atomic_write(&path, &content)?;
        normalized.save_secure_tokens(path.as_path())?;
        Ok(())
    }

    pub fn is_authenticated(&self) -> bool {
        self.token.is_some()
    }

    pub fn auth_kind(&self) -> AuthKind {
        self.auth_kind
    }

    pub fn set_auth_kind(&mut self, auth_kind: AuthKind) {
        self.auth_kind = auth_kind;
    }

    pub fn is_api_key_auth(&self) -> bool {
        self.auth_kind == AuthKind::ApiKey && self.token.is_some()
    }

    pub fn clear_with_path(&mut self, path: Option<&Path>) -> Result<()> {
        let host = self.host.clone();
        *self = Config {
            host,
            ..Default::default()
        };
        self.save_with_path(path)
    }

    pub fn secure_storage_key(&self, path: &Path) -> Result<String> {
        let resolved_path = if path.is_absolute() {
            path.to_path_buf()
        } else {
            std::env::current_dir()?.join(path)
        };

        Ok(format!(
            "{}::{}",
            Self::normalize_host(&self.host)?,
            resolved_path.to_string_lossy().replace('\\', "/")
        ))
    }

    fn load_secure_tokens(&mut self, path: &Path) -> Result<()> {
        let key = self.secure_storage_key(path)?;
        let storage = SecureStorage::new(&key);
        self.token = storage.get_access_token()?;
        self.refresh_token = storage.get_refresh_token()?;
        Ok(())
    }

    fn save_secure_tokens(&self, path: &Path) -> Result<()> {
        let key = self.secure_storage_key(path)?;
        let storage = SecureStorage::new(&key);
        storage.set_access_token(self.token.as_deref())?;
        storage.set_refresh_token(self.refresh_token.as_deref())?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{AuthKind, Config};
    use std::path::Path;

    #[test]
    fn normalize_host_trims_trailing_slash() {
        let normalized = Config::normalize_host("http://localhost:3001/").unwrap();
        assert_eq!(normalized, "http://localhost:3001");
    }

    #[test]
    fn normalize_host_rejects_non_https_remote_hosts() {
        let error = Config::normalize_host("http://example.com").unwrap_err();
        assert!(error.to_string().contains("Use https for non-local hosts"));
    }

    #[test]
    fn secure_storage_key_uses_host_and_path() {
        let mut config = Config::default();
        config.set_host("http://localhost:3001/").unwrap();

        let key = config
            .secure_storage_key(Path::new("C:/temp/aelion/config.json"))
            .unwrap();

        assert_eq!(key, "http://localhost:3001::C:/temp/aelion/config.json");
    }

    #[test]
    fn config_json_does_not_serialize_tokens() {
        let config = Config {
            host: "http://localhost:3001".to_string(),
            auth_kind: AuthKind::Jwt,
            token: Some("secret-access-token".to_string()),
            refresh_token: Some("secret-refresh-token".to_string()),
            user_id: Some("user_123".to_string()),
            username: Some("alex".to_string()),
        };

        let serialized = serde_json::to_string(&config).unwrap();

        assert!(!serialized.contains("secret-access-token"));
        assert!(!serialized.contains("secret-refresh-token"));
        assert!(!serialized.contains("token"));
        assert!(!serialized.contains("refresh_token"));
    }
}
