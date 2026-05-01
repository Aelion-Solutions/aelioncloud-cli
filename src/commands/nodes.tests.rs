use super::{get, health, list};
use crate::commands::test_support::{
    cleanup_config, init_test_output, live_backend_jwt_token, live_backend_url, node_fixture,
    save_authenticated_config, test_context,
};
use tempfile::tempdir;
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[tokio::test]
async fn list_fetches_nodes_from_stub_server() {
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
        .and(path("/api/nodes"))
        .and(header("authorization", "Bearer stub-access-token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(vec![node_fixture("node_1")]))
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
async fn get_fetches_node_details_from_stub_server() {
    init_test_output();

    if let Some(base_url) = live_backend_url() {
        let jwt = live_backend_jwt_token().expect("AELION_CLI_TEST_JWT is required when AELION_CLI_TEST_BACKEND_URL is set for authenticated command tests");
        let temp_dir = tempdir().unwrap();
        let config_path = temp_dir.path().join("config.json");
        save_authenticated_config(config_path.as_path(), &base_url, crate::config::AuthKind::Jwt, &jwt);

        let context = test_context(base_url.clone(), config_path.clone());
        get(&context, "node_1").await.unwrap();

        cleanup_config(config_path.as_path());
        return;
    }

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/nodes/node_1"))
        .and(header("authorization", "Bearer stub-access-token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(node_fixture("node_1")))
        .mount(&server)
        .await;

    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");
    save_authenticated_config(config_path.as_path(), &server.uri(), crate::config::AuthKind::Jwt, "stub-access-token");

    let context = test_context(server.uri(), config_path.clone());
    get(&context, "node_1").await.unwrap();

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn health_fetches_node_health_from_stub_server() {
    init_test_output();

    if let Some(base_url) = live_backend_url() {
        let jwt = live_backend_jwt_token().expect("AELION_CLI_TEST_JWT is required when AELION_CLI_TEST_BACKEND_URL is set for authenticated command tests");
        let temp_dir = tempdir().unwrap();
        let config_path = temp_dir.path().join("config.json");
        save_authenticated_config(config_path.as_path(), &base_url, crate::config::AuthKind::Jwt, &jwt);

        let context = test_context(base_url.clone(), config_path.clone());
        health(&context, "node_1").await.unwrap();

        cleanup_config(config_path.as_path());
        return;
    }

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/nodes/node_1"))
        .and(header("authorization", "Bearer stub-access-token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(node_fixture("node_1")))
        .mount(&server)
        .await;

    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");
    save_authenticated_config(config_path.as_path(), &server.uri(), crate::config::AuthKind::Jwt, "stub-access-token");

    let context = test_context(server.uri(), config_path.clone());
    health(&context, "node_1").await.unwrap();

    cleanup_config(config_path.as_path());
}
