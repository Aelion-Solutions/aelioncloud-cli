use super::{list, revoke, revoke_all};
use crate::cli::{CommandContext, GlobalArgs};
use crate::commands::test_support::{
    cleanup_config, confirmed_test_context, dry_run_test_context, init_test_output,
    live_backend_jwt_token, live_backend_url, save_authenticated_config, session_fixture,
    success_envelope, test_context,
};
use crate::config::AuthKind;
use crate::error::CliError;
use serde_json::{json, Value};
use std::path::PathBuf;
use tempfile::tempdir;
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn table_context(host: String, config_path: PathBuf, yes: bool) -> CommandContext {
    CommandContext::new(GlobalArgs {
        host: Some(host),
        config: Some(config_path),
        json: false,
        quiet: true,
        no_color: true,
        yes,
        ..Default::default()
    })
}

#[tokio::test]
async fn list_fetches_sessions_from_stub_server() {
    init_test_output();

    if let Some(base_url) = live_backend_url() {
        let jwt = live_backend_jwt_token().expect("AELION_CLI_TEST_JWT is required when AELION_CLI_TEST_BACKEND_URL is set for authenticated command tests");
        let temp_dir = tempdir().unwrap();
        let config_path = temp_dir.path().join("config.json");
        save_authenticated_config(
            config_path.as_path(),
            &base_url,
            crate::config::AuthKind::Jwt,
            &jwt,
        );

        let context = test_context(base_url.clone(), config_path.clone());
        list(&context).await.unwrap();

        cleanup_config(config_path.as_path());
        return;
    }

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/users/me/sessions"))
        .and(header("authorization", "Bearer stub-access-token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(vec![session_fixture("sess_1")]))
        .mount(&server)
        .await;

    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");
    save_authenticated_config(
        config_path.as_path(),
        &server.uri(),
        crate::config::AuthKind::Jwt,
        "stub-access-token",
    );

    let context = test_context(server.uri(), config_path.clone());
    list(&context).await.unwrap();

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn revoke_calls_delete_endpoint_on_stub_server() {
    init_test_output();

    if let Some(base_url) = live_backend_url() {
        let jwt = live_backend_jwt_token().expect("AELION_CLI_TEST_JWT is required when AELION_CLI_TEST_BACKEND_URL is set for authenticated command tests");
        let temp_dir = tempdir().unwrap();
        let config_path = temp_dir.path().join("config.json");
        save_authenticated_config(
            config_path.as_path(),
            &base_url,
            crate::config::AuthKind::Jwt,
            &jwt,
        );

        let context = confirmed_test_context(base_url.clone(), config_path.clone());
        revoke(&context, "sess_1", false).await.unwrap();

        cleanup_config(config_path.as_path());
        return;
    }

    let server = MockServer::start().await;
    Mock::given(method("DELETE"))
        .and(path("/api/users/me/sessions/sess_1"))
        .and(header("authorization", "Bearer stub-access-token"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(serde_json::Value::Null)),
        )
        .mount(&server)
        .await;

    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");
    save_authenticated_config(
        config_path.as_path(),
        &server.uri(),
        crate::config::AuthKind::Jwt,
        "stub-access-token",
    );

    let context = confirmed_test_context(server.uri(), config_path.clone());
    revoke(&context, "sess_1", false).await.unwrap();

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn revoke_all_calls_collection_delete_endpoint_on_stub_server() {
    init_test_output();

    if let Some(base_url) = live_backend_url() {
        let jwt = live_backend_jwt_token().expect("AELION_CLI_TEST_JWT is required when AELION_CLI_TEST_BACKEND_URL is set for authenticated command tests");
        let temp_dir = tempdir().unwrap();
        let config_path = temp_dir.path().join("config.json");
        save_authenticated_config(
            config_path.as_path(),
            &base_url,
            crate::config::AuthKind::Jwt,
            &jwt,
        );

        let context = confirmed_test_context(base_url.clone(), config_path.clone());
        revoke_all(&context, false).await.unwrap();

        cleanup_config(config_path.as_path());
        return;
    }

    let server = MockServer::start().await;
    Mock::given(method("DELETE"))
        .and(path("/api/users/me/sessions"))
        .and(header("authorization", "Bearer stub-access-token"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(serde_json::Value::Null)),
        )
        .mount(&server)
        .await;

    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");
    save_authenticated_config(
        config_path.as_path(),
        &server.uri(),
        crate::config::AuthKind::Jwt,
        "stub-access-token",
    );

    let context = confirmed_test_context(server.uri(), config_path.clone());
    revoke_all(&context, false).await.unwrap();

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn sessions_table_output_empty_list_and_dry_run_work() {
    init_test_output();
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/api/users/me/sessions"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!([
                session_fixture("sess_1234567890"),
                {
                    "id": "sess_2",
                    "deviceName": null,
                    "ipAddress": null,
                    "lastUsedAt": "2026-05-01T12:00:00Z",
                    "createdAt": "2026-05-01T10:00:00Z",
                    "expiresAt": "2026-05-02T10:00:00Z"
                }
            ]))),
        )
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("DELETE"))
        .and(path("/api/users/me/sessions/sess_1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_envelope(Value::Null)))
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("DELETE"))
        .and(path("/api/users/me/sessions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_envelope(Value::Null)))
        .expect(1)
        .mount(&server)
        .await;

    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");
    save_authenticated_config(
        config_path.as_path(),
        &server.uri(),
        AuthKind::Jwt,
        "stub-access-token",
    );

    let dry_ctx = dry_run_test_context(server.uri(), config_path.clone());
    revoke(&dry_ctx, "sess_1", false).await.unwrap();
    revoke_all(&dry_ctx, false).await.unwrap();

    let tbl_ctx = table_context(server.uri(), config_path.clone(), true);
    list(&tbl_ctx).await.unwrap();
    revoke(&tbl_ctx, "sess_1", true).await.unwrap();
    revoke_all(&tbl_ctx, true).await.unwrap();

    // Empty session list in table and JSON mode
    let empty_server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/users/me/sessions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_envelope(json!([]))))
        .expect(2)
        .mount(&empty_server)
        .await;
    save_authenticated_config(
        config_path.as_path(),
        &empty_server.uri(),
        AuthKind::Jwt,
        "stub-access-token",
    );
    list(&table_context(
        empty_server.uri(),
        config_path.clone(),
        true,
    ))
    .await
    .unwrap();
    list(&test_context(empty_server.uri(), config_path.clone()))
        .await
        .unwrap();

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn sessions_revoke_rejects_traversal_encodes_special_chars_and_handles_http_errors() {
    init_test_output();
    let server = MockServer::start().await;

    Mock::given(method("DELETE"))
        .and(path("/api/users/me/sessions/sess%3Fall%3Dtrue%23x"))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_envelope(Value::Null)))
        .expect(1)
        .mount(&server)
        .await;

    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");
    let secret_token = "jwt-session-secret-token";

    // Unauthenticated returns Auth error
    let unauth_ctx = confirmed_test_context(server.uri(), config_path.clone());
    assert!(matches!(list(&unauth_ctx).await, Err(CliError::Auth(_))));
    assert!(matches!(
        revoke(&unauth_ctx, "sess_1", true).await,
        Err(CliError::Auth(_))
    ));
    assert!(matches!(
        revoke_all(&unauth_ctx, true).await,
        Err(CliError::Auth(_))
    ));

    save_authenticated_config(
        config_path.as_path(),
        &server.uri(),
        AuthKind::Jwt,
        secret_token,
    );
    let ctx = confirmed_test_context(server.uri(), config_path.clone());

    // Special query/fragment characters stay encoded inside the single segment
    revoke(&ctx, "sess?all=true#x", false).await.unwrap();

    // Without --yes/--force in non-interactive or JSON mode, confirmation MUST fail loudly!
    let prompt_ctx = CommandContext::new(GlobalArgs {
        host: Some(server.uri()),
        config: Some(config_path.clone()),
        json: true,
        no_color: true,
        yes: false,
        ..Default::default()
    });
    assert!(matches!(
        revoke(&prompt_ctx, "sess_not_deleted", false)
            .await
            .unwrap_err(),
        CliError::Config(_)
    ));
    assert!(matches!(
        revoke_all(&prompt_ctx, false).await.unwrap_err(),
        CliError::Config(_)
    ));

    // Path traversal / malformed IDs are rejected before issuing any HTTP request
    for bad_id in [
        "",
        "   ",
        ".",
        "..",
        "../api-keys",
        "sess/1",
        "sess\\1",
        "sess..1",
        "sess\0id",
        "sess\nid",
    ] {
        let err = revoke(&ctx, bad_id, true).await.unwrap_err();
        assert!(
            matches!(err, CliError::Config(_)),
            "expected Config error for {:?}, got {:?}",
            bad_id,
            err
        );
    }

    // Error status codes never leak bearer token
    for (status_code, msg, expect_auth) in [
        (401u16, "Session expired", true),
        (403, "Access denied", false),
        (404, "Session not found", false),
        (500, "Backend failure", false),
    ] {
        let err_server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/users/me/sessions"))
            .respond_with(ResponseTemplate::new(status_code).set_body_json(json!({
                "success": false,
                "error": { "code": "ERR", "message": msg }
            })))
            .mount(&err_server)
            .await;
        Mock::given(method("DELETE"))
            .and(path("/api/users/me/sessions/sess_1"))
            .respond_with(ResponseTemplate::new(status_code).set_body_json(json!({
                "success": false,
                "error": { "code": "ERR", "message": msg }
            })))
            .mount(&err_server)
            .await;
        Mock::given(method("DELETE"))
            .and(path("/api/users/me/sessions"))
            .respond_with(ResponseTemplate::new(status_code).set_body_json(json!({
                "success": false,
                "error": { "code": "ERR", "message": msg }
            })))
            .mount(&err_server)
            .await;

        save_authenticated_config(
            config_path.as_path(),
            &err_server.uri(),
            AuthKind::Jwt,
            secret_token,
        );
        let err_ctx = confirmed_test_context(err_server.uri(), config_path.clone());
        for err in [
            list(&err_ctx).await.unwrap_err(),
            revoke(&err_ctx, "sess_1", true).await.unwrap_err(),
            revoke_all(&err_ctx, true).await.unwrap_err(),
        ] {
            if expect_auth {
                assert!(matches!(err, CliError::Auth(_)));
            } else if status_code == 403 {
                assert!(matches!(err, CliError::Forbidden(_)));
            } else if status_code == 404 {
                assert!(matches!(err, CliError::NotFound(_)));
            } else {
                assert!(matches!(err, CliError::Api(_)));
            }
            assert!(err.to_string().contains(msg));
            assert!(!err.to_string().contains(secret_token));
        }
    }

    cleanup_config(config_path.as_path());
}
