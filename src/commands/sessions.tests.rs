use super::{list, revoke, revoke_all};
use crate::commands::test_support::{
    cleanup_config, confirmed_test_context, init_test_output, live_backend_jwt_token,
    live_backend_url, save_authenticated_config, session_fixture, success_envelope, test_context,
};
use tempfile::tempdir;
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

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
        revoke(&context, "sess_1").await.unwrap();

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
    revoke(&context, "sess_1").await.unwrap();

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
        revoke_all(&context).await.unwrap();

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
    revoke_all(&context).await.unwrap();

    cleanup_config(config_path.as_path());
}
