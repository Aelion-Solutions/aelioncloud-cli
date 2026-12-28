use super::{AuthKind, Config};
use crate::error::CliError;
use std::fs;
use std::path::Path;
use tempfile::tempdir;

#[test]
fn normalize_host_trims_trailing_slash_and_accepts_loopback_and_https_hosts() {
    assert_eq!(
        Config::normalize_host("http://localhost:3001/").unwrap(),
        "http://localhost:3001"
    );
    assert_eq!(
        Config::normalize_host("http://panel.localhost:3001/").unwrap(),
        "http://panel.localhost:3001"
    );
    assert_eq!(
        Config::normalize_host("http://127.0.0.1:3001/").unwrap(),
        "http://127.0.0.1:3001"
    );
    assert_eq!(
        Config::normalize_host("http://[::1]:3001/").unwrap(),
        "http://[::1]:3001"
    );
    assert_eq!(
        Config::normalize_host("https://panel.example.com/").unwrap(),
        "https://panel.example.com"
    );

    // Non-loopback private/RFC1918/ULA/IMDS HTTP hosts require explicit --allow-insecure-http opt-in.
    for private_or_imds in [
        "http://10.0.0.10:3001/",
        "http://172.16.0.10:3001/",
        "http://192.168.1.10:3001/",
        "http://169.254.169.254/latest/meta-data",
        "http://[fd00::1]:3001/",
        "http://[fc00::1]:3001/",
    ] {
        let err = Config::normalize_host(private_or_imds).unwrap_err();
        assert!(
            err.to_string().contains("--allow-insecure-http"),
            "expected '{}' to require --allow-insecure-http, got {}",
            private_or_imds,
            err
        );
        assert!(Config::normalize_host_url_with_policy(private_or_imds, true).is_ok());
    }
}

#[test]
fn normalize_host_rejects_insecure_remote_spoofed_prefix_and_invalid_urls() {
    let err = Config::normalize_host("http://example.com").unwrap_err();
    assert!(err.to_string().contains("--allow-insecure-http"));

    let err_public_ip = Config::normalize_host("http://203.0.113.10:3001").unwrap_err();
    assert!(err_public_ip.to_string().contains("--allow-insecure-http"));

    // Domain starting with "10." must NOT bypass HTTPS enforcement.
    let err_spoofed = Config::normalize_host("http://10.example.com").unwrap_err();
    assert!(err_spoofed.to_string().contains("--allow-insecure-http"));

    let err_scheme = Config::normalize_host("ftp://localhost:3001").unwrap_err();
    assert!(err_scheme
        .to_string()
        .contains("Host must use http or https"));

    assert!(Config::normalize_host("   ").is_err());
    let invalid_err = Config::normalize_host("not-a-url").unwrap_err();
    assert!(invalid_err.to_string().contains("http://localhost:8080"));

    let err_creds = Config::normalize_host("https://user:pass@panel.example.com").unwrap_err();
    assert!(err_creds.to_string().contains("embedded credentials"));

    let err_query = Config::normalize_host("https://panel.example.com?token=abc").unwrap_err();
    assert!(err_query.to_string().contains("query string"));

    let err_frag = Config::normalize_host("https://panel.example.com#section").unwrap_err();
    assert!(err_frag.to_string().contains("fragment"));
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
fn config_json_and_debug_never_expose_tokens() {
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

    let dbg = format!("{:?}", config);
    assert!(!dbg.contains("secret-access-token"));
    assert!(!dbg.contains("secret-refresh-token"));
    assert!(dbg.contains("[REDACTED]"));
}

#[test]
fn auth_predicates_treat_whitespace_tokens_as_unauthenticated() {
    let mut config = Config {
        host: "http://localhost:3001".to_string(),
        auth_kind: AuthKind::ApiKey,
        token: Some("   ".to_string()),
        ..Default::default()
    };
    assert!(!config.is_authenticated());
    assert!(!config.is_api_key_auth());

    config.token = Some("ak_valid".to_string());
    assert!(config.is_authenticated());
    assert!(config.is_api_key_auth());

    config.set_auth_kind(AuthKind::Jwt);
    assert!(config.is_authenticated());
    assert!(!config.is_api_key_auth());
}

#[test]
fn save_and_load_round_trip_without_serializing_tokens_and_no_tmp_files() {
    let dir = tempdir().unwrap();
    let path = dir.path().join(".aelion").join("config.json");

    let mut config = Config::default();
    config.set_host("http://localhost:3001/").unwrap();
    config.auth_kind = AuthKind::ApiKey;
    config.user_id = Some("user_123".to_string());
    config.username = Some("cli".to_string());

    config.save_with_path(Some(path.as_path())).unwrap();
    // Atomic overwrite works cleanly on Windows and Unix.
    config.username = Some("cli-updated".to_string());
    config.save_with_path(Some(path.as_path())).unwrap();

    let raw = fs::read_to_string(&path).unwrap();
    let loaded = Config::load_with_path(Some(path.as_path())).unwrap();

    assert_eq!(loaded.host, "http://localhost:3001");
    assert_eq!(loaded.auth_kind, AuthKind::ApiKey);
    assert_eq!(loaded.user_id.as_deref(), Some("user_123"));
    assert_eq!(loaded.username.as_deref(), Some("cli-updated"));
    assert!(!raw.contains("token"));

    let dir_entries: Vec<String> = fs::read_dir(path.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    assert!(!dir_entries.iter().any(|name| name.ends_with(".tmp")));

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let dir_mode = fs::metadata(path.parent().unwrap())
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        let file_mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(dir_mode, 0o700);
        assert_eq!(file_mode, 0o600);
    }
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
fn multi_profile_isolates_tokens_switches_active_and_cleans_up() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("config.json");

    let mut config = Config::load_raw_with_path(Some(path.as_path())).unwrap();
    config
        .upsert_profile("staging", "http://127.0.0.1:3001", true)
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
    assert_eq!(reloaded_active.host, "http://127.0.0.1:3001");

    let mut switcher = Config::load_raw_with_path(Some(path.as_path())).unwrap();
    switcher.set_active_profile("prod").unwrap();
    assert_eq!(switcher.host, "https://panel.example.com");
    assert!(switcher.set_active_profile("missing").is_err());

    let reloaded_prod = Config::load_with_profile(Some(path.as_path()), Some("prod")).unwrap();
    assert_eq!(reloaded_prod.selected_profile.as_deref(), Some("prod"));
    assert_eq!(reloaded_prod.token.as_deref(), Some("prod-api-key"));
    assert_eq!(reloaded_prod.auth_kind(), AuthKind::ApiKey);
    assert!(
        Config::profile_has_token("prod", "https://panel.example.com", path.as_path()).unwrap()
    );

    let mut cleaner = Config::load_raw_with_path(Some(path.as_path())).unwrap();
    assert!(cleaner
        .remove_profile_with_path("nonexistent", Some(path.as_path()))
        .is_err());
    cleaner
        .remove_profile_with_path("staging", Some(path.as_path()))
        .unwrap();
    cleaner
        .remove_profile_with_path("prod", Some(path.as_path()))
        .unwrap();
    assert!(
        !Config::profile_has_token("staging", "http://127.0.0.1:3001", path.as_path()).unwrap()
    );
    assert!(
        !Config::profile_has_token("prod", "https://panel.example.com", path.as_path()).unwrap()
    );
}

#[test]
fn corrupted_and_empty_config_files_recover_safely() {
    let dir = tempdir().unwrap();
    let empty_path = dir.path().join("empty.json");
    fs::write(&empty_path, "   \n  ").unwrap();

    let empty_raw = Config::load_raw_with_path(Some(empty_path.as_path())).unwrap();
    assert_eq!(empty_raw.host, "http://localhost:8080");

    let empty_loaded = Config::load_with_profile(Some(empty_path.as_path()), None).unwrap();
    assert_eq!(empty_loaded.host, "http://localhost:8080");

    let empty_profile_err =
        Config::load_with_profile(Some(empty_path.as_path()), Some("prod")).unwrap_err();
    assert!(empty_profile_err.to_string().contains("not found"));

    let corrupt_path = dir.path().join("corrupt.json");
    fs::write(&corrupt_path, "{ not valid json").unwrap();

    let raw_err = Config::load_raw_with_path(Some(corrupt_path.as_path())).unwrap_err();
    assert!(matches!(raw_err, CliError::Config(_)));
    assert!(raw_err.to_string().contains("corrupted"));

    let profile_err =
        Config::load_with_profile(Some(corrupt_path.as_path()), Some("prod")).unwrap_err();
    assert!(profile_err.to_string().contains("corrupted"));

    // Default load backs up the corrupted config and recovers cleanly to defaults.
    let recovered = Config::load_with_profile(Some(corrupt_path.as_path()), None).unwrap();
    assert_eq!(recovered.host, "http://localhost:8080");
    assert!(!corrupt_path.exists());
    let backups: Vec<_> = fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().to_string())
        .filter(|name| name.starts_with("corrupt.json.corrupt."))
        .collect();
    assert_eq!(backups.len(), 1);
}

#[test]
fn legacy_plaintext_tokens_migrate_out_of_config_json() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("legacy.json");
    fs::write(
        &path,
        r#"{"host":"http://localhost:3001","token":"legacy-access-tok","refresh_token":"legacy-refresh-tok"}"#,
    )
    .unwrap();

    let loaded = Config::load_with_path(Some(path.as_path())).unwrap();
    assert_eq!(loaded.token.as_deref(), Some("legacy-access-tok"));
    assert_eq!(loaded.refresh_token.as_deref(), Some("legacy-refresh-tok"));

    let rewritten = fs::read_to_string(&path).unwrap();
    assert!(!rewritten.contains("legacy-access-tok"));
    assert!(!rewritten.contains("legacy-refresh-tok"));

    let mut clean = loaded;
    clean.clear_with_path(Some(path.as_path())).unwrap();
}

#[test]
fn override_host_reloads_tokens_for_new_host() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("config.json");

    let mut host_a = Config::default();
    host_a.set_host("http://localhost:3001").unwrap();
    host_a.token = Some("tok-a".to_string());
    host_a.save_with_path(Some(path.as_path())).unwrap();

    let mut host_b = Config::default();
    host_b.set_host("http://localhost:3002").unwrap();
    host_b.token = Some("tok-b".to_string());
    host_b.save_with_path(Some(path.as_path())).unwrap();

    let mut loaded = Config::load_with_path(Some(path.as_path())).unwrap();
    loaded
        .override_host_and_reload_tokens("http://localhost:3001", path.as_path())
        .unwrap();
    assert_eq!(loaded.token.as_deref(), Some("tok-a"));

    loaded
        .override_host_and_reload_tokens("http://localhost:3002", path.as_path())
        .unwrap();
    assert_eq!(loaded.token.as_deref(), Some("tok-b"));

    host_a.clear_with_path(Some(path.as_path())).unwrap();
    host_b.clear_with_path(Some(path.as_path())).unwrap();
}

#[test]
fn validate_profile_name_rejects_invalid_names() {
    assert!(Config::validate_profile_name("staging-eu_1.0").is_ok());
    assert!(Config::validate_profile_name("").is_err());
    assert!(Config::validate_profile_name(" leading").is_err());
    assert!(Config::validate_profile_name("trailing ").is_err());
    assert!(Config::validate_profile_name(&"a".repeat(65)).is_err());
    assert!(Config::validate_profile_name("bad name").is_err());
    assert!(Config::validate_profile_name("bad/name").is_err());
}
