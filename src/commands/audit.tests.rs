use super::list;
use crate::cli::{AuditListArgs, CommandContext, GlobalArgs};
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

fn table_context(host: String, config_path: PathBuf) -> CommandContext {
    CommandContext::new(GlobalArgs {
        host: Some(host),
        config: Some(config_path),
        json: false,
        quiet: true,
        no_color: true,
        ..Default::default()
    })
}

#[tokio::test]
async fn audit_list_passes_filters_and_decodes_paginated_logs() {
    init_test_output();

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/logs/audit"))
        .and(query_param("limit", "25"))
        .and(query_param("offset", "0"))
        .and(query_param("action", "create"))
        .and(query_param("resource", "servers"))
        .and(header("authorization", "Bearer stub-access-token"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "logs": [{
                    "id": "aud_1",
                    "userId": "user_1",
                    "username": "admin",
                    "action": "create",
                    "resource": "servers",
                    "resourceId": "srv_1",
                    "details": { "serverName": "Lobby" },
                    "ipAddress": "127.0.0.1",
                    "createdAt": "2026-05-01T12:00:00Z",
                    "timestamp": "2026-05-01T12:00:00Z"
                }],
                "total": 1,
                "limit": 25,
                "offset": 0,
                "hasMore": false
            }))),
        )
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

    let ctx = test_context(server.uri(), config_path.clone());
    let args = AuditListArgs {
        limit: 25,
        offset: 0,
        actions: vec!["create".to_string()],
        resource: Some("servers".to_string()),
        resource_id: None,
        user_id: None,
        search: None,
    };
    list(&ctx, &args).await.unwrap();

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn audit_list_table_mode_all_filters_pagination_and_empty_list_work() {
    init_test_output();
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/api/logs/audit"))
        .and(query_param("limit", "10"))
        .and(query_param("offset", "20"))
        .and(query_param("action", "create"))
        .and(query_param("action", "delete"))
        .and(query_param("resource", "servers"))
        .and(query_param("resourceId", "srv_1"))
        .and(query_param("userId", "user_42"))
        .and(query_param("search", "lobby restart"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "logs": [
                    {
                        "id": "aud_1",
                        "userId": "user_42",
                        "username": "operator",
                        "action": "create",
                        "resource": "servers",
                        "resourceId": "srv_very_long_resource_identifier",
                        "ipAddress": "203.0.113.10",
                        "createdAt": "2026-05-01T12:00:00Z",
                        "timestamp": "2026-05-01T12:00:00Z"
                    },
                    {
                        "id": "aud_2",
                        "userId": null,
                        "username": null,
                        "action": "delete",
                        "resource": "servers",
                        "resourceId": null,
                        "ipAddress": null,
                        "createdAt": "2026-05-01T12:05:00Z",
                        "timestamp": ""
                    }
                ],
                "total": 45,
                "limit": 10,
                "offset": 20,
                "hasMore": true
            }))),
        )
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

    let tbl_ctx = table_context(server.uri(), config_path.clone());
    let full_args = AuditListArgs {
        limit: 10,
        offset: 20,
        actions: vec!["create".to_string(), "delete".to_string()],
        resource: Some("servers".to_string()),
        resource_id: Some("srv_1".to_string()),
        user_id: Some("user_42".to_string()),
        search: Some("lobby restart".to_string()),
    };
    list(&tbl_ctx, &full_args).await.unwrap();

    // Empty audit log list in JSON and table modes
    let empty_server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/logs/audit"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "logs": [],
                "total": 0,
                "limit": 50,
                "offset": 0,
                "hasMore": false
            }))),
        )
        .expect(2)
        .mount(&empty_server)
        .await;
    save_authenticated_config(
        config_path.as_path(),
        &empty_server.uri(),
        AuthKind::Jwt,
        "stub-access-token",
    );
    let default_args = AuditListArgs {
        limit: 50,
        offset: 0,
        actions: vec![],
        resource: None,
        resource_id: None,
        user_id: None,
        search: None,
    };
    list(
        &table_context(empty_server.uri(), config_path.clone()),
        &default_args,
    )
    .await
    .unwrap();
    list(
        &test_context(empty_server.uri(), config_path.clone()),
        &default_args,
    )
    .await
    .unwrap();

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn audit_list_validates_limit_and_handles_errors() {
    init_test_output();
    let server = MockServer::start().await;
    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");

    let unauth_ctx = test_context(server.uri(), config_path.clone());
    let zero_limit = AuditListArgs {
        limit: 0,
        offset: 0,
        actions: vec![],
        resource: None,
        resource_id: None,
        user_id: None,
        search: None,
    };
    assert!(matches!(
        list(&unauth_ctx, &zero_limit).await,
        Err(CliError::Config(_))
    ));

    let valid_args = AuditListArgs {
        limit: 10,
        ..zero_limit
    };
    assert!(matches!(
        list(&unauth_ctx, &valid_args).await,
        Err(CliError::Auth(_))
    ));

    Mock::given(method("GET"))
        .and(path("/api/logs/audit"))
        .respond_with(ResponseTemplate::new(403).set_body_json(json!({
            "success": false,
            "error": { "code": "FORBIDDEN", "message": "Permission denied for audit.read" }
        })))
        .mount(&server)
        .await;
    save_authenticated_config(
        config_path.as_path(),
        &server.uri(),
        AuthKind::Jwt,
        "audit-secret-token",
    );
    let ctx = test_context(server.uri(), config_path.clone());
    let err = list(&ctx, &valid_args).await.unwrap_err();
    assert!(err.to_string().contains("audit.read"));
    assert!(!err.to_string().contains("audit-secret-token"));

    cleanup_config(config_path.as_path());
}
