use super::{connections, create, delete, get, health, list, token, update};
use crate::cli::{NodeCreateArgs, NodeUpdateArgs};
use crate::commands::test_support::{
    cleanup_config, confirmed_test_context, dry_run_test_context, init_test_output,
    live_backend_jwt_token, live_backend_url, node_fixture, save_authenticated_config,
    success_envelope, test_context,
};
use crate::config::AuthKind;
use serde_json::json;
use tempfile::tempdir;
use wiremock::matchers::{body_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[tokio::test]
async fn list_fetches_nodes_including_nullable_status_from_go_panel() {
    init_test_output();

    if let Some(base_url) = live_backend_url() {
        let jwt = live_backend_jwt_token().expect("AELION_CLI_TEST_JWT is required when AELION_CLI_TEST_BACKEND_URL is set for authenticated command tests");
        let temp_dir = tempdir().unwrap();
        let config_path = temp_dir.path().join("config.json");
        save_authenticated_config(config_path.as_path(), &base_url, AuthKind::Jwt, &jwt);

        let context = test_context(base_url.clone(), config_path.clone());
        list(&context).await.unwrap();

        cleanup_config(config_path.as_path());
        return;
    }

    let server = MockServer::start().await;
    let mut go_node = node_fixture("node_1");
    go_node["status"] = json!(null);
    go_node["liveStatus"] = json!("online");
    go_node["isDraining"] = json!(false);
    go_node["portRangeStart"] = json!(25565);
    go_node["portRangeEnd"] = json!(25665);

    Mock::given(method("GET"))
        .and(path("/api/nodes"))
        .and(header("authorization", "Bearer stub-access-token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_envelope(json!([go_node]))))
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
        save_authenticated_config(config_path.as_path(), &base_url, AuthKind::Jwt, &jwt);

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
    save_authenticated_config(
        config_path.as_path(),
        &server.uri(),
        AuthKind::Jwt,
        "stub-access-token",
    );

    let context = test_context(server.uri(), config_path.clone());
    get(&context, "node_1").await.unwrap();

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn health_posts_daemon_health_check() {
    init_test_output();

    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/nodes/node_1/daemon-health"))
        .and(header("authorization", "Bearer stub-access-token"))
        .and(body_json(json!({ "deep": true })))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "healthy": true,
                "checks": {
                    "disk": "ok",
                    "java": "ok"
                }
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

    let context = test_context(server.uri(), config_path.clone());
    health(&context, "node_1", true).await.unwrap();

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn node_create_update_token_connections_and_delete_work() {
    init_test_output();

    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/nodes"))
        .and(body_json(json!({
            "name": "eu-west-1",
            "hostname": "10.0.0.20",
            "resources": { "memory": 16384, "disk": 102400 },
            "location": "eu",
            "tags": ["game"]
        })))
        .respond_with(
            ResponseTemplate::new(201).set_body_json(success_envelope(node_fixture("node_2"))),
        )
        .mount(&server)
        .await;

    Mock::given(method("PUT"))
        .and(path("/api/nodes/node_2"))
        .and(body_json(json!({
            "resources": { "memory": 32768, "disk": 204800 },
            "portRangeStart": 25565,
            "portRangeEnd": 25999
        })))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(node_fixture("node_2"))),
        )
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/nodes/node_2/registration-token"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "token": "reg_tok_123",
                "expiresAt": "2026-05-01T13:00:00Z",
                "instructions": "Run aelion-daemon register"
            }))),
        )
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/nodes/connections/status"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "connectedNodeIds": ["node_2"],
                "connections": [{
                    "nodeId": "node_2",
                    "lastHeartbeat": "2026-05-01T12:00:00Z"
                }],
                "totalConnected": 1
            }))),
        )
        .mount(&server)
        .await;

    Mock::given(method("DELETE"))
        .and(path("/api/nodes/node_2"))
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
        AuthKind::Jwt,
        "stub-access-token",
    );

    let create_args = NodeCreateArgs {
        name: "eu-west-1".to_string(),
        hostname: "10.0.0.20".to_string(),
        memory: 16384,
        disk: 102400,
        location: Some("eu".to_string()),
        tags: vec!["game".to_string()],
    };
    let update_args = NodeUpdateArgs {
        id: "node_2".to_string(),
        name: None,
        hostname: None,
        location: None,
        status: None,
        memory: Some(32768),
        disk: Some(204800),
        port_start: Some(25565),
        port_end: Some(25999),
        max_ram: None,
        max_disk: None,
        max_cores: None,
        reserved_ram: None,
        reserved_disk: None,
        reserved_cores: None,
        tags: Vec::new(),
    };

    let dry_ctx = dry_run_test_context(server.uri(), config_path.clone());
    create(&dry_ctx, &create_args).await.unwrap();
    update(&dry_ctx, &update_args).await.unwrap();
    token(&dry_ctx, "node_2").await.unwrap();

    let ctx = confirmed_test_context(server.uri(), config_path.clone());
    create(&ctx, &create_args).await.unwrap();
    update(&ctx, &update_args).await.unwrap();
    token(&ctx, "node_2").await.unwrap();
    connections(&ctx).await.unwrap();
    delete(&ctx, "node_2", true).await.unwrap();

    cleanup_config(config_path.as_path());
}
