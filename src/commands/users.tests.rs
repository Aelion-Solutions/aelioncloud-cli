use super::{get, list};
use crate::cli::{CommandContext, GlobalArgs};
use crate::commands::test_support::{
    cleanup_config, cli_user_fixture, init_test_output, live_backend_jwt_token, live_backend_url,
    save_authenticated_config, success_envelope, test_context,
};
use crate::config::AuthKind;
use crate::error::CliError;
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
        quiet: true,
        no_color: true,
        ..Default::default()
    })
}

fn minimal_user(
    id: &str,
    username: &str,
    first_name: Option<&str>,
    last_name: Option<&str>,
    role: Option<&str>,
    is_active: bool,
    two_factor: bool,
) -> Value {
    json!({
        "id": id,
        "username": username,
        "email": null,
        "firstName": first_name,
        "lastName": last_name,
        "avatarUrl": null,
        "role": role,
        "roleDetails": null,
        "permissions": [],
        "createdAt": null,
        "updatedAt": null,
        "lastLogin": null,
        "isActive": is_active,
        "twoFactorEnabled": two_factor
    })
}

#[tokio::test]
async fn list_fetches_users_from_stub_server() {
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
        .and(path("/api/users"))
        .and(header("authorization", "Bearer stub-access-token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(vec![cli_user_fixture()]))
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
async fn get_fetches_user_details_from_stub_server() {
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
        get(&context, "user_cli").await.unwrap();

        cleanup_config(config_path.as_path());
        return;
    }

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/users/user_cli"))
        .and(header("authorization", "Bearer stub-access-token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(cli_user_fixture()))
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
    get(&context, "user_cli").await.unwrap();

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn users_table_rendering_covers_all_optional_fields_and_empty_list() {
    init_test_output();
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/api/users"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!([
                cli_user_fixture(),
                minimal_user(
                    "user_disabled_12345",
                    "disabled",
                    None,
                    None,
                    Some("operator"),
                    false,
                    false
                ),
                minimal_user(
                    "user_norole",
                    "norole",
                    Some("OnlyFirst"),
                    None,
                    None,
                    true,
                    true
                ),
            ]))),
        )
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/users/user_full"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(cli_user_fixture())),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/users/user_first"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(minimal_user(
                "user_first",
                "firstonly",
                Some("Alice"),
                None,
                Some("admin"),
                true,
                true,
            ))),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/users/user_last"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(minimal_user(
                "user_last",
                "lastonly",
                None,
                Some("Smith"),
                None,
                false,
                false,
            ))),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/users/user_none"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(minimal_user(
                "user_none",
                "noname",
                None,
                None,
                None,
                false,
                false,
            ))),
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

    list(&tbl_ctx).await.unwrap();
    get(&tbl_ctx, "user_full").await.unwrap();
    get(&tbl_ctx, "user_first").await.unwrap();
    get(&tbl_ctx, "user_last").await.unwrap();
    get(&tbl_ctx, "user_none").await.unwrap();

    // Empty list in JSON and table modes
    let empty_server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/users"))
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
    list(&table_context(empty_server.uri(), config_path.clone()))
        .await
        .unwrap();
    list(&test_context(empty_server.uri(), config_path.clone()))
        .await
        .unwrap();

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn users_get_blocks_path_traversal_encodes_id_and_handles_errors() {
    init_test_output();
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/api/users/user%3Fadmin%3D1"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(cli_user_fixture())),
        )
        .expect(1)
        .mount(&server)
        .await;

    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");

    // Unauthenticated error
    let unauth_ctx = test_context(server.uri(), config_path.clone());
    assert!(matches!(list(&unauth_ctx).await, Err(CliError::Auth(_))));
    assert!(matches!(
        get(&unauth_ctx, "user_1").await,
        Err(CliError::Auth(_))
    ));

    let secret_token = "users-secret-bearer-token";
    save_authenticated_config(
        config_path.as_path(),
        &server.uri(),
        AuthKind::Jwt,
        secret_token,
    );
    let ctx = test_context(server.uri(), config_path.clone());

    // Query characters encoded into single path segment
    get(&ctx, "user?admin=1").await.unwrap();

    // Path traversal / invalid IDs rejected before network call
    for bad_id in [
        "",
        "  ",
        ".",
        "..",
        "../settings",
        "me/api-keys",
        "a\\b",
        "u..1",
        "u\0id",
        "u\rid",
    ] {
        let err = get(&ctx, bad_id).await.unwrap_err();
        assert!(
            matches!(err, CliError::Config(_)),
            "expected Config error for {:?}, got {:?}",
            bad_id,
            err
        );
    }

    for (status_code, msg, expect_auth) in [
        (401u16, "Unauthorized", true),
        (403, "Permission denied for users.read", false),
        (404, "User not found", false),
        (500, "Internal error", false),
    ] {
        let err_server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/users"))
            .respond_with(ResponseTemplate::new(status_code).set_body_json(json!({
                "success": false,
                "error": { "code": "ERR", "message": msg }
            })))
            .mount(&err_server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/users/user_1"))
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
        let err_ctx = test_context(err_server.uri(), config_path.clone());
        for err in [
            list(&err_ctx).await.unwrap_err(),
            get(&err_ctx, "user_1").await.unwrap_err(),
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

#[tokio::test]
async fn users_list_paginated_forwards_query_params() {
    init_test_output();
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/users"))
        .and(wiremock::matchers::query_param("limit", "2"))
        .and(wiremock::matchers::query_param("offset", "2"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "success": true,
            "data": [cli_user_fixture()],
            "pagination": { "total": 5, "limit": 2, "offset": 2, "hasMore": true }
        })))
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
    let ctx = table_context(server.uri(), config_path.clone());
    super::list_paginated(
        &ctx,
        &crate::cli::PaginationArgs {
            limit: Some(2),
            offset: Some(2),
        },
    )
    .await
    .unwrap();
    cleanup_config(config_path.as_path());
}
