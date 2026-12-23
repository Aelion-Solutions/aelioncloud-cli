use super::{AuthKind, Config};
use std::fs;
use std::path::Path;
use tempfile::tempdir;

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

    #[cfg(windows)]
    let raw_path = "C:/temp/aelion/config.json";
    #[cfg(not(windows))]
    let raw_path = "/tmp/aelion/config.json";

    let key = config.secure_storage_key(Path::new(raw_path)).unwrap();

    assert_eq!(key, format!("http://localhost:3001::{}", raw_path));
}

#[test]
fn secure_storage_key_scopes_named_profiles() {
    let mut config = Config::default();
    config.set_host("http://localhost:3001/").unwrap();
    config.selected_profile = Some("staging".to_string());

    #[cfg(windows)]
    let raw_path = "C:/temp/aelion/config.json";
    #[cfg(not(windows))]
    let raw_path = "/tmp/aelion/config.json";

    let key = config.secure_storage_key(Path::new(raw_path)).unwrap();

    assert_eq!(
        key,
        format!("profile::staging::http://localhost:3001::{}", raw_path)
    );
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
        ..Default::default()
    };

    let serialized = serde_json::to_string(&config).unwrap();

    assert!(!serialized.contains("secret-access-token"));
    assert!(!serialized.contains("secret-refresh-token"));
    assert!(!serialized.contains("token"));
    assert!(!serialized.contains("refresh_token"));
}

#[test]
fn normalize_host_accepts_private_network_http() {
    let normalized = Config::normalize_host("http://192.168.1.10:3001/").unwrap();
    assert_eq!(normalized, "http://192.168.1.10:3001");
}

#[test]
fn normalize_host_rejects_non_http_schemes() {
    let error = Config::normalize_host("ftp://localhost:3001").unwrap_err();
    assert!(error.to_string().contains("Host must use http or https"));
}

#[test]
fn save_and_load_round_trip_without_serializing_tokens() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("config.json");

    let mut config = Config::default();
    config.set_host("http://localhost:3001/").unwrap();
    config.auth_kind = AuthKind::ApiKey;
    config.user_id = Some("user_123".to_string());
    config.username = Some("cli".to_string());

    config.save_with_path(Some(path.as_path())).unwrap();
    let raw = fs::read_to_string(&path).unwrap();
    let loaded = Config::load_with_path(Some(path.as_path())).unwrap();

    assert_eq!(loaded.host, "http://localhost:3001");
    assert_eq!(loaded.auth_kind, AuthKind::ApiKey);
    assert_eq!(loaded.user_id.as_deref(), Some("user_123"));
    assert_eq!(loaded.username.as_deref(), Some("cli"));
    assert!(!raw.contains("token"));
}

#[test]
fn clear_with_path_resets_auth_and_preserves_host() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("config.json");

    let mut config = Config::default();
    config.set_host("http://localhost:3001").unwrap();
    config.token = Some("secret".to_string());
    config.refresh_token = Some("refresh".to_string());
    config.auth_kind = AuthKind::Jwt;
    config.username = Some("cli".to_string());

    config.clear_with_path(Some(path.as_path())).unwrap();

    assert_eq!(config.host, "http://localhost:3001");
    assert!(config.token.is_none());
    assert!(config.refresh_token.is_none());
    assert!(config.username.is_none());
}

#[test]
fn multi_profile_isolates_tokens_and_preserves_legacy_compat() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("config.json");

    let mut config = Config::load_raw_with_path(Some(path.as_path())).unwrap();
    config
        .upsert_profile("staging", "http://10.0.0.10", true)
        .unwrap();
    config
        .upsert_profile("prod", "https://panel.example.com", false)
        .unwrap();
    config
        .save_metadata_with_path(Some(path.as_path()))
        .unwrap();

    let mut staging = Config::load_with_profile(Some(path.as_path()), Some("staging")).unwrap();
    staging.token = Some("staging-jwt".to_string());
    staging.username = Some("stage-op".to_string());
    staging.save_with_path(Some(path.as_path())).unwrap();

    let mut prod = Config::load_with_profile(Some(path.as_path()), Some("prod")).unwrap();
    prod.set_auth_kind(AuthKind::ApiKey);
    prod.token = Some("prod-api-key".to_string());
    prod.username = Some("prod-op".to_string());
    prod.save_with_path(Some(path.as_path())).unwrap();

    let raw = fs::read_to_string(&path).unwrap();
    assert!(!raw.contains("staging-jwt"));
    assert!(!raw.contains("prod-api-key"));

    let reloaded_active = Config::load_with_path(Some(path.as_path())).unwrap();
    assert_eq!(reloaded_active.selected_profile.as_deref(), Some("staging"));
    assert_eq!(reloaded_active.token.as_deref(), Some("staging-jwt"));
    assert_eq!(reloaded_active.host, "http://10.0.0.10");

    let reloaded_prod = Config::load_with_profile(Some(path.as_path()), Some("prod")).unwrap();
    assert_eq!(reloaded_prod.selected_profile.as_deref(), Some("prod"));
    assert_eq!(reloaded_prod.token.as_deref(), Some("prod-api-key"));
    assert_eq!(reloaded_prod.auth_kind(), AuthKind::ApiKey);

    let mut cleaner = Config::load_raw_with_path(Some(path.as_path())).unwrap();
    cleaner
        .remove_profile_with_path("staging", Some(path.as_path()))
        .unwrap();
    cleaner
        .remove_profile_with_path("prod", Some(path.as_path()))
        .unwrap();
    assert!(!Config::profile_has_token("staging", "http://10.0.0.10", path.as_path()).unwrap());
    assert!(
        !Config::profile_has_token("prod", "https://panel.example.com", path.as_path()).unwrap()
    );
}

#[test]
fn validate_profile_name_rejects_invalid_names() {
    assert!(Config::validate_profile_name("staging-eu_1.0").is_ok());
    assert!(Config::validate_profile_name("").is_err());
    assert!(Config::validate_profile_name("bad name").is_err());
    assert!(Config::validate_profile_name("bad/name").is_err());
}
