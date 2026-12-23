use super::{fnv1a64, SecureStorage};

#[test]
fn fnv1a64_is_stable_for_known_input() {
    assert_eq!(
        fnv1a64(b"http://localhost:3001::C:/temp/config.json"),
        0x4a00638e1c4727af
    );
}

#[test]
fn storage_key_hash_changes_with_input() {
    let first = super::storage_key("http://localhost:3001::A/config.json");
    let second = super::storage_key("http://localhost:3001::B/config.json");

    assert_ne!(first, second);
    assert!(first.starts_with("cred-"));
    assert!(second.starts_with("cred-"));
}

#[test]
fn secure_storage_round_trips_and_clears_tokens() {
    let target = format!(
        "http://localhost:3001::secure-storage-round-trip-{}",
        std::process::id()
    );
    let storage = SecureStorage::new(&target);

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

    storage.set_access_token(None).unwrap();
    storage.set_refresh_token(None).unwrap();

    assert_eq!(storage.get_access_token().unwrap(), None);
    assert_eq!(storage.get_refresh_token().unwrap(), None);
}
