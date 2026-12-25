use super::{
    fnv1a64, format_plaintext_fallback_warning, normalize_secret, secure_store_dir_with_sources,
    storage_key, warn_plaintext_fallback_once, SecureStorage,
};
use crate::error::CliError;
use std::fs;
use std::path::PathBuf;
use tempfile::tempdir;

#[test]
fn fnv1a64_is_stable_for_known_input() {
    assert_eq!(
        fnv1a64(b"http://localhost:3001::C:/temp/config.json"),
        0x4a00638e1c4727af
    );
}

#[test]
fn storage_key_hash_changes_with_input() {
    let first = storage_key("http://localhost:3001::A/config.json");
    let second = storage_key("http://localhost:3001::B/config.json");

    assert_ne!(first, second);
    assert!(first.starts_with("cred-"));
    assert!(second.starts_with("cred-"));
}

#[test]
fn normalize_secret_trims_and_treats_blank_as_none() {
    assert_eq!(normalize_secret(None), None);
    assert_eq!(normalize_secret(Some("")), None);
    assert_eq!(normalize_secret(Some("   \t\n  ")), None);
    assert_eq!(normalize_secret(Some("  tok-123  ")), Some("tok-123"));
}

#[test]
fn secure_store_dir_prefers_env_and_errors_without_home() {
    let custom = secure_store_dir_with_sources(
        Some("  /custom/store  ".to_string()),
        Some(PathBuf::from("/home/user")),
    )
    .unwrap();
    assert_eq!(custom, PathBuf::from("/custom/store"));

    let fallback =
        secure_store_dir_with_sources(Some("   ".to_string()), Some(PathBuf::from("/home/user")))
            .unwrap();
    assert_eq!(
        fallback,
        PathBuf::from("/home/user")
            .join(".aelion")
            .join("secure-store")
    );

    let err = secure_store_dir_with_sources(None, None).unwrap_err();
    assert!(err.contains("home directory"));
}

#[test]
fn secure_storage_round_trips_overwrites_and_clears_tokens_in_isolated_dir() {
    let dir = tempdir().unwrap();
    let store_dir = dir.path().join("store");
    let storage = SecureStorage::with_dir(
        "profile::prod::https://panel.example.com",
        store_dir.clone(),
    );

    assert_eq!(storage.get_access_token().unwrap(), None);
    assert_eq!(storage.get_refresh_token().unwrap(), None);

    storage.set_access_token(Some("access-secret-123")).unwrap();
    storage
        .set_refresh_token(Some("refresh-secret-456"))
        .unwrap();

    assert_eq!(
        storage.get_access_token().unwrap().as_deref(),
        Some("access-secret-123")
    );
    assert_eq!(
        storage.get_refresh_token().unwrap().as_deref(),
        Some("refresh-secret-456")
    );

    // Atomic overwrite leaves no leftover .tmp files and preserves latest token.
    storage
        .set_access_token(Some("  access-secret-rotated  "))
        .unwrap();
    assert_eq!(
        storage.get_access_token().unwrap().as_deref(),
        Some("access-secret-rotated")
    );
    let entries: Vec<_> = fs::read_dir(&store_dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    assert!(!entries.iter().any(|name| name.ends_with(".tmp")));

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let dir_mode = fs::metadata(&store_dir).unwrap().permissions().mode() & 0o777;
        assert_eq!(dir_mode, 0o700);
        for entry in fs::read_dir(&store_dir).unwrap() {
            let file_mode = fs::metadata(entry.unwrap().path())
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(file_mode, 0o600);
        }
    }

    // Empty / whitespace secret clears stored credential.
    storage.set_access_token(Some("   ")).unwrap();
    assert_eq!(storage.get_access_token().unwrap(), None);

    storage.set_refresh_token(None).unwrap();
    assert_eq!(storage.get_refresh_token().unwrap(), None);

    // Clearing already-absent tokens succeeds cleanly.
    storage.set_access_token(None).unwrap();
    storage.set_refresh_token(None).unwrap();
}

#[test]
fn secure_storage_isolates_different_context_keys_and_redacts_debug() {
    let dir = tempdir().unwrap();
    let store_dir = dir.path().join("store");
    let staging = SecureStorage::with_dir("profile::staging::http://10.0.0.10", store_dir.clone());
    let prod = SecureStorage::with_dir("profile::prod::https://panel.example.com", store_dir);

    staging.set_access_token(Some("staging-secret")).unwrap();
    prod.set_access_token(Some("prod-secret")).unwrap();

    assert_eq!(
        staging.get_access_token().unwrap().as_deref(),
        Some("staging-secret")
    );
    assert_eq!(
        prod.get_access_token().unwrap().as_deref(),
        Some("prod-secret")
    );

    let dbg = format!("{:?}", prod);
    assert!(!dbg.contains("prod-secret"));
    assert!(dbg.contains("SecureStorage"));
}

#[test]
fn secure_storage_recovers_gracefully_from_corrupted_or_empty_files() {
    let dir = tempdir().unwrap();
    let store_dir = dir.path().join("store");
    fs::create_dir_all(&store_dir).unwrap();

    let target = "https://panel.example.com::corrupt-test";
    let key = storage_key(target);
    let storage = SecureStorage::with_dir(target, store_dir.clone());

    #[cfg(windows)]
    let (access_file, refresh_file) = (
        store_dir.join(format!("{}-access-token.bin", key)),
        store_dir.join(format!("{}-refresh-token.bin", key)),
    );
    #[cfg(not(windows))]
    let (access_file, refresh_file) = (
        store_dir.join(format!("{}-access-token.secret", key)),
        store_dir.join(format!("{}-refresh-token.secret", key)),
    );

    // Corrupted non-UTF8 / invalid DPAPI bytes recover to Ok(None) and remove broken file.
    fs::write(&access_file, [0xff, 0xfe, 0x00, 0x01, 0xde, 0xad]).unwrap();
    assert_eq!(storage.get_access_token().unwrap(), None);
    assert!(!access_file.exists());

    // Empty / whitespace file recovers to Ok(None) and cleans up.
    fs::write(&refresh_file, b"").unwrap();
    assert_eq!(storage.get_refresh_token().unwrap(), None);
    assert!(!refresh_file.exists());

    // Subsequent write succeeds cleanly after recovery.
    storage.set_access_token(Some("recovered-token")).unwrap();
    assert_eq!(
        storage.get_access_token().unwrap().as_deref(),
        Some("recovered-token")
    );
}

#[test]
fn secure_storage_surfaces_init_error_without_panicking() {
    let storage = SecureStorage::with_init_error("target", "no home dir".to_string());
    assert!(matches!(
        storage.get_access_token(),
        Err(CliError::Config(_))
    ));
    assert!(matches!(
        storage.get_refresh_token(),
        Err(CliError::Config(_))
    ));
    assert!(matches!(
        storage.set_access_token(Some("tok")),
        Err(CliError::Config(_))
    ));
    assert!(matches!(
        storage.set_refresh_token(Some("tok")),
        Err(CliError::Config(_))
    ));
}

#[test]
fn secure_storage_reports_error_when_store_dir_or_target_path_is_invalid() {
    let dir = tempdir().unwrap();
    let blocked = dir.path().join("file-blocking-dir");
    fs::write(&blocked, "not a directory").unwrap();

    let storage = SecureStorage::with_dir("blocked-target", blocked);
    let err = storage.set_access_token(Some("tok-123")).unwrap_err();
    assert!(matches!(err, CliError::Config(_)));

    // Missing parent directory on atomic write helper returns clean Config error.
    let no_parent =
        super::atomic_write_secret_bytes(std::path::Path::new("orphan"), b"abc", "token")
            .unwrap_err();
    assert!(matches!(no_parent, CliError::Config(_)));

    // Placing a directory at the secret file path triggers read/commit/clear IO error paths.
    let store_dir = dir.path().join("dir-collision");
    fs::create_dir_all(&store_dir).unwrap();
    let target = "https://panel.example.com::dir-collision";
    let key = storage_key(target);
    let colliding = SecureStorage::with_dir(target, store_dir.clone());
    #[cfg(windows)]
    let access_file = store_dir.join(format!("{}-access-token.bin", key));
    #[cfg(not(windows))]
    let access_file = store_dir.join(format!("{}-access-token.secret", key));
    fs::create_dir_all(&access_file).unwrap();

    assert!(matches!(
        colliding.get_access_token(),
        Err(CliError::Config(_))
    ));
    assert!(matches!(
        colliding.set_access_token(Some("tok")),
        Err(CliError::Config(_))
    ));
    assert!(matches!(
        colliding.set_access_token(None),
        Err(CliError::Config(_))
    ));
}

#[cfg(windows)]
#[test]
fn windows_dpapi_encrypt_decrypt_roundtrip_and_error_paths() {
    let plaintext = b"dpapi-secret-payload";
    let ciphertext = super::protect_bytes(plaintext).unwrap();
    assert_ne!(ciphertext.as_slice(), plaintext);
    assert_eq!(super::unprotect_bytes(&ciphertext).unwrap(), plaintext);

    assert!(super::protect_bytes(b"").is_err());
    assert!(super::unprotect_bytes(b"").is_err());
    assert!(super::unprotect_bytes(b"not-valid-dpapi-ciphertext").is_err());

    let dir = tempdir().unwrap();
    let store_dir = dir.path().join("store");
    fs::create_dir_all(&store_dir).unwrap();
    let target = "https://panel.example.com::invalid-utf8-dpapi";
    let key = storage_key(target);
    let storage = SecureStorage::with_dir(target, store_dir.clone());
    let access_file = store_dir.join(format!("{}-access-token.bin", key));

    // Invalid UTF-8 inside valid DPAPI ciphertext triggers graceful recovery.
    let encrypted_bad_utf8 = super::protect_bytes(&[0xff, 0xfe, 0xfd]).unwrap();
    fs::write(&access_file, encrypted_bad_utf8).unwrap();
    assert_eq!(storage.get_access_token().unwrap(), None);
    assert!(!access_file.exists());

    // Whitespace-only plaintext inside valid DPAPI ciphertext clears and returns None.
    let encrypted_spaces = super::protect_bytes(b"   \t  ").unwrap();
    fs::write(&access_file, encrypted_spaces).unwrap();
    assert_eq!(storage.get_access_token().unwrap(), None);
    assert!(!access_file.exists());
}

#[test]
fn plaintext_fallback_warning_formats_reason_and_path_clearly() {
    let path = std::path::Path::new("/home/user/.aelion/secure-store/cred-123-access-token.secret");
    let with_reason = format_plaintext_fallback_warning(
        "storing",
        "access token",
        path,
        Some("secret-service unavailable"),
    );
    assert!(with_reason.contains("OS keyring unavailable"));
    assert!(with_reason.contains("secret-service unavailable"));
    assert!(with_reason.contains("0600"));
    assert!(with_reason.contains("cred-123-access-token.secret"));
    assert!(with_reason.contains("AELION_API_KEY"));

    let without_reason = format_plaintext_fallback_warning("reading", "refresh token", path, None);
    assert!(without_reason.contains("OS keyring unavailable while reading refresh token;"));
    assert!(!without_reason.contains("()"));

    warn_plaintext_fallback_once("storing", "access token", path, Some("no dbus"));
    warn_plaintext_fallback_once("storing", "refresh token", path, Some("no dbus"));
}
