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
