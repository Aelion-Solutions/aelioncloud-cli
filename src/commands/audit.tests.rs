use super::list;
use crate::cli::AuditListArgs;
use crate::commands::test_support::{
    cleanup_config, init_test_output, save_authenticated_config, success_envelope, test_context,
};
use crate::config::AuthKind;
use serde_json::json;
use tempfile::tempdir;
use wiremock::matchers::{header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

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
