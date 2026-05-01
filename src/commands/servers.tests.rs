use super::{delete, get, list, restart, start, stop};
use crate::commands::test_support::{
    cleanup_config, confirmed_test_context, init_test_output, live_backend_jwt_token,
    live_backend_url, save_authenticated_config, server_fixture, success_envelope, test_context,
};
use tempfile::tempdir;
use wiremock::matchers::{header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[tokio::test]
async fn list_fetches_servers_from_stub_server() {
    init_test_output();

    if let Some(base_url) = live_backend_url() {
        let jwt = live_backend_jwt_token().expect("AELION_CLI_TEST_JWT is required when AELION_CLI_TEST_BACKEND_URL is set for authenticated command tests");
        let temp_dir = tempdir().unwrap();
        let config_path = temp_dir.path().join("config.json");
        save_authenticated_config(config_path.as_path(), &base_url, crate::config::AuthKind::Jwt, &jwt);

        let context = test_context(base_url.clone(), config_path.clone());
        list(&context).await.unwrap();

        cleanup_config(config_path.as_path());
        return;
    }

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/servers"))
        .and(header("authorization", "Bearer stub-access-token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(vec![server_fixture("srv_1")]))
        .mount(&server)
        .await;

    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");
    save_authenticated_config(config_path.as_path(), &server.uri(), crate::config::AuthKind::Jwt, "stub-access-token");

    let context = test_context(server.uri(), config_path.clone());
    list(&context).await.unwrap();

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn get_fetches_server_details_from_stub_server() {
    init_test_output();

    if let Some(base_url) = live_backend_url() {
        let jwt = live_backend_jwt_token().expect("AELION_CLI_TEST_JWT is required when AELION_CLI_TEST_BACKEND_URL is set for authenticated command tests");
        let temp_dir = tempdir().unwrap();
        let config_path = temp_dir.path().join("config.json");
        save_authenticated_config(config_path.as_path(), &base_url, crate::config::AuthKind::Jwt, &jwt);

        let context = test_context(base_url.clone(), config_path.clone());
        get(&context, "srv_1").await.unwrap();

        cleanup_config(config_path.as_path());
        return;
    }

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/servers/srv_1"))
        .and(header("authorization", "Bearer stub-access-token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(server_fixture("srv_1")))
        .mount(&server)
        .await;

    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");
    save_authenticated_config(config_path.as_path(), &server.uri(), crate::config::AuthKind::Jwt, "stub-access-token");

    let context = test_context(server.uri(), config_path.clone());
    get(&context, "srv_1").await.unwrap();

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn lifecycle_actions_post_to_stub_server() {
    init_test_output();

    if let Some(base_url) = live_backend_url() {
        let jwt = live_backend_jwt_token().expect("AELION_CLI_TEST_JWT is required when AELION_CLI_TEST_BACKEND_URL is set for authenticated command tests");
        let temp_dir = tempdir().unwrap();
        let config_path = temp_dir.path().join("config.json");
        save_authenticated_config(config_path.as_path(), &base_url, crate::config::AuthKind::Jwt, &jwt);

        let context = test_context(base_url.clone(), config_path.clone());
        start(&context, "srv_1").await.unwrap();
        stop(&context, "srv_1").await.unwrap();
        restart(&context, "srv_1").await.unwrap();

        cleanup_config(config_path.as_path());
        return;
    }

    let server = MockServer::start().await;
    for action in ["start", "stop", "restart"] {
        Mock::given(method("POST"))
            .and(path(format!("/api/servers/srv_1/{action}")))
            .and(header("authorization", "Bearer stub-access-token"))
            .respond_with(ResponseTemplate::new(200).set_body_json(success_envelope(serde_json::json!({ "action": action }))))
            .mount(&server)
            .await;
    }

    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");
    save_authenticated_config(config_path.as_path(), &server.uri(), crate::config::AuthKind::Jwt, "stub-access-token");

    let context = test_context(server.uri(), config_path.clone());
    start(&context, "srv_1").await.unwrap();
    stop(&context, "srv_1").await.unwrap();
    restart(&context, "srv_1").await.unwrap();

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn delete_uses_force_query_when_confirmations_are_skipped() {
    init_test_output();

    if let Some(base_url) = live_backend_url() {
        let jwt = live_backend_jwt_token().expect("AELION_CLI_TEST_JWT is required when AELION_CLI_TEST_BACKEND_URL is set for authenticated command tests");
        let temp_dir = tempdir().unwrap();
        let config_path = temp_dir.path().join("config.json");
        save_authenticated_config(config_path.as_path(), &base_url, crate::config::AuthKind::Jwt, &jwt);

        let context = confirmed_test_context(base_url.clone(), config_path.clone());
        delete(&context, "srv_1", false).await.unwrap();

        cleanup_config(config_path.as_path());
        return;
    }

    let server = MockServer::start().await;
    Mock::given(method("DELETE"))
        .and(path("/api/servers/srv_1"))
        .and(query_param("force", "true"))
        .and(header("authorization", "Bearer stub-access-token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_envelope(serde_json::Value::Null)))
        .mount(&server)
        .await;

    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");
    save_authenticated_config(config_path.as_path(), &server.uri(), crate::config::AuthKind::Jwt, "stub-access-token");

    let context = confirmed_test_context(server.uri(), config_path.clone());
    delete(&context, "srv_1", false).await.unwrap();

    cleanup_config(config_path.as_path());
}
