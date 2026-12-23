use super::{login, whoami};
use crate::commands::test_support::{
    cleanup_config, cli_user_fixture, init_test_output, live_backend_api_key,
    live_backend_jwt_token, live_backend_password, live_backend_url, live_backend_username,
    save_authenticated_config, test_context,
};
use crate::config::{AuthKind, Config};
use serde_json::json;
use tempfile::tempdir;
use wiremock::matchers::{body_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[tokio::test]
async fn login_with_password_uses_stub_cli_login_and_persists_session() {
    init_test_output();

    if let Some(base_url) = live_backend_url() {
        let username = live_backend_username().expect("AELION_CLI_TEST_USERNAME is required when AELION_CLI_TEST_BACKEND_URL is set for password-login tests");
        let password = live_backend_password().expect("AELION_CLI_TEST_PASSWORD is required when AELION_CLI_TEST_BACKEND_URL is set for password-login tests");

        let temp_dir = tempdir().unwrap();
        let config_path = temp_dir.path().join("config.json");
        let context = test_context(base_url.clone(), config_path.clone());

        login(&context, Some(username), Some(password), None)
            .await
            .unwrap();

        cleanup_config(config_path.as_path());
        return;
    }

    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/auth/cli/login"))
        .and(body_json(json!({
            "username": "cli",
            "password": "Test123!"
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "success": true,
            "data": {
                "accessToken": "stub-access-token",
                "refreshToken": "stub-refresh-token",
                "user": cli_user_fixture()
            }
        })))
        .mount(&server)
        .await;

    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");
    let context = test_context(server.uri(), config_path.clone());

    login(
        &context,
        Some("cli".to_string()),
        Some("Test123!".to_string()),
        None,
    )
    .await
    .unwrap();

    let saved = Config::load_with_path(Some(config_path.as_path())).unwrap();
    assert_eq!(saved.host, server.uri());
    assert_eq!(saved.auth_kind(), AuthKind::Jwt);
    assert_eq!(saved.token.as_deref(), Some("stub-access-token"));
    assert_eq!(saved.refresh_token.as_deref(), Some("stub-refresh-token"));
    assert_eq!(saved.user_id.as_deref(), Some("user_cli"));
    assert_eq!(saved.username.as_deref(), Some("cli"));

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn login_with_api_key_uses_stub_auth_me_and_persists_identity() {
    init_test_output();

    if let Some(base_url) = live_backend_url() {
        let api_key = live_backend_api_key().expect("AELION_CLI_TEST_API_KEY is required when AELION_CLI_TEST_BACKEND_URL is set for api-key login tests");

        let temp_dir = tempdir().unwrap();
        let config_path = temp_dir.path().join("config.json");
        let context = test_context(base_url.clone(), config_path.clone());

        login(&context, None, None, Some(api_key)).await.unwrap();

        cleanup_config(config_path.as_path());
        return;
    }

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/auth/me"))
        .and(header("x-api-key", "aelion_test_key"))
        .respond_with(ResponseTemplate::new(200).set_body_json(cli_user_fixture()))
        .mount(&server)
        .await;

    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");
    let context = test_context(server.uri(), config_path.clone());

    login(&context, None, None, Some("aelion_test_key".to_string()))
        .await
        .unwrap();

    let saved = Config::load_with_path(Some(config_path.as_path())).unwrap();
    assert_eq!(saved.host, server.uri());
    assert_eq!(saved.auth_kind(), AuthKind::ApiKey);
    assert_eq!(saved.token.as_deref(), Some("aelion_test_key"));
    assert!(saved.refresh_token.is_none());
    assert_eq!(saved.user_id.as_deref(), Some("user_cli"));
    assert_eq!(saved.username.as_deref(), Some("cli"));

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn whoami_uses_saved_bearer_token_against_stub_server() {
    init_test_output();

    if let Some(base_url) = live_backend_url() {
        let jwt = live_backend_jwt_token().expect("AELION_CLI_TEST_JWT is required when AELION_CLI_TEST_BACKEND_URL is set for authenticated command tests");

        let temp_dir = tempdir().unwrap();
        let config_path = temp_dir.path().join("config.json");
        save_authenticated_config(config_path.as_path(), &base_url, AuthKind::Jwt, &jwt);

        let context = test_context(base_url.clone(), config_path.clone());
        whoami(&context).await.unwrap();

        cleanup_config(config_path.as_path());
        return;
    }

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/auth/me"))
        .and(header("authorization", "Bearer stub-access-token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(cli_user_fixture()))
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

    let context = test_context(server.uri(), config_path.clone());
    whoami(&context).await.unwrap();

    cleanup_config(config_path.as_path());
}
