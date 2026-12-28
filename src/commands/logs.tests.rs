use super::{
    follow_logs_with_writer, format_level, server, server_paginated, system, system_paginated,
    SeenLogIds, SUBSCRIBE_LOGS_PROCEDURE,
};
use crate::api::{encode_connect_frame, ApiClient, CONNECT_FLAG_END_STREAM};
use crate::cli::{CommandContext, GlobalArgs};
use crate::commands::test_support::{
    cleanup_config, init_test_output, save_authenticated_config, success_envelope, test_context,
};
use crate::config::AuthKind;
use crate::error::CliError;
use crate::types::{SubscribeLogsFilter, SubscribeLogsRequest, SystemLogEntry};
use serde_json::{json, Value};
use std::path::PathBuf;
use tempfile::tempdir;
use wiremock::matchers::{body_bytes, header, method, path, query_param};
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

fn log_entry(id: &str, level: &str, source: &str, message: &str) -> Value {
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

fn frame_msg(value: &Value) -> Vec<u8> {
    encode_connect_frame(value).unwrap()
}

fn frame_end(value: &Value) -> Vec<u8> {
    let payload = serde_json::to_vec(value).unwrap();
    let mut out = Vec::with_capacity(5 + payload.len());
    out.push(CONNECT_FLAG_END_STREAM);
    out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    out.extend_from_slice(&payload);
    out
}

#[tokio::test]
async fn server_logs_fetches_snapshot_with_pagination_in_json_and_human_modes() {
    init_test_output();

    let mock_server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/logs/system"))
        .and(query_param("limit", "50"))
        .and(query_param("offset", "10"))
        .and(query_param("serverId", "srv_1"))
        .and(header("authorization", "Bearer stub-access-token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "success": true,
            "data": {
                "logs": [
                    log_entry("l1", "debug", "daemon", "debug message"),
                    log_entry("l2", "info", "server", "server started"),
                    log_entry("l3", "warn", "server", "high tick time"),
                    log_entry("l4", "error", "server", "plugin failed"),
                    log_entry("l5", "fatal", "daemon", "crash detected"),
                    log_entry("l6", "trace", "custom", "custom level")
                ],
                "total": 100,
                "limit": 50,
                "offset": 10,
                "hasMore": true
            },
            "pagination": {
                "total": 100,
                "limit": 50,
                "offset": 10,
                "hasMore": true
            }
        })))
        .expect(2)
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
    server_paginated(&json_ctx, "srv_1", 50, Some(10), false)
        .await
        .unwrap();

    let human_ctx = human_context(mock_server.uri(), config_path.clone());
    server_paginated(&human_ctx, "srv_1", 50, Some(10), false)
        .await
        .unwrap();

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
async fn logs_follow_streams_live_connect_rpc_entries_and_deduplicates_snapshot() {
    init_test_output();

    let mock_server = MockServer::start().await;

    let mut stream_body = Vec::new();
    // Duplicate of initial snapshot entry l1 should be skipped
    stream_body.extend_from_slice(&frame_msg(&json!({
        "id": "l1",
        "source": "LOG_SOURCE_SERVER",
        "level": "LOG_LEVEL_INFO",
        "message": "server started",
        "serverId": "srv_1",
        "timestamp": "2026-05-01T12:00:00Z"
    })));
    // New live entry l2 should be emitted
    stream_body.extend_from_slice(&frame_msg(&json!({
        "id": "l2",
        "source": "LOG_SOURCE_DAEMON",
        "level": "LOG_LEVEL_WARN",
        "message": "tick spike detected",
        "serverId": "srv_1",
        "timestamp": "2026-05-01T12:00:05Z"
    })));
    stream_body.extend_from_slice(&frame_end(&json!({})));

    let expected_server_req = frame_msg(&json!({"filter": {"serverId": "srv_1"}}));
    Mock::given(method("POST"))
        .and(path(SUBSCRIBE_LOGS_PROCEDURE))
        .and(header("content-type", "application/connect+json"))
        .and(header("x-api-key", "aelion_test_key"))
        .and(body_bytes(expected_server_req))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(stream_body.clone()))
        .expect(2)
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

    let initial = vec![SystemLogEntry {
        id: "l1".to_string(),
        source: "server".to_string(),
        level: "info".to_string(),
        message: "server started".to_string(),
        context: None,
        stack_trace: None,
        node_id: Some("node_1".to_string()),
        server_id: Some("srv_1".to_string()),
        user_id: None,
        session_id: None,
        timestamp: "2026-05-01T12:00:00Z".to_string(),
    }];
    let req = SubscribeLogsRequest {
        filter: Some(SubscribeLogsFilter {
            server_id: Some("srv_1".to_string()),
        }),
    };

    // JSON NDJSON streaming mode
    let json_ctx = test_context(mock_server.uri(), config_path.clone());
    let client = ApiClient::new(json_ctx.require_auth().unwrap());
    let mut json_buf = Vec::new();
    follow_logs_with_writer(
        &json_ctx,
        &client,
        "Server Logs (srv_1)",
        initial,
        &req,
        &mut json_buf,
    )
    .await
    .unwrap();
    let ndjson: Vec<Value> = String::from_utf8(json_buf)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(ndjson.len(), 2);
    assert_eq!(ndjson[0]["id"], "l1");
    assert_eq!(ndjson[1]["id"], "l2");
    assert_eq!(ndjson[1]["level"], "warn");
    assert_eq!(ndjson[1]["source"], "daemon");

    // Human mode
    let human_ctx = human_context(mock_server.uri(), config_path.clone());
    let mut human_buf = Vec::new();
    follow_logs_with_writer(
        &human_ctx,
        &client,
        "Server Logs (srv_1)",
        vec![],
        &req,
        &mut human_buf,
    )
    .await
    .unwrap();
    let human_str = String::from_utf8(human_buf).unwrap();
    assert!(human_str.contains("server started"));
    assert!(human_str.contains("tick spike detected"));

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn system_and_server_logs_follow_end_to_end_via_public_handlers() {
    init_test_output();

    let mock_server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/logs/system"))
        .and(query_param("limit", "20"))
        .and(header("x-api-key", "aelion_test_key"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "logs": [log_entry("s1", "info", "panel", "panel ready")],
                "total": 1,
                "limit": 20,
                "offset": 0,
                "hasMore": false
            }))),
        )
        .expect(2)
        .mount(&mock_server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/logs/system"))
        .and(query_param("limit", "10"))
        .and(query_param("offset", "5"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "logs": [],
                "total": 0,
                "limit": 10,
                "offset": 5,
                "hasMore": false
            }))),
        )
        .expect(1)
        .mount(&mock_server)
        .await;

    let mut live_body = Vec::new();
    live_body.extend_from_slice(&frame_msg(&json!({
        "id": "s2",
        "source": "LOG_SOURCE_RPC",
        "level": "LOG_LEVEL_INFO",
        "message": "rpc stream connected",
        "timestamp": "2026-05-01T12:00:02Z"
    })));
    live_body.extend_from_slice(&frame_end(&json!({})));

    Mock::given(method("POST"))
        .and(path(SUBSCRIBE_LOGS_PROCEDURE))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(live_body))
        .expect(2)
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
    system(&json_ctx, 20, true).await.unwrap();
    server(&json_ctx, "srv_1", 20, true).await.unwrap();

    let human_ctx = human_context(mock_server.uri(), config_path.clone());
    system_paginated(&human_ctx, 10, Some(5), false)
        .await
        .unwrap();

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
fn format_level_and_seen_log_ids_eviction_work() {
    init_test_output();

    assert!(format_level("DEBUG").contains("DEBUG"));
    assert!(format_level("info").contains("INFO"));
    assert!(format_level("Warn").contains("WARN"));
    assert!(format_level("error").contains("ERROR"));
    assert!(format_level("fatal").contains("FATAL"));
    assert_eq!(format_level("notice"), "NOTICE");

    let mut seen = SeenLogIds::new(2);
    assert!(seen.insert("a".to_string()));
    assert!(!seen.insert("a".to_string()));
    assert!(seen.insert("b".to_string()));
    assert!(seen.insert("c".to_string()));
    // "a" was evicted
    assert!(seen.insert("a".to_string()));

    let dirty_log = SystemLogEntry {
        id: "l_osc".to_string(),
        source: "server\x1b]0;evil\x07".to_string(),
        level: "info".to_string(),
        message: "player joined \x1b]52;c;cHduZWQ=\x07\x1b[31mok\x1b[0m".to_string(),
        context: None,
        stack_trace: None,
        node_id: None,
        server_id: None,
        user_id: None,
        session_id: None,
        timestamp: "2026-05-01T12:00:00Z".to_string(),
    };
    let rendered = super::format_human_log_line(&dirty_log);
    assert!(!rendered.contains("cHduZWQ="));
    assert!(!rendered.contains("evil"));
    assert!(rendered.contains("player joined ok"));
}
