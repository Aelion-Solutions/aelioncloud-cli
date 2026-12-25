use super::{format_level, server, system};
use crate::cli::{CommandContext, GlobalArgs};
use crate::commands::test_support::{
    cleanup_config, init_test_output, save_authenticated_config, success_envelope, test_context,
};
use crate::config::AuthKind;
use crate::error::CliError;
use serde_json::json;
use std::path::PathBuf;
use tempfile::tempdir;
use wiremock::matchers::{header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn human_context(host: String, config_path: PathBuf) -> CommandContext {
    CommandContext::new(GlobalArgs {
        host: Some(host),
        config: Some(config_path),
        json: false,
        quiet: false,
        no_color: true,
        ..Default::default()
    })
}

fn log_entry(id: &str, level: &str, source: &str, message: &str) -> serde_json::Value {
    json!({
        "id": id,
        "source": source,
        "level": level,
        "message": message,
        "context": null,
        "stackTrace": null,
        "nodeId": "node_1",
        "serverId": "srv_1",
        "userId": null,
        "sessionId": null,
        "timestamp": "2026-05-01T12:00:00Z"
    })
}

#[tokio::test]
async fn server_logs_fetches_snapshot_in_json_and_human_modes_with_all_levels() {
    init_test_output();

    let mock_server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/logs/system"))
        .and(query_param("limit", "50"))
        .and(query_param("serverId", "srv_1"))
        .and(header("authorization", "Bearer stub-access-token"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "logs": [
                    log_entry("l1", "debug", "daemon", "debug message"),
                    log_entry("l2", "info", "server", "server started"),
                    log_entry("l3", "warn", "server", "high tick time"),
                    log_entry("l4", "error", "server", "plugin failed"),
                    log_entry("l5", "fatal", "daemon", "crash detected"),
                    log_entry("l6", "trace", "custom", "custom level")
                ],
                "total": 10,
                "limit": 50,
                "offset": 0,
                "hasMore": true
            }))),
        )
        .expect(3)
        .mount(&mock_server)
        .await;

    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");
    save_authenticated_config(
        config_path.as_path(),
        &mock_server.uri(),
        AuthKind::Jwt,
        "stub-access-token",
    );

    let json_ctx = test_context(mock_server.uri(), config_path.clone());
    server(&json_ctx, "srv_1", 50, false).await.unwrap();
    server(&json_ctx, "srv_1", 50, true).await.unwrap();

    let human_ctx = human_context(mock_server.uri(), config_path.clone());
    server(&human_ctx, "srv_1", 50, true).await.unwrap();

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn server_logs_url_encodes_special_characters_in_server_id() {
    init_test_output();

    let tricky_id = "srv 1&level=debug#frag%20../admin";
    let mock_server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/logs/system"))
        .and(query_param("limit", "25"))
        .and(query_param("serverId", tricky_id))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "logs": [],
                "total": 0,
                "limit": 25,
                "offset": 0,
                "hasMore": false
            }))),
        )
        .expect(1)
        .mount(&mock_server)
        .await;

    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");
    save_authenticated_config(
        config_path.as_path(),
        &mock_server.uri(),
        AuthKind::Jwt,
        "stub-access-token",
    );

    let ctx = human_context(mock_server.uri(), config_path.clone());
    server(&ctx, tricky_id, 25, false).await.unwrap();

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn system_logs_fetches_in_json_and_human_modes_including_empty_and_follow() {
    init_test_output();

    let mock_server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/logs/system"))
        .and(query_param("limit", "100"))
        .and(header("x-api-key", "aelion_test_key"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "logs": [log_entry("s1", "info", "panel", "panel ready")],
                "total": 2,
                "limit": 100,
                "offset": 0,
                "hasMore": true
            }))),
        )
        .expect(2)
        .mount(&mock_server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/logs/system"))
        .and(query_param("limit", "10"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "logs": [],
                "total": 0,
                "limit": 10,
                "offset": 0,
                "hasMore": false
            }))),
        )
        .expect(1)
        .mount(&mock_server)
        .await;

    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");
    save_authenticated_config(
        config_path.as_path(),
        &mock_server.uri(),
        AuthKind::ApiKey,
        "aelion_test_key",
    );

    let json_ctx = test_context(mock_server.uri(), config_path.clone());
    system(&json_ctx, 100, false).await.unwrap();

    let human_ctx = human_context(mock_server.uri(), config_path.clone());
    system(&human_ctx, 100, true).await.unwrap();
    system(&human_ctx, 10, false).await.unwrap();

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn logs_reject_invalid_inputs_and_missing_auth_before_http() {
    init_test_output();

    let mock_server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&mock_server)
        .await;

    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");
    let unauth_ctx = test_context(mock_server.uri(), config_path.clone());

    assert!(matches!(
        server(&unauth_ctx, "", 10, false).await.unwrap_err(),
        CliError::Config(_)
    ));
    assert!(matches!(
        server(&unauth_ctx, "   ", 10, false).await.unwrap_err(),
        CliError::Config(_)
    ));
    assert!(matches!(
        server(&unauth_ctx, "srv\n1", 10, false).await.unwrap_err(),
        CliError::Config(_)
    ));
    assert!(matches!(
        server(&unauth_ctx, "srv_1", 0, false).await.unwrap_err(),
        CliError::Config(_)
    ));
    assert!(matches!(
        system(&unauth_ctx, 0, false).await.unwrap_err(),
        CliError::Config(_)
    ));
    assert!(matches!(
        server(&unauth_ctx, "srv_1", 10, false).await.unwrap_err(),
        CliError::Auth(_)
    ));
    assert!(matches!(
        system(&unauth_ctx, 10, false).await.unwrap_err(),
        CliError::Auth(_)
    ));
}

#[tokio::test]
async fn logs_propagate_http_error_statuses_and_empty_body() {
    init_test_output();

    let cases = [
        (
            401u16,
            json!({"success": false, "error": {"code": "UNAUTHORIZED", "message": "Token expired"}}),
            true,
        ),
        (
            403u16,
            json!({"success": false, "error": {"code": "FORBIDDEN", "message": "Missing logs.read permission"}}),
            false,
        ),
        (
            404u16,
            json!({"success": false, "error": {"code": "NOT_FOUND", "message": "Server not found"}}),
            false,
        ),
        (
            500u16,
            json!({"success": false, "error": {"code": "INTERNAL", "message": "Database error"}}),
            false,
        ),
    ];

    for (status_code, body, expect_auth_err) in cases {
        let mock_server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/logs/system"))
            .respond_with(ResponseTemplate::new(status_code).set_body_json(body))
            .mount(&mock_server)
            .await;

        let temp_dir = tempdir().unwrap();
        let config_path = temp_dir.path().join("config.json");
        save_authenticated_config(
            config_path.as_path(),
            &mock_server.uri(),
            AuthKind::Jwt,
            "stub-access-token",
        );

        let ctx = human_context(mock_server.uri(), config_path.clone());
        let err = server(&ctx, "srv_1", 10, false).await.unwrap_err();
        if expect_auth_err {
            assert!(
                matches!(err, CliError::Auth(_)),
                "expected Auth error for {status_code}, got {err:?}"
            );
        } else if status_code == 403 {
            assert!(
                matches!(err, CliError::Forbidden(_)),
                "expected Forbidden error for 403, got {err:?}"
            );
        } else if status_code == 404 {
            assert!(
                matches!(err, CliError::NotFound(_)),
                "expected NotFound error for 404, got {err:?}"
            );
        } else {
            assert!(
                matches!(err, CliError::Api(_)),
                "expected Api error for {status_code}, got {err:?}"
            );
        }

        let sys_err = system(&ctx, 10, false).await.unwrap_err();
        assert_eq!(matches!(sys_err, CliError::Auth(_)), expect_auth_err);

        cleanup_config(config_path.as_path());
    }

    // Empty 200 body fails cleanly as CliError::Api
    let mock_server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/logs/system"))
        .respond_with(ResponseTemplate::new(200).set_body_string(""))
        .mount(&mock_server)
        .await;

    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");
    save_authenticated_config(
        config_path.as_path(),
        &mock_server.uri(),
        AuthKind::Jwt,
        "stub-access-token",
    );
    let ctx = test_context(mock_server.uri(), config_path.clone());
    assert!(matches!(
        system(&ctx, 10, false).await.unwrap_err(),
        CliError::Api(_)
    ));
    cleanup_config(config_path.as_path());
}

#[test]
fn format_level_handles_known_and_custom_levels() {
    init_test_output();

    assert!(format_level("DEBUG").contains("DEBUG"));
    assert!(format_level("info").contains("INFO"));
    assert!(format_level("Warn").contains("WARN"));
    assert!(format_level("error").contains("ERROR"));
    assert!(format_level("fatal").contains("FATAL"));
    assert_eq!(format_level("notice"), "NOTICE");
}
