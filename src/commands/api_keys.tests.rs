use super::{create, list, revoke};
use crate::cli::{CommandContext, GlobalArgs};
use crate::commands::test_support::{
    cleanup_config, confirmed_test_context, dry_run_test_context, init_test_output,
    save_authenticated_config, success_envelope, test_context,
};
use crate::config::AuthKind;
use crate::error::CliError;
use chrono::{DateTime, Utc};
use serde_json::{json, Value};
use std::path::PathBuf;
use tempfile::tempdir;
use wiremock::matchers::{header, method, path};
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

fn api_key_fixture(
    id: &str,
    name: &str,
    permissions: Value,
    last_used: Value,
    expires: Value,
) -> Value {
    json!({
        "id": id,
        "name": name,
        "keyPrefix": "ael_live_",
        "permissions": permissions,
        "expiresAt": expires,
        "lastUsedAt": last_used,
        "createdAt": "2026-05-01T10:00:00Z"
    })
}

#[tokio::test]
async fn list_fetches_api_keys_in_json_and_table_modes_including_empty() {
    init_test_output();
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/api/users/me/api-keys"))
        .and(header("authorization", "Bearer secret-jwt-token"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!([
                api_key_fixture(
                    "key_1234567890",
                    "CI Deploy",
                    json!([
                        "servers.read",
                        "servers.execute",
                        "nodes.read",
                        "logs.read",
                        "backups.read"
                    ]),
                    json!("2026-05-02T12:00:00Z"),
                    json!("2026-06-01T00:00:00Z"),
                ),
                api_key_fixture("key_2", "ReadOnly", json!([]), Value::Null, Value::Null),
            ]))),
        )
        .expect(2)
        .mount(&server)
        .await;

    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");
    save_authenticated_config(
        config_path.as_path(),
        &server.uri(),
        AuthKind::Jwt,
        "secret-jwt-token",
    );

    let json_ctx = test_context(server.uri(), config_path.clone());
    list(&json_ctx).await.unwrap();

    let tbl_ctx = table_context(server.uri(), config_path.clone());
    list(&tbl_ctx).await.unwrap();

    // Empty list in both JSON and table modes
    let empty_server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/users/me/api-keys"))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_envelope(json!([]))))
        .expect(2)
        .mount(&empty_server)
        .await;

    save_authenticated_config(
        config_path.as_path(),
        &empty_server.uri(),
        AuthKind::ApiKey,
        "ael_test_key",
    );
    let empty_json = test_context(empty_server.uri(), config_path.clone());
    list(&empty_json).await.unwrap();
    let empty_tbl = table_context(empty_server.uri(), config_path.clone());
    list(&empty_tbl).await.unwrap();

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn create_posts_default_and_custom_permissions_and_handles_dry_run() {
    init_test_output();
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/api/users/me/api-keys"))
        .and(header("authorization", "Bearer stub-access-token"))
        .respond_with(
            ResponseTemplate::new(201).set_body_json(success_envelope(json!({
                "id": "key_created_1",
                "name": "Deploy Bot",
                "key": "ael_example_generated_value",
                "keyPrefix": "ael_exam",
                "permissions": ["servers.read", "nodes.read"],
                "expiresAt": "2026-06-01T00:00:00Z",
                "lastUsedAt": null,
                "createdAt": "2026-05-01T10:00:00Z"
            }))),
        )
        .expect(3)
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

    // Dry run sends zero HTTP requests
    let dry_ctx = dry_run_test_context(server.uri(), config_path.clone());
    create(&dry_ctx, "Dry Run Key", Some(7), &[]).await.unwrap();

    // JSON mode with default permissions and no expiry
    let json_ctx = test_context(server.uri(), config_path.clone());
    create(&json_ctx, "Default Key", None, &[]).await.unwrap();

    // Table mode (human) with custom permissions and expiry
    let tbl_ctx = table_context(server.uri(), config_path.clone());
    let custom_perms = vec!["servers.read".to_string(), "nodes.read".to_string()];
    create(&tbl_ctx, "Deploy Bot", Some(30), &custom_perms)
        .await
        .unwrap();

    // Quiet mode prints only the generated key
    let quiet_ctx = quiet_table_context(server.uri(), config_path.clone());
    create(&quiet_ctx, "Quiet Bot", None, &custom_perms)
        .await
        .unwrap();

    // Verify exact request payloads sent to the mock server
    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 3);

    let first_body: Value = serde_json::from_slice(&requests[0].body).unwrap();
    assert_eq!(first_body["name"], "Default Key");
    assert_eq!(
        first_body["permissions"],
        json!([
            "servers.read",
            "servers.execute",
            "servers.delete",
            "nodes.read",
            "logs.read"
        ])
    );
    assert!(first_body["expiresAt"].is_null());

    let second_body: Value = serde_json::from_slice(&requests[1].body).unwrap();
    assert_eq!(second_body["name"], "Deploy Bot");
    assert_eq!(
        second_body["permissions"],
        json!(["servers.read", "nodes.read"])
    );
    let expires_str = second_body["expiresAt"].as_str().unwrap();
    let parsed_expiry = DateTime::parse_from_rfc3339(expires_str).unwrap();
    assert!(parsed_expiry.with_timezone(&Utc) > Utc::now());

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn create_validates_name_permissions_and_expiry_bounds() {
    init_test_output();
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/users/me/api-keys"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&server)
        .await;

    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");
    let ctx = test_context(server.uri(), config_path);

    let err = create(&ctx, "   ", None, &[]).await.unwrap_err();
    assert!(matches!(err, CliError::Config(_)));
    assert!(err.to_string().contains("empty"));

    let err = create(&ctx, "Valid", None, &[" ".to_string()])
        .await
        .unwrap_err();
    assert!(matches!(err, CliError::Config(_)));
    assert!(err.to_string().contains("permissions"));

    let err = create(&ctx, "Valid", Some(0), &[]).await.unwrap_err();
    assert!(matches!(err, CliError::Config(_)));
    assert!(err.to_string().contains("at least 1"));

    let err = create(&ctx, "Valid", Some(u32::MAX), &[])
        .await
        .unwrap_err();
    assert!(matches!(err, CliError::Config(_)));
    assert!(err.to_string().contains("out of range"));
}

#[tokio::test]
async fn revoke_deletes_key_encodes_special_chars_and_blocks_path_traversal() {
    init_test_output();
    let server = MockServer::start().await;

    Mock::given(method("DELETE"))
        .and(path("/api/users/me/api-keys/key_1"))
        .and(header("authorization", "Bearer stub-access-token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_envelope(Value::Null)))
        .expect(2)
        .mount(&server)
        .await;

    Mock::given(method("DELETE"))
        .and(path("/api/users/me/api-keys/key%3Fadmin%3D1%23frag"))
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
    revoke(&dry_ctx, "key_1", false).await.unwrap();

    // Without --yes or --force in non-interactive / JSON mode, revoke MUST fail loudly!
    let unconfirmed_ctx = test_context(server.uri(), config_path.clone());
    let confirm_err = revoke(&unconfirmed_ctx, "key_1", false).await.unwrap_err();
    assert!(matches!(confirm_err, CliError::Config(_)));
    assert!(confirm_err.to_string().contains("--yes or --force"));

    let json_ctx = confirmed_test_context(server.uri(), config_path.clone());
    revoke(&json_ctx, "key_1", false).await.unwrap();

    let tbl_ctx = table_context(server.uri(), config_path.clone());
    revoke(&tbl_ctx, "key_1", true).await.unwrap();

    // Query/fragment characters are percent-encoded inside a single path segment
    revoke(&json_ctx, "key?admin=1#frag", false).await.unwrap();

    // Path traversal and malformed IDs are rejected before any HTTP request is issued
    for bad_id in [
        "",
        "   ",
        "..",
        ".",
        "../sessions",
        "key/sub",
        "key\\sub",
        "a..b",
        "key\0id",
        "key\nid",
    ] {
        let err = revoke(&json_ctx, bad_id, true).await.unwrap_err();
        assert!(
            matches!(err, CliError::Config(_)),
            "expected Config error for {:?}, got {:?}",
            bad_id,
            err
        );
    }

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn api_keys_handles_unauthenticated_and_http_errors_without_leaking_tokens() {
    init_test_output();
    let server = MockServer::start().await;
    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");

    // Unauthenticated call returns Auth error before hitting network
    let unauth_ctx = test_context(server.uri(), config_path.clone());
    assert!(matches!(list(&unauth_ctx).await, Err(CliError::Auth(_))));
    assert!(matches!(
        create(&unauth_ctx, "Key", None, &[]).await,
        Err(CliError::Auth(_))
    ));
    assert!(matches!(
        revoke(&unauth_ctx, "key_1", true).await,
        Err(CliError::Auth(_))
    ));

    let secret_token = "super-sensitive-bearer-token-999";
    save_authenticated_config(
        config_path.as_path(),
        &server.uri(),
        AuthKind::Jwt,
        secret_token,
    );
    let ctx = test_context(server.uri(), config_path.clone());

    for (status_code, msg, expect_auth) in [
        (401u16, "Invalid or expired token", true),
        (
            403,
            "Access denied: missing api_keys.write permission",
            false,
        ),
        (404, "API key not found", false),
        (409, "API key with this name already exists", false),
        (500, "Internal server error", false),
    ] {
        let err_server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/users/me/api-keys"))
            .respond_with(ResponseTemplate::new(status_code).set_body_json(json!({
                "success": false,
                "error": { "code": "ERR", "message": msg }
            })))
            .mount(&err_server)
            .await;
        Mock::given(method("POST"))
            .and(path("/api/users/me/api-keys"))
            .respond_with(ResponseTemplate::new(status_code).set_body_json(json!({
                "success": false,
                "error": { "code": "ERR", "message": msg }
            })))
            .mount(&err_server)
            .await;
        Mock::given(method("DELETE"))
            .and(path("/api/users/me/api-keys/key_1"))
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
            create(&err_ctx, "Key", None, &[]).await.unwrap_err(),
            revoke(&err_ctx, "key_1", true).await.unwrap_err(),
        ] {
            if expect_auth {
                assert!(matches!(err, CliError::Auth(_)), "got {:?}", err);
            } else if status_code == 403 {
                assert!(matches!(err, CliError::Forbidden(_)), "got {:?}", err);
            } else if status_code == 404 {
                assert!(matches!(err, CliError::NotFound(_)), "got {:?}", err);
            } else {
                assert!(matches!(err, CliError::Api(_)), "got {:?}", err);
            }
            let rendered = err.to_string();
            assert!(rendered.contains(msg), "unexpected error: {}", rendered);
            assert!(
                !rendered.contains(secret_token),
                "token leaked in error: {}",
                rendered
            );
        }
    }

    let _ = ctx;
    cleanup_config(config_path.as_path());
}
