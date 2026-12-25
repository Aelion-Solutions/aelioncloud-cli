use super::{add, list, remove, show, use_profile};
use crate::cli::{CommandContext, GlobalArgs};
use crate::commands::test_support::init_test_output;
use crate::config::{AuthKind, Config};
use crate::error::CliError;
use std::fs;
use std::path::PathBuf;
use tempfile::tempdir;

fn make_ctx(config_path: PathBuf, json: bool, yes: bool, dry_run: bool) -> CommandContext {
    CommandContext::new(GlobalArgs {
        config: Some(config_path),
        json,
        quiet: true,
        no_color: true,
        yes,
        dry_run,
        ..Default::default()
    })
}

#[tokio::test]
async fn context_lifecycle_manages_profiles_and_never_writes_tokens() {
    init_test_output();

    let dir = tempdir().unwrap();
    let config_path = dir.path().join("config.json");
    let ctx = make_ctx(config_path.clone(), true, true, false);

    add(
        &ctx,
        "staging",
        Some("http://127.0.0.1:3001".to_string()),
        true,
    )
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

    let dry_ctx = make_ctx(config_path.clone(), true, false, true);
    remove(&dry_ctx, "staging", true).await.unwrap();
    let still_present = Config::load_raw_with_path(Some(config_path.as_path())).unwrap();
    assert!(still_present.profiles.contains_key("staging"));

    remove(&ctx, "staging", true).await.unwrap();
    remove(&ctx, "prod", true).await.unwrap();
    let cleaned = Config::load_raw_with_path(Some(config_path.as_path())).unwrap();
    assert!(cleaned.profiles.is_empty());
}

#[tokio::test]
async fn context_table_and_json_modes_cover_empty_jwt_api_key_and_unauthenticated_profiles() {
    init_test_output();
    let dir = tempdir().unwrap();
    let config_path = dir.path().join("config.json");

    let json_ctx = make_ctx(config_path.clone(), true, true, false);
    let tbl_ctx = make_ctx(config_path.clone(), false, true, false);

    // Empty profiles list in both JSON and table modes
    list(&json_ctx).await.unwrap();
    list(&tbl_ctx).await.unwrap();
    show(&tbl_ctx, None).await.unwrap();

    // Add profiles in table mode (activated and non-activated) and via global --host fallback
    add(
        &tbl_ctx,
        "dev",
        Some("http://127.0.0.1:3001".to_string()),
        true,
    )
    .await
    .unwrap();
    let host_fallback_ctx = CommandContext::new(GlobalArgs {
        config: Some(config_path.clone()),
        host: Some("https://api.example.com".to_string()),
        json: false,
        quiet: true,
        no_color: true,
        yes: true,
        ..Default::default()
    });
    add(&host_fallback_ctx, "prod", None, false).await.unwrap();
    add(
        &tbl_ctx,
        "unauth",
        Some("https://staging.example.com".to_string()),
        false,
    )
    .await
    .unwrap();

    // Authenticate `dev` with JWT and `prod` with ApiKey
    let mut dev_cfg = Config::load_with_profile(Some(config_path.as_path()), Some("dev")).unwrap();
    dev_cfg.set_auth_kind(AuthKind::Jwt);
    dev_cfg.token = Some("jwt-dev-secret".to_string());
    dev_cfg.username = Some("alice".to_string());
    dev_cfg.user_id = Some("user_1".to_string());
    dev_cfg.save_with_path(Some(config_path.as_path())).unwrap();

    let mut prod_cfg =
        Config::load_with_profile(Some(config_path.as_path()), Some("prod")).unwrap();
    prod_cfg.set_auth_kind(AuthKind::ApiKey);
    prod_cfg.token = Some("ael_prod_secret".to_string());
    prod_cfg.username = Some("ci-bot".to_string());
    prod_cfg.user_id = Some("user_2".to_string());
    prod_cfg
        .save_with_path(Some(config_path.as_path()))
        .unwrap();

    // Verify config file never contains any secret tokens
    let raw = fs::read_to_string(&config_path).unwrap();
    assert!(!raw.contains("jwt-dev-secret"));
    assert!(!raw.contains("ael_prod_secret"));

    // List and show in both JSON and table modes
    list(&tbl_ctx).await.unwrap();
    list(&json_ctx).await.unwrap();
    show(&tbl_ctx, None).await.unwrap();
    show(&tbl_ctx, Some("prod".to_string())).await.unwrap();
    show(&tbl_ctx, Some("unauth".to_string())).await.unwrap();

    // Global --profile and --host override on `show`
    let override_ctx = CommandContext::new(GlobalArgs {
        config: Some(config_path.clone()),
        profile: Some("prod".to_string()),
        host: Some("https://override.example.com".to_string()),
        json: true,
        quiet: true,
        no_color: true,
        ..Default::default()
    });
    show(&override_ctx, None).await.unwrap();

    // Switch active profile in table mode
    use_profile(&tbl_ctx, "prod").await.unwrap();
    let after_use = Config::load_with_path(Some(config_path.as_path())).unwrap();
    assert_eq!(after_use.active_profile.as_deref(), Some("prod"));
    assert_eq!(after_use.token.as_deref(), Some("ael_prod_secret"));

    // Removing non-active profile preserves active profile and its token
    remove(&tbl_ctx, "unauth", true).await.unwrap();
    let still_active = Config::load_with_path(Some(config_path.as_path())).unwrap();
    assert_eq!(still_active.active_profile.as_deref(), Some("prod"));
    assert_eq!(still_active.token.as_deref(), Some("ael_prod_secret"));

    // Removing active profile clears active_profile and stored credentials
    remove(&tbl_ctx, "prod", true).await.unwrap();
    let after_remove_active = Config::load_with_path(Some(config_path.as_path())).unwrap();
    assert!(after_remove_active.active_profile.is_none());
    assert!(after_remove_active.token.is_none());
    assert!(
        !Config::profile_has_token("prod", "https://api.example.com", config_path.as_path())
            .unwrap()
    );

    // Cleanup remaining profile
    remove(&tbl_ctx, "dev", true).await.unwrap();
}

#[tokio::test]
async fn context_updating_profile_host_clears_stale_credentials_and_metadata() {
    init_test_output();
    let dir = tempdir().unwrap();
    let config_path = dir.path().join("config.json");
    let ctx = make_ctx(config_path.clone(), true, true, false);

    add(
        &ctx,
        "staging",
        Some("https://old-staging.example.com".to_string()),
        true,
    )
    .await
    .unwrap();

    let mut cfg = Config::load_with_profile(Some(config_path.as_path()), Some("staging")).unwrap();
    cfg.set_auth_kind(AuthKind::ApiKey);
    cfg.token = Some("old-host-secret".to_string());
    cfg.username = Some("old-user".to_string());
    cfg.user_id = Some("old_uid".to_string());
    cfg.save_with_path(Some(config_path.as_path())).unwrap();

    // Re-adding with the SAME host preserves credentials and user metadata
    add(
        &ctx,
        "staging",
        Some("https://old-staging.example.com/".to_string()),
        true,
    )
    .await
    .unwrap();
    let unchanged =
        Config::load_with_profile(Some(config_path.as_path()), Some("staging")).unwrap();
    assert_eq!(unchanged.token.as_deref(), Some("old-host-secret"));
    assert_eq!(unchanged.username.as_deref(), Some("old-user"));

    // Updating to a DIFFERENT host clears old credentials and resets stale identity fields
    add(
        &ctx,
        "staging",
        Some("https://new-staging.example.com".to_string()),
        true,
    )
    .await
    .unwrap();
    let updated = Config::load_with_profile(Some(config_path.as_path()), Some("staging")).unwrap();
    assert_eq!(updated.host, "https://new-staging.example.com");
    assert!(updated.token.is_none());
    assert!(updated.username.is_none());
    assert!(updated.user_id.is_none());
    assert_eq!(updated.auth_kind(), AuthKind::Jwt);
    assert!(!Config::profile_has_token(
        "staging",
        "https://old-staging.example.com",
        config_path.as_path()
    )
    .unwrap());

    remove(&ctx, "staging", true).await.unwrap();
}

#[tokio::test]
async fn context_validation_errors_and_dry_run_guards() {
    init_test_output();
    let dir = tempdir().unwrap();
    let config_path = dir.path().join("config.json");
    let ctx = make_ctx(config_path.clone(), true, true, false);
    let dry_ctx = make_ctx(config_path.clone(), true, false, true);

    // Missing host URL fails
    let err = add(&ctx, "staging", None, false).await.unwrap_err();
    assert!(matches!(err, CliError::Config(_)));
    assert!(err.to_string().contains("Host URL is required"));

    // Insecure non-local HTTP host fails
    let err = add(
        &ctx,
        "insecure",
        Some("http://panel.example.com".to_string()),
        false,
    )
    .await
    .unwrap_err();
    assert!(matches!(err, CliError::Config(_)));
    assert!(err.to_string().contains("https"));

    // Invalid profile names (whitespace, slashes, empty, too long) fail across all subcommands
    let too_long = "a".repeat(65);
    for bad_name in [
        "", "   ", " staging", "staging ", "bad/name", "bad name", &too_long,
    ] {
        assert!(matches!(
            add(
                &ctx,
                bad_name,
                Some("https://panel.example.com".to_string()),
                false
            )
            .await,
            Err(CliError::Config(_))
        ));
        assert!(matches!(
            use_profile(&ctx, bad_name).await,
            Err(CliError::Config(_))
        ));
        assert!(matches!(
            remove(&ctx, bad_name, true).await,
            Err(CliError::Config(_))
        ));
        assert!(matches!(
            show(&ctx, Some(bad_name.to_string())).await,
            Err(CliError::Config(_))
        ));
    }

    // Dry-run add and use do not persist anything
    add(
        &dry_ctx,
        "preview",
        Some("https://preview.example.com".to_string()),
        true,
    )
    .await
    .unwrap();
    use_profile(&dry_ctx, "preview").await.unwrap();
    assert!(!config_path.exists());

    // Non-existent profiles fail cleanly on use, remove, show
    assert!(matches!(
        use_profile(&ctx, "missing").await,
        Err(CliError::Config(_))
    ));
    assert!(matches!(
        remove(&ctx, "missing", true).await,
        Err(CliError::Config(_))
    ));
    assert!(matches!(
        show(&ctx, Some("missing".to_string())).await,
        Err(CliError::Config(_))
    ));
}
