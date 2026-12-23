use super::{complete, status};
use crate::cli::SetupCompleteArgs;
use crate::commands::test_support::{
    dry_run_test_context, init_test_output, success_envelope, test_context,
};
use serde_json::json;
use tempfile::tempdir;
use wiremock::matchers::{body_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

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
