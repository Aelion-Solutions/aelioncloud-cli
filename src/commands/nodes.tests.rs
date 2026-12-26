use super::{connections, create, delete, format_mb_resource, get, health, list, token, update};
use crate::cli::{CommandContext, GlobalArgs, NodeCreateArgs, NodeUpdateArgs};
use crate::commands::test_support::{
    cleanup_config, confirmed_test_context, dry_run_test_context, init_test_output,
    live_backend_jwt_token, live_backend_url, node_fixture, save_authenticated_config,
    success_envelope, test_context,
};
use crate::config::AuthKind;
use crate::error::CliError;
use serde_json::json;
use std::path::PathBuf;
use tempfile::tempdir;
use wiremock::matchers::{body_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn human_context(host: String, config_path: PathBuf) -> CommandContext {
    CommandContext::new(GlobalArgs {
        host: Some(host),
        config: Some(config_path),
        json: false,
        quiet: false,
        no_color: true,
        yes: true,
        ..Default::default()
    })
}

fn empty_update_args(id: &str) -> NodeUpdateArgs {
    NodeUpdateArgs {
        id: id.to_string(),
        name: None,
        hostname: None,
        location: None,
        status: None,
        memory: None,
        disk: None,
        port_start: None,
        port_end: None,
        max_ram: None,
        max_disk: None,
        max_cores: None,
        reserved_ram: None,
        reserved_disk: None,
        reserved_cores: None,
        tags: Vec::new(),
    }
}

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
            "hostname": "203.0.113.20",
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
        hostname: "203.0.113.20".to_string(),
        memory: 16384,
        disk: 102400,
        location: Some("eu".to_string()),
        tags: vec!["game".to_string()],
    };
    let mut update_args = empty_update_args("node_2");
    update_args.memory = Some(32768);
    update_args.disk = Some(204800);
    update_args.port_start = Some(25565);
    update_args.port_end = Some(25999);

    let dry_ctx = dry_run_test_context(server.uri(), config_path.clone());
    create(&dry_ctx, &create_args).await.unwrap();
    update(&dry_ctx, &update_args).await.unwrap();
    token(&dry_ctx, "node_2").await.unwrap();
    delete(&dry_ctx, "node_2", false).await.unwrap();

    let ctx = confirmed_test_context(server.uri(), config_path.clone());
    create(&ctx, &create_args).await.unwrap();
    update(&ctx, &update_args).await.unwrap();
    token(&ctx, "node_2").await.unwrap();
    connections(&ctx).await.unwrap();
    delete(&ctx, "node_2", true).await.unwrap();

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn nodes_human_rendering_covers_all_fields_empty_states_and_full_update() {
    init_test_output();

    let server = MockServer::start().await;

    let mut draining_node = node_fixture("node_drain");
    draining_node["portRangeStart"] = json!(25565);
    draining_node["portRangeEnd"] = json!(25665);
    draining_node["isDraining"] = json!(true);
    draining_node["isConnected"] = json!(false);

    let mut minimal_node = node_fixture("node_min");
    minimal_node["hostname"] = json!(null);
    minimal_node["location"] = json!(null);
    minimal_node["resources"] = json!(null);
    minimal_node["isConnected"] = json!(null);
    minimal_node["lastHeartbeat"] = json!(null);

    Mock::given(method("GET"))
        .and(path("/api/nodes"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!([
                draining_node.clone(),
                minimal_node.clone()
            ]))),
        )
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/nodes/node_drain"))
        .respond_with(ResponseTemplate::new(200).set_body_json(draining_node))
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/nodes/node_min"))
        .respond_with(ResponseTemplate::new(200).set_body_json(minimal_node))
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/nodes"))
        .respond_with(
            ResponseTemplate::new(201).set_body_json(success_envelope(node_fixture("node_3"))),
        )
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("PUT"))
        .and(path("/api/nodes/node_3"))
        .and(body_json(json!({
            "name": "node-three",
            "hostname": "node3.example.com",
            "location": "us-east",
            "status": "maintenance",
            "resources": { "memory": 16384, "disk": 102400 },
            "portRangeStart": 25565,
            "portRangeEnd": 26000,
            "maxAllocatableRam": 14336,
            "maxAllocatableDisk": 90000,
            "maxAllocatableCores": 8.0,
            "reservedRam": 1024,
            "reservedDisk": 4096,
            "reservedCores": 1.0,
            "tags": ["lobby", "eu"]
        })))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(node_fixture("node_3"))),
        )
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/nodes/node_3/registration-token"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "token": "reg_tok_human",
                "expiresAt": "2026-05-01T14:00:00Z",
                "instructions": "Run daemon register"
            }))),
        )
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/nodes/node_3/daemon-health"))
        .and(body_json(json!({ "deep": false })))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "healthy": false,
                "checks": { "disk": "full" }
            }))),
        )
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/nodes/connections/status"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "connectedNodeIds": ["node_3"],
                "connections": [{
                    "nodeId": "node_3",
                    "lastHeartbeat": "2026-05-01T12:00:00Z"
                }],
                "totalConnected": 1
            }))),
        )
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("DELETE"))
        .and(path("/api/nodes/node_3"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(serde_json::Value::Null)),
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

    let human_ctx = human_context(server.uri(), config_path.clone());
    list(&human_ctx).await.unwrap();
    get(&human_ctx, "node_drain").await.unwrap();
    get(&human_ctx, "node_min").await.unwrap();

    create(
        &human_ctx,
        &NodeCreateArgs {
            name: "node-three".to_string(),
            hostname: "node3.example.com".to_string(),
            memory: 16384,
            disk: 102400,
            location: Some("us-east".to_string()),
            tags: vec!["lobby".to_string()],
        },
    )
    .await
    .unwrap();

    update(
        &human_ctx,
        &NodeUpdateArgs {
            id: "node_3".to_string(),
            name: Some("node-three".to_string()),
            hostname: Some("node3.example.com".to_string()),
            location: Some("us-east".to_string()),
            status: Some("maintenance".to_string()),
            memory: Some(16384),
            disk: Some(102400),
            port_start: Some(25565),
            port_end: Some(26000),
            max_ram: Some(14336),
            max_disk: Some(90000),
            max_cores: Some(8.0),
            reserved_ram: Some(1024),
            reserved_disk: Some(4096),
            reserved_cores: Some(1.0),
            tags: vec!["lobby".to_string(), "eu".to_string()],
        },
    )
    .await
    .unwrap();

    token(&human_ctx, "node_3").await.unwrap();
    health(&human_ctx, "node_3", false).await.unwrap();
    connections(&human_ctx).await.unwrap();
    delete(&human_ctx, "node_3", true).await.unwrap();

    // Empty list & empty connections in human mode
    let empty_server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/nodes"))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_envelope(json!([]))))
        .expect(1)
        .mount(&empty_server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/nodes/connections/status"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "connectedNodeIds": [],
                "connections": [],
                "totalConnected": 0
            }))),
        )
        .expect(1)
        .mount(&empty_server)
        .await;
    let empty_cfg = temp_dir.path().join("empty.json");
    save_authenticated_config(
        empty_cfg.as_path(),
        &empty_server.uri(),
        AuthKind::Jwt,
        "stub-access-token",
    );
    let empty_ctx = human_context(empty_server.uri(), empty_cfg.clone());
    list(&empty_ctx).await.unwrap();
    connections(&empty_ctx).await.unwrap();

    cleanup_config(config_path.as_path());
    cleanup_config(empty_cfg.as_path());
}

#[tokio::test]
async fn nodes_validation_url_encoding_and_http_errors() {
    init_test_output();

    let tricky_id = "node 1?x=1#y";
    let encoded_id = "node%201%3Fx%3D1%23y";

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("/api/nodes/{encoded_id}")))
        .respond_with(ResponseTemplate::new(404).set_body_json(json!({
            "success": false,
            "error": { "code": "NOT_FOUND", "message": "Node not found" }
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(format!("/api/nodes/{encoded_id}/registration-token")))
        .respond_with(ResponseTemplate::new(403).set_body_json(json!({
            "success": false,
            "error": { "code": "FORBIDDEN", "message": "Permission denied" }
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(format!("/api/nodes/{encoded_id}/daemon-health")))
        .respond_with(ResponseTemplate::new(500).set_body_json(json!({
            "success": false,
            "error": { "code": "INTERNAL", "message": "Daemon timeout" }
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path(format!("/api/nodes/{encoded_id}")))
        .respond_with(ResponseTemplate::new(409).set_body_json(json!({
            "success": false,
            "error": { "code": "CONFLICT", "message": "Node still has servers" }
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
    let ctx = confirmed_test_context(server.uri(), config_path.clone());

    // Create validations
    let valid_create = NodeCreateArgs {
        name: "n1".to_string(),
        hostname: "203.0.113.10".to_string(),
        memory: 1024,
        disk: 2048,
        location: None,
        tags: Vec::new(),
    };
    let mut bad = valid_create.clone();
    bad.name = "  ".to_string();
    assert!(matches!(
        create(&ctx, &bad).await.unwrap_err(),
        CliError::Config(_)
    ));
    let mut bad = valid_create.clone();
    bad.hostname = "".to_string();
    assert!(matches!(
        create(&ctx, &bad).await.unwrap_err(),
        CliError::Config(_)
    ));
    let mut bad = valid_create.clone();
    bad.memory = 256;
    assert!(matches!(
        create(&ctx, &bad).await.unwrap_err(),
        CliError::Config(_)
    ));
    let mut bad = valid_create;
    bad.disk = 512;
    assert!(matches!(
        create(&ctx, &bad).await.unwrap_err(),
        CliError::Config(_)
    ));

    // Update validations
    assert!(matches!(
        update(&ctx, &empty_update_args("node_1"))
            .await
            .unwrap_err(),
        CliError::Config(_)
    ));
    let mut bad_u = empty_update_args("node_1");
    bad_u.memory = Some(100);
    assert!(matches!(
        update(&ctx, &bad_u).await.unwrap_err(),
        CliError::Config(_)
    ));
    let mut bad_u = empty_update_args("node_1");
    bad_u.disk = Some(100);
    assert!(matches!(
        update(&ctx, &bad_u).await.unwrap_err(),
        CliError::Config(_)
    ));
    let mut bad_u = empty_update_args("node_1");
    bad_u.port_start = Some(80);
    assert!(matches!(
        update(&ctx, &bad_u).await.unwrap_err(),
        CliError::Config(_)
    ));
    let mut bad_u = empty_update_args("node_1");
    bad_u.port_end = Some(70000);
    assert!(matches!(
        update(&ctx, &bad_u).await.unwrap_err(),
        CliError::Config(_)
    ));
    let mut bad_u = empty_update_args("node_1");
    bad_u.port_start = Some(26000);
    bad_u.port_end = Some(25000);
    assert!(matches!(
        update(&ctx, &bad_u).await.unwrap_err(),
        CliError::Config(_)
    ));

    // Invalid IDs & traversal rejection + encoded special IDs
    for bad_id in ["..", "../node", "node/1", "node\\1"] {
        assert!(matches!(
            get(&ctx, bad_id).await.unwrap_err(),
            CliError::Config(_)
        ));
    }
    assert!(matches!(
        get(&ctx, tricky_id).await.unwrap_err(),
        CliError::NotFound(_)
    ));
    assert!(matches!(
        token(&ctx, tricky_id).await.unwrap_err(),
        CliError::Forbidden(_)
    ));
    assert!(matches!(
        health(&ctx, tricky_id, true).await.unwrap_err(),
        CliError::Api(_)
    ));
    assert!(matches!(
        delete(&ctx, tricky_id, true).await.unwrap_err(),
        CliError::Api(_)
    ));

    cleanup_config(config_path.as_path());
}

#[test]
fn format_mb_resource_guards_negative_and_non_finite_values() {
    init_test_output();
    assert_eq!(format_mb_resource(1024.0), "1.00 GB");
    assert_eq!(format_mb_resource(-1.0), "N/A");
    assert_eq!(format_mb_resource(f64::NAN), "N/A");
    assert_eq!(format_mb_resource(f64::INFINITY), "N/A");
}

#[tokio::test]
async fn nodes_list_paginated_forwards_query_params_and_renders_footer() {
    init_test_output();
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/nodes"))
        .and(wiremock::matchers::query_param("limit", "10"))
        .and(wiremock::matchers::query_param("offset", "20"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "success": true,
            "data": [node_fixture("node_p1")],
            "pagination": { "total": 40, "limit": 10, "offset": 20, "hasMore": true }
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
    let ctx = human_context(server.uri(), config_path.clone());
    super::list_paginated(
        &ctx,
        &crate::cli::PaginationArgs {
            limit: Some(10),
            offset: Some(20),
        },
    )
    .await
    .unwrap();
    cleanup_config(config_path.as_path());
}

#[test]
fn is_terminal_drain_phase_recognizes_terminal_and_active_states() {
    use crate::types::NodeDrainStatus;
    let active = NodeDrainStatus {
        phase: "evacuating".to_string(),
        remaining_servers: 2,
        ..Default::default()
    };
    assert!(!super::is_terminal_drain_phase(&active));

    for done_phase in [
        "drained",
        "completed",
        "blocked",
        "failed",
        "cancelled",
        "idle",
    ] {
        let s = NodeDrainStatus {
            phase: done_phase.to_string(),
            remaining_servers: 0,
            ..Default::default()
        };
        assert!(super::is_terminal_drain_phase(&s));
    }
}

#[tokio::test]
async fn node_cordon_drain_watch_and_undrain_work_end_to_end() {
    init_test_output();
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/api/nodes/node_1/cordon"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(success_envelope(serde_json::json!({ "isDraining": true }))),
        )
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/nodes/node_1/drain"))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_envelope(
            serde_json::json!({
                "nodeId": "node_1",
                "nodeName": "Node Alpha",
                "isDraining": true,
                "phase": "evacuating",
                "remainingServers": 1,
                "remainingPlayers": 4,
                "blockingStandalone": []
            }),
        )))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/nodes/node_1/drain-status"))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_envelope(
            serde_json::json!({
                "nodeId": "node_1",
                "nodeName": "Node Alpha",
                "isDraining": true,
                "phase": "blocked",
                "remainingServers": 1,
                "remainingPlayers": 0,
                "blockingStandalone": [
                    { "serverId": "srv_s1", "serverName": "Survival", "status": "running", "currentPlayers": 0 }
                ]
            }),
        )))
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/nodes/node_1/drain/stop"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(success_envelope(serde_json::json!({ "isDraining": false }))),
        )
        .mount(&server)
        .await;

    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");
    save_authenticated_config(&config_path, &server.uri(), AuthKind::Jwt, "tok_drain");

    let dry_ctx = dry_run_test_context(server.uri(), config_path.clone());
    super::cordon(&dry_ctx, "node_1", Some("kernel patch".to_string()))
        .await
        .unwrap();
    super::drain_with_poll_interval(
        &dry_ctx,
        &crate::cli::NodeDrainArgs {
            id: "node_1".to_string(),
            reason: Some("maintenance".to_string()),
            stop_standalone: true,
            watch: true,
            timeout: 300,
        },
        std::time::Duration::from_millis(5),
    )
    .await
    .unwrap();
    super::undrain(&dry_ctx, "node_1").await.unwrap();

    // Zero timeout rejected
    let bad = super::drain_with_poll_interval(
        &dry_ctx,
        &crate::cli::NodeDrainArgs {
            id: "node_1".to_string(),
            reason: None,
            stop_standalone: false,
            watch: false,
            timeout: 0,
        },
        std::time::Duration::from_millis(5),
    )
    .await
    .unwrap_err();
    assert!(matches!(bad, crate::error::CliError::Config(_)));

    let json_ctx = test_context(server.uri(), config_path.clone());
    super::cordon(&json_ctx, "node_1", Some("maintenance".to_string()))
        .await
        .unwrap();
    super::drain_with_poll_interval(
        &json_ctx,
        &crate::cli::NodeDrainArgs {
            id: "node_1".to_string(),
            reason: Some("maintenance".to_string()),
            stop_standalone: false,
            watch: true,
            timeout: 10,
        },
        std::time::Duration::from_millis(5),
    )
    .await
    .unwrap();
    super::undrain(&json_ctx, "node_1").await.unwrap();

    let hctx = human_context(server.uri(), config_path.clone());
    super::cordon(&hctx, "node_1", None).await.unwrap();
    super::drain_with_poll_interval(
        &hctx,
        &crate::cli::NodeDrainArgs {
            id: "node_1".to_string(),
            reason: None,
            stop_standalone: false,
            watch: true,
            timeout: 10,
        },
        std::time::Duration::from_millis(5),
    )
    .await
    .unwrap();
    super::undrain(&hctx, "node_1").await.unwrap();

    cleanup_config(config_path.as_path());
}
