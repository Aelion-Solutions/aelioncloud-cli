use super::{add, list, remove, show, use_profile};
use crate::cli::{CommandContext, GlobalArgs};
use crate::commands::test_support::init_test_output;
use crate::config::Config;
use std::fs;
use tempfile::tempdir;

#[tokio::test]
async fn context_lifecycle_manages_profiles_and_never_writes_tokens() {
    init_test_output();

    let dir = tempdir().unwrap();
    let config_path = dir.path().join("config.json");
    let ctx = CommandContext::new(GlobalArgs {
        config: Some(config_path.clone()),
        json: true,
        quiet: true,
        no_color: true,
        yes: true,
        ..Default::default()
    });

    add(&ctx, "staging", Some("http://10.0.0.55".to_string()), true)
        .await
        .unwrap();
    add(
        &ctx,
        "prod",
        Some("https://panel.example.com".to_string()),
        false,
    )
    .await
    .unwrap();

    let mut staging_cfg =
        Config::load_with_profile(Some(config_path.as_path()), Some("staging")).unwrap();
    staging_cfg.token = Some("super-secret-staging-token".to_string());
    staging_cfg
        .save_with_path(Some(config_path.as_path()))
        .unwrap();

    list(&ctx).await.unwrap();
    show(&ctx, None).await.unwrap();

    use_profile(&ctx, "prod").await.unwrap();
    let active = Config::load_with_path(Some(config_path.as_path())).unwrap();
    assert_eq!(active.selected_profile.as_deref(), Some("prod"));
    assert_eq!(active.host, "https://panel.example.com");
    assert!(active.token.is_none());

    let raw = fs::read_to_string(&config_path).unwrap();
    assert!(!raw.contains("super-secret-staging-token"));

    let dry_ctx = CommandContext::new(GlobalArgs {
        config: Some(config_path.clone()),
        json: true,
        quiet: true,
        no_color: true,
        dry_run: true,
        ..Default::default()
    });
    remove(&dry_ctx, "staging", true).await.unwrap();
    let still_present = Config::load_raw_with_path(Some(config_path.as_path())).unwrap();
    assert!(still_present.profiles.contains_key("staging"));

    remove(&ctx, "staging", true).await.unwrap();
    remove(&ctx, "prod", true).await.unwrap();
    let cleaned = Config::load_raw_with_path(Some(config_path.as_path())).unwrap();
    assert!(cleaned.profiles.is_empty());
}
