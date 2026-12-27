use crate::error::{CliError, Result};
use crate::secure_storage::SecureStorage;
use reqwest::Url;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AuthKind {
    #[default]
    Jwt,
    ApiKey,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct ProfileConfig {
    pub host: String,
    #[serde(default)]
    pub auth_kind: AuthKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub allow_insecure_http: bool,
}

#[derive(Clone, Serialize, Deserialize, Default)]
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
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub allow_insecure_http: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_profile: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub profiles: BTreeMap<String, ProfileConfig>,
    #[serde(skip)]
    pub selected_profile: Option<String>,
}

impl fmt::Debug for Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Config")
            .field("host", &self.host)
            .field("auth_kind", &self.auth_kind)
            .field("token", &self.token.as_ref().map(|_| "[REDACTED]"))
            .field(
                "refresh_token",
                &self.refresh_token.as_ref().map(|_| "[REDACTED]"),
            )
            .field("user_id", &self.user_id)
            .field("username", &self.username)
            .field("active_profile", &self.active_profile)
            .field("profiles", &self.profiles)
            .field("selected_profile", &self.selected_profile)
            .finish()
    }
}

impl Config {
    fn default_host() -> String {
        "http://localhost:8080".to_string()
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

    pub fn validate_profile_name(name: &str) -> Result<()> {
        let trimmed = name.trim();
        if trimmed.is_empty() || trimmed.len() > 64 {
            return Err(CliError::Config(
                "Profile name must be 1 to 64 characters long".to_string(),
            ));
        }
        if trimmed != name {
            return Err(CliError::Config(
                "Profile name may not have leading or trailing whitespace".to_string(),
            ));
        }
        if !trimmed
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' || ch == '.')
        {
            return Err(CliError::Config(
                "Profile name may only contain letters, digits, '-', '_', and '.'".to_string(),
            ));
        }
        Ok(())
    }

    fn ensure_parent_dir(path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            let existed = parent.exists();
            fs::create_dir_all(parent)?;

            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let is_aelion_dir = parent
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name == ".aelion");
                if !existed || is_aelion_dir {
                    fs::set_permissions(parent, fs::Permissions::from_mode(0o700))?;
                }
            }
            #[cfg(not(unix))]
            {
                let _ = existed;
            }
        }

        Ok(())
    }

    fn is_loopback_host(url: &Url) -> bool {
        let Some(host) = url.host_str() else {
            return false;
        };

        if host.eq_ignore_ascii_case("localhost")
            || host.to_ascii_lowercase().ends_with(".localhost")
        {
            return true;
        }

        let trimmed = host.trim_start_matches('[').trim_end_matches(']');
        matches!(trimmed.parse::<std::net::IpAddr>(), Ok(ip) if ip.is_loopback())
    }

    #[cfg(test)]
    fn normalize_host(host: &str) -> Result<String> {
        Self::normalize_host_with_policy(host, false)
    }

    fn normalize_host_with_policy(host: &str, allow_insecure_http: bool) -> Result<String> {
        let trimmed = host.trim();
        if trimmed.is_empty() {
            return Err(CliError::Config("Host cannot be empty".to_string()));
        }

        let url = Url::parse(trimmed).map_err(|_| {
            CliError::Config(
                "Host must be a valid absolute URL, such as http://localhost:8080".to_string(),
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

        if !url.username().is_empty() || url.password().is_some() {
            return Err(CliError::Config(
                "Host URL must not contain embedded credentials".to_string(),
            ));
        }

        if url.query().is_some() || url.fragment().is_some() {
            return Err(CliError::Config(
                "Host URL must not include a query string or fragment".to_string(),
            ));
        }

        if url.scheme() == "http" && !Self::is_loopback_host(&url) && !allow_insecure_http {
            return Err(CliError::Config(
                "Refusing plaintext http:// for non-loopback host. Use https:// or pass --allow-insecure-http to explicitly opt in."
                    .to_string(),
            ));
        }

        let normalized = url.to_string().trim_end_matches('/').to_string();
        Ok(normalized)
    }

    pub fn normalize_host_url_with_policy(host: &str, allow_insecure_http: bool) -> Result<String> {
        Self::normalize_host_with_policy(host, allow_insecure_http)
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

        let mut temp = tempfile::Builder::new()
            .prefix(&format!(".{}.", file_name))
            .suffix(".tmp")
            .tempfile_in(parent)?;
        Self::apply_security_permissions(temp.path())?;

        temp.write_all(content.as_bytes())?;
        temp.flush()?;
        temp.as_file().sync_all()?;

        temp.persist(path).map_err(|err| err.error)?;
        Self::apply_security_permissions(path)?;
        Ok(())
    }

    pub fn recover_corrupted_config(path: &Path) -> Result<PathBuf> {
        let parent = path.parent().ok_or_else(|| {
            CliError::Config("Config path is missing a parent directory".to_string())
        })?;
        let file_name = path
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or("config.json");
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|value| value.as_millis())
            .unwrap_or_default();
        let backup_path = parent.join(format!("{}.corrupt.{}", file_name, stamp));
        fs::rename(path, &backup_path)?;
        Self::apply_security_permissions(&backup_path)?;
        Ok(backup_path)
    }

    pub fn set_host(&mut self, host: &str) -> Result<()> {
        self.set_host_with_policy(host, self.allow_insecure_http)
    }

    pub fn set_host_with_policy(&mut self, host: &str, allow_insecure_http: bool) -> Result<()> {
        self.host = Self::normalize_host_with_policy(host, allow_insecure_http)?;
        if allow_insecure_http {
            self.allow_insecure_http = true;
        }
        Ok(())
    }

    #[cfg(test)]
    pub fn override_host_and_reload_tokens(&mut self, host: &str, path: &Path) -> Result<()> {
        self.override_host_and_reload_tokens_with_policy(host, path, self.allow_insecure_http)
    }

    pub fn override_host_and_reload_tokens_with_policy(
        &mut self,
        host: &str,
        path: &Path,
        allow_insecure_http: bool,
    ) -> Result<()> {
        let normalized = Self::normalize_host_with_policy(host, allow_insecure_http)?;
        if allow_insecure_http {
            self.allow_insecure_http = true;
        }
        if normalized != self.host {
            self.host = normalized;
            self.load_secure_tokens(path)?;
        }
        Ok(())
    }

    fn normalize_loaded_config(mut config: Config, allow_insecure_http: bool) -> Result<Config> {
        if config.host.trim().is_empty() {
            config.host = Self::default_host();
        }
        let effective_http = config.allow_insecure_http || allow_insecure_http;
        config.host = Self::normalize_host_with_policy(&config.host, effective_http)?;
        for profile in config.profiles.values_mut() {
            if !profile.host.trim().is_empty() {
                let profile_http = profile.allow_insecure_http || allow_insecure_http;
                profile.host = Self::normalize_host_with_policy(&profile.host, profile_http)?;
            }
        }
        config.token = config
            .token
            .take()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty());
        config.refresh_token = config
            .refresh_token
            .take()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty());
        Ok(config)
    }

    pub fn load_raw_with_path(path: Option<&Path>) -> Result<Self> {
        Self::load_raw_with_path_and_policy(path, false)
    }

    pub fn load_raw_with_path_and_policy(
        path: Option<&Path>,
        allow_insecure_http: bool,
    ) -> Result<Self> {
        let path = Self::resolve_path(path)?;
        if !path.exists() {
            return Ok(Self {
                host: Self::default_host(),
                allow_insecure_http,
                ..Default::default()
            });
        }

        let content = fs::read_to_string(&path)?;
        if content.trim().is_empty() {
            return Ok(Self {
                host: Self::default_host(),
                allow_insecure_http,
                ..Default::default()
            });
        }

        let config: Config = serde_json::from_str(&content).map_err(|err| {
            CliError::Config(format!(
                "Configuration file '{}' is corrupted: {}",
                path.display(),
                err
            ))
        })?;
        Self::normalize_loaded_config(config, allow_insecure_http)
    }

    #[cfg(test)]
    pub fn load_with_path(path: Option<&Path>) -> Result<Self> {
        Self::load_with_profile(path, None)
    }

    #[cfg(test)]
    pub fn load_with_profile(path: Option<&Path>, requested_profile: Option<&str>) -> Result<Self> {
        Self::load_with_profile_and_policy(path, requested_profile, false)
    }

    pub fn load_with_profile_and_policy(
        path: Option<&Path>,
        requested_profile: Option<&str>,
        allow_insecure_http: bool,
    ) -> Result<Self> {
        let path = Self::resolve_path(path)?;
        if !path.exists() {
            if let Some(name) = requested_profile {
                Self::validate_profile_name(name)?;
                return Err(CliError::Config(format!(
                    "Profile '{}' not found. Add it with 'aecli context add {} <url>'.",
                    name, name
                )));
            }
            let mut config = Self {
                host: Self::default_host(),
                allow_insecure_http,
                ..Default::default()
            };
            config.load_secure_tokens(path.as_path())?;
            return Ok(config);
        }

        let content = fs::read_to_string(&path)?;
        if content.trim().is_empty() {
            if let Some(name) = requested_profile {
                Self::validate_profile_name(name)?;
                return Err(CliError::Config(format!(
                    "Profile '{}' not found. Add it with 'aecli context add {} <url>'.",
                    name, name
                )));
            }
            let mut config = Self {
                host: Self::default_host(),
                allow_insecure_http,
                ..Default::default()
            };
            config.load_secure_tokens(path.as_path())?;
            return Ok(config);
        }

        let parsed: Config = match serde_json::from_str(&content) {
            Ok(config) => config,
            Err(err) => {
                if let Some(name) = requested_profile {
                    Self::validate_profile_name(name)?;
                    return Err(CliError::Config(format!(
                        "Configuration file '{}' is corrupted ({}); cannot load profile '{}'.",
                        path.display(),
                        err,
                        name
                    )));
                }
                match Self::recover_corrupted_config(path.as_path()) {
                    Ok(backup_path) => {
                        tracing::warn!(
                            path = %path.display(),
                            backup = %backup_path.display(),
                            error = %err,
                            "corrupted configuration file backed up; falling back to defaults"
                        );
                    }
                    Err(backup_err) => {
                        tracing::warn!(
                            path = %path.display(),
                            error = %err,
                            backup_error = %backup_err,
                            "corrupted configuration file could not be backed up; falling back to defaults"
                        );
                    }
                }
                let mut config = Self {
                    host: Self::default_host(),
                    allow_insecure_http,
                    ..Default::default()
                };
                config.load_secure_tokens(path.as_path())?;
                return Ok(config);
            }
        };

        let mut config = Self::normalize_loaded_config(parsed, allow_insecure_http)?;

        let legacy_token = config.token.take();
        let legacy_refresh_token = config.refresh_token.take();
        let had_legacy_token = legacy_token.is_some();
        let had_legacy_refresh_token = legacy_refresh_token.is_some();

        if let Some(name) = requested_profile {
            Self::validate_profile_name(name)?;
            let profile = config.profiles.get(name).cloned().ok_or_else(|| {
                CliError::Config(format!(
                    "Profile '{}' not found. Add it with 'aecli context add {} <url>'.",
                    name, name
                ))
            })?;
            config.selected_profile = Some(name.to_string());
            config.apply_profile(&profile);
        } else if let Some(active_name) = config.active_profile.clone() {
            if let Some(profile) = config.profiles.get(&active_name).cloned() {
                config.selected_profile = Some(active_name);
                config.apply_profile(&profile);
            }
        }

        if allow_insecure_http {
            config.allow_insecure_http = true;
        }

        config.load_secure_tokens(path.as_path())?;

        if config.selected_profile.is_none() {
            if config.token.is_none() && legacy_token.is_some() {
                config.token = legacy_token;
            }
            if config.refresh_token.is_none() && legacy_refresh_token.is_some() {
                config.refresh_token = legacy_refresh_token;
            }
            if had_legacy_token || had_legacy_refresh_token {
                config.save_with_path(Some(path.as_path()))?;
            }
        }

        Ok(config)
    }

    fn apply_profile(&mut self, profile: &ProfileConfig) {
        self.host = profile.host.clone();
        self.auth_kind = profile.auth_kind;
        self.user_id = profile.user_id.clone();
        self.username = profile.username.clone();
        self.allow_insecure_http = profile.allow_insecure_http;
    }

    #[cfg(test)]
    pub fn upsert_profile(&mut self, name: &str, host: &str, activate: bool) -> Result<()> {
        self.upsert_profile_with_policy(name, host, activate, self.allow_insecure_http)
    }

    pub fn upsert_profile_with_policy(
        &mut self,
        name: &str,
        host: &str,
        activate: bool,
        allow_insecure_http: bool,
    ) -> Result<()> {
        Self::validate_profile_name(name)?;
        let normalized_host = Self::normalize_host_with_policy(host, allow_insecure_http)?;

        let entry = self
            .profiles
            .entry(name.to_string())
            .or_insert_with(|| ProfileConfig {
                host: normalized_host.clone(),
                allow_insecure_http,
                ..Default::default()
            });
        entry.host = normalized_host.clone();
        entry.allow_insecure_http = allow_insecure_http;

        if activate {
            self.active_profile = Some(name.to_string());
            self.selected_profile = Some(name.to_string());
            let cloned = entry.clone();
            self.apply_profile(&cloned);
        }

        Ok(())
    }

    pub fn set_active_profile(&mut self, name: &str) -> Result<()> {
        Self::validate_profile_name(name)?;
        let profile = self.profiles.get(name).cloned().ok_or_else(|| {
            CliError::Config(format!(
                "Profile '{}' not found. Add it with 'aecli context add {} <url>'.",
                name, name
            ))
        })?;
        self.active_profile = Some(name.to_string());
        self.selected_profile = Some(name.to_string());
        self.apply_profile(&profile);
        Ok(())
    }

    pub fn remove_profile_with_path(&mut self, name: &str, path: Option<&Path>) -> Result<()> {
        Self::validate_profile_name(name)?;
        let path = Self::resolve_path(path)?;
        let removed = self
            .profiles
            .remove(name)
            .ok_or_else(|| CliError::Config(format!("Profile '{}' not found.", name)))?;

        let key = Self::profile_storage_key_with_policy(
            Some(name),
            &removed.host,
            path.as_path(),
            removed.allow_insecure_http,
        )?;
        let storage = SecureStorage::new(&key);
        storage.set_access_token(None)?;
        storage.set_refresh_token(None)?;

        if self.active_profile.as_deref() == Some(name) {
            self.active_profile = None;
            self.selected_profile = None;
            self.auth_kind = AuthKind::Jwt;
            self.user_id = None;
            self.username = None;
            self.token = None;
            self.refresh_token = None;
        }

        self.save_metadata_with_path(Some(path.as_path()))
    }

    pub fn save_metadata_with_path(&self, path: Option<&Path>) -> Result<()> {
        let path = Self::resolve_path(path)?;
        let mut normalized = self.clone();
        normalized.host =
            Self::normalize_host_with_policy(&normalized.host, normalized.allow_insecure_http)?;
        normalized.token = None;
        normalized.refresh_token = None;
        let content = serde_json::to_string_pretty(&normalized)?;
        Self::atomic_write(&path, &content)?;
        Ok(())
    }

    pub fn save_with_path(&self, path: Option<&Path>) -> Result<()> {
        let path = Self::resolve_path(path)?;
        let mut normalized = self.clone();
        normalized.host =
            Self::normalize_host_with_policy(&normalized.host, normalized.allow_insecure_http)?;
        normalized.token = None;
        normalized.refresh_token = None;

        if let Some(selected) = &self.selected_profile {
            let updated_profile = ProfileConfig {
                host: normalized.host.clone(),
                auth_kind: self.auth_kind,
                user_id: self.user_id.clone(),
                username: self.username.clone(),
                allow_insecure_http: self.allow_insecure_http,
            };
            normalized
                .profiles
                .insert(selected.clone(), updated_profile);

            if let Some(active) = &normalized.active_profile {
                if active != selected {
                    if let Some(active_profile) = normalized.profiles.get(active).cloned() {
                        normalized.apply_profile(&active_profile);
                    }
                }
            }
        }

        let content = serde_json::to_string_pretty(&normalized)?;
        Self::atomic_write(&path, &content)?;
        self.save_secure_tokens(path.as_path())?;
        Ok(())
    }

    pub fn is_authenticated(&self) -> bool {
        self.token
            .as_deref()
            .is_some_and(|value| !value.trim().is_empty())
    }

    pub fn auth_kind(&self) -> AuthKind {
        self.auth_kind
    }

    pub fn set_auth_kind(&mut self, auth_kind: AuthKind) {
        self.auth_kind = auth_kind;
    }

    pub fn is_api_key_auth(&self) -> bool {
        self.auth_kind == AuthKind::ApiKey && self.is_authenticated()
    }

    pub fn clear_with_path(&mut self, path: Option<&Path>) -> Result<()> {
        let host = self.host.clone();
        let active_profile = self.active_profile.clone();
        let profiles = self.profiles.clone();
        let selected_profile = self.selected_profile.clone();
        let allow_insecure_http = self.allow_insecure_http;

        *self = Config {
            host,
            active_profile,
            profiles,
            selected_profile,
            allow_insecure_http,
            ..Default::default()
        };
        self.save_with_path(path)
    }

    pub fn profile_storage_key_with_policy(
        profile: Option<&str>,
        host: &str,
        path: &Path,
        allow_insecure_http: bool,
    ) -> Result<String> {
        let resolved_path = if path.is_absolute() {
            path.to_path_buf()
        } else {
            std::env::current_dir()?.join(path)
        };
        let normalized_host = Self::normalize_host_with_policy(host, allow_insecure_http)?;
        let normalized_path = resolved_path.to_string_lossy().replace('\\', "/");

        match profile {
            Some(name) => Ok(format!(
                "profile::{}::{}::{}",
                name, normalized_host, normalized_path
            )),
            None => Ok(format!("{}::{}", normalized_host, normalized_path)),
        }
    }

    #[cfg(test)]
    pub fn profile_has_token(name: &str, host: &str, path: &Path) -> Result<bool> {
        Self::profile_has_token_with_policy(name, host, path, false)
    }

    pub fn profile_has_token_with_policy(
        name: &str,
        host: &str,
        path: &Path,
        allow_insecure_http: bool,
    ) -> Result<bool> {
        let key =
            Self::profile_storage_key_with_policy(Some(name), host, path, allow_insecure_http)?;
        let storage = SecureStorage::new(&key);
        Ok(storage.get_access_token()?.is_some())
    }

    pub fn secure_storage_key(&self, path: &Path) -> Result<String> {
        Self::profile_storage_key_with_policy(
            self.selected_profile.as_deref(),
            &self.host,
            path,
            self.allow_insecure_http,
        )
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
#[path = "config.tests.rs"]
mod tests;
