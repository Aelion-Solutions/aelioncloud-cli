use super::fnv1a64;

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
