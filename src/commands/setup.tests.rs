use super::{complete, status};
use crate::cli::{CommandContext, GlobalArgs, SetupCompleteArgs};
use crate::commands::test_support::{
    dry_run_test_context, init_test_output, success_envelope, test_context,
};
use crate::error::CliError;
use serde_json::json;
use std::path::PathBuf;
use tempfile::tempdir;
use wiremock::matchers::{body_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn table_context(host: String, config_path: PathBuf) -> CommandContext {
    CommandContext::new(GlobalArgs {
        host: Some(host),
        config: Some(config_path),
        json: false,
        quiet: false,
        no_color: true,
        ..Default::default()
    })
}

fn quiet_table_context(host: String, config_path: PathBuf) -> CommandContext {
    CommandContext::new(GlobalArgs {
        host: Some(host),
        config: Some(config_path),
        json: false,
        quiet: true,
        no_color: true,
        ..Default::default()
    })
}

fn full_setup_args() -> SetupCompleteArgs {
    SetupCompleteArgs {
        token: "bootstrap-secret-token".to_string(),
        admin_username: "admin".to_string(),
        admin_email: "admin@example.com".to_string(),
        admin_password: Some("StrongPassword123!".to_string()),
        current_password: Some("InitialPassword123!".to_string()),
        site_name: Some("Aelion Cloud".to_string()),
        site_description: Some("Managed Minecraft Cloud".to_string()),
        frontend_url: Some("https://panel.example.com".to_string()),
        backend_url: Some("https://api.example.com".to_string()),
        allow_registration: Some(false),
        two_factor: Some(true),
        max_login_attempts: Some(5),
    }
}

#[tokio::test]
async fn setup_status_and_complete_use_bootstrap_token_header() {
    init_test_output();

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/setup/status"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "setupRequired": true,
                "adminExists": false
            }))),
        )
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/setup/complete"))
        .and(header("x-setup-token", "bootstrap-secret"))
        .and(body_json(json!({
            "adminUsername": "admin",
            "adminEmail": "admin@example.com",
            "adminPassword": "StrongPassword123!",
            "siteName": "Aelion Cloud"
        })))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "message": "Setup completed successfully",
                "redirectTo": "/login"
            }))),
        )
        .mount(&server)
        .await;

    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");

    let args = SetupCompleteArgs {
        token: "bootstrap-secret".to_string(),
        admin_username: "admin".to_string(),
        admin_email: "admin@example.com".to_string(),
        admin_password: Some("StrongPassword123!".to_string()),
        current_password: None,
        site_name: Some("Aelion Cloud".to_string()),
        site_description: None,
        frontend_url: None,
        backend_url: None,
        allow_registration: None,
        two_factor: None,
        max_login_attempts: None,
    };

    let dry_ctx = dry_run_test_context(server.uri(), config_path.clone());
    complete(&dry_ctx, &args).await.unwrap();

    let ctx = test_context(server.uri(), config_path);
    status(&ctx).await.unwrap();
    complete(&ctx, &args).await.unwrap();
}

#[tokio::test]
async fn setup_table_mode_and_full_payload_fields_work() {
    init_test_output();
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/api/setup/status"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "setupRequired": false,
                "adminExists": true
            }))),
        )
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/setup/complete"))
        .and(header("x-setup-token", "bootstrap-secret-token"))
        .and(body_json(json!({
            "adminUsername": "admin",
            "adminEmail": "admin@example.com",
            "adminPassword": "StrongPassword123!",
            "currentPassword": "InitialPassword123!",
            "siteName": "Aelion Cloud",
            "siteDescription": "Managed Minecraft Cloud",
            "frontendUrl": "https://panel.example.com",
            "backendUrl": "https://api.example.com",
            "allowRegistration": false,
            "twoFactorEnabled": true,
            "maxLoginAttempts": 5
        })))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "message": null,
                "redirectTo": "/login"
            }))),
        )
        .expect(1)
        .mount(&server)
        .await;

    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");
    let args = full_setup_args();

    // Dry run sends zero requests and redacts both password fields
    let dry_ctx = dry_run_test_context(server.uri(), config_path.clone());
    complete(&dry_ctx, &args).await.unwrap();

    // Table mode status (setupRequired=false, adminExists=true) and complete (message=null fallback)
    let tbl_ctx = table_context(server.uri(), config_path.clone());
    status(&tbl_ctx).await.unwrap();
    complete(&tbl_ctx, &args).await.unwrap();

    // Also cover table mode status with setupRequired=true, adminExists=false (both human and quiet)
    let pending_server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/setup/status"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "setupRequired": true,
                "adminExists": false
            }))),
        )
        .expect(2)
        .mount(&pending_server)
        .await;
    status(&table_context(pending_server.uri(), config_path.clone()))
        .await
        .unwrap();
    status(&quiet_table_context(pending_server.uri(), config_path))
        .await
        .unwrap();
}

#[tokio::test]
async fn setup_validates_inputs_and_never_leaks_secrets_in_errors() {
    init_test_output();
    let server = MockServer::start().await;
    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");
    let ctx = test_context(server.uri(), config_path.clone());

    // Empty token
    let mut bad = full_setup_args();
    bad.token = "   ".to_string();
    assert!(matches!(
        complete(&ctx, &bad).await,
        Err(CliError::Config(_))
    ));

    // Control characters in token (must NOT leak token into error message!)
    let mut bad = full_setup_args();
    bad.token = "secret-bootstrap\r\nX-Injected: 1".to_string();
    let err = complete(&ctx, &bad).await.unwrap_err();
    assert!(matches!(err, CliError::Config(_)));
    assert!(!err.to_string().contains("secret-bootstrap"));

    // Empty username / email
    let mut bad = full_setup_args();
    bad.admin_username = " ".to_string();
    assert!(matches!(
        complete(&ctx, &bad).await,
        Err(CliError::Config(_))
    ));

    let mut bad = full_setup_args();
    bad.admin_email = "".to_string();
    assert!(matches!(
        complete(&ctx, &bad).await,
        Err(CliError::Config(_))
    ));

    // Short password (must NOT leak password into error message!)
    let mut bad = full_setup_args();
    bad.admin_password = Some("short1!".to_string());
    let err = complete(&ctx, &bad).await.unwrap_err();
    assert!(matches!(err, CliError::Config(_)));
    assert!(!err.to_string().contains("short1!"));

    // Out-of-range max_login_attempts
    for invalid_attempts in [0, 21, -1] {
        let mut bad = full_setup_args();
        bad.max_login_attempts = Some(invalid_attempts);
        assert!(matches!(
            complete(&ctx, &bad).await,
            Err(CliError::Config(_))
        ));
    }

    // HTTP error responses never leak setup token or password
    for (status_code, msg, expect_auth) in [
        (401u16, "Invalid setup token", true),
        (403, "Setup is locked", false),
        (409, "Panel setup already completed", false),
        (500, "Database unavailable", false),
    ] {
        let err_server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/setup/status"))
            .respond_with(ResponseTemplate::new(status_code).set_body_json(json!({
                "success": false,
                "error": { "code": "ERR", "message": msg }
            })))
            .mount(&err_server)
            .await;
        Mock::given(method("POST"))
            .and(path("/api/setup/complete"))
            .respond_with(ResponseTemplate::new(status_code).set_body_json(json!({
                "success": false,
                "error": { "code": "ERR", "message": msg }
            })))
            .mount(&err_server)
            .await;

        let err_ctx = test_context(err_server.uri(), config_path.clone());
        let args = full_setup_args();
        for err in [
            status(&err_ctx).await.unwrap_err(),
            complete(&err_ctx, &args).await.unwrap_err(),
        ] {
            if expect_auth {
                assert!(matches!(err, CliError::Auth(_)));
            } else if status_code == 403 {
                assert!(matches!(err, CliError::Forbidden(_)));
            } else {
                assert!(matches!(err, CliError::Api(_)));
            }
            let rendered = err.to_string();
            assert!(rendered.contains(msg));
            assert!(!rendered.contains(&args.token));
            assert!(!rendered.contains("StrongPassword123!"));
        }
    }
}
