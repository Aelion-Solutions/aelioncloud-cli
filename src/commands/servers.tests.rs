use super::{
    command, create, delete, get, kill, list, proxy_children_attach, proxy_children_detach,
    proxy_children_list, proxy_children_resync, restart, start, stop,
};
use crate::cli::ServerCreateArgs;
use crate::commands::test_support::{
    cleanup_config, confirmed_test_context, dry_run_test_context, init_test_output,
    live_backend_jwt_token, live_backend_url, save_authenticated_config, server_fixture,
    success_envelope, test_context,
};
use crate::config::AuthKind;
use serde_json::json;
use tempfile::tempdir;
use wiremock::matchers::{body_json, header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[tokio::test]
async fn list_fetches_servers_from_stub_server() {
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
    let mut go_style_server = server_fixture("srv_1");
    go_style_server["software"] = json!("paper");
    go_style_server["version"] = json!("1.21.4");
    go_style_server["liveStatus"] = json!("running");
    go_style_server["autoStartOnBoot"] = json!(true);
    go_style_server["liveStats"] = json!(null);

    Mock::given(method("GET"))
        .and(path("/api/servers"))
        .and(header("authorization", "Bearer stub-access-token"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!([go_style_server]))),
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
        save_authenticated_config(config_path.as_path(), &base_url, AuthKind::Jwt, &jwt);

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
    save_authenticated_config(
        config_path.as_path(),
        &server.uri(),
        AuthKind::Jwt,
        "stub-access-token",
    );

    let context = test_context(server.uri(), config_path.clone());
    get(&context, "srv_1").await.unwrap();

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn create_posts_real_panel_server_payload() {
    init_test_output();

    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/servers"))
        .and(header("authorization", "Bearer stub-access-token"))
        .and(body_json(json!({
            "name": "Lobby-1",
            "nodeId": "node_1",
            "software": "paper",
            "version": "1.21.4",
            "port": 25565,
            "memory": 4096,
            "maxPlayers": 100,
            "templateId": "tpl_1",
            "javaPath": "/usr/bin/java",
            "jvmArgs": ["-Xms2G"],
            "serverArgs": ["nogui"],
            "autoStart": true,
            "autoStartOnBoot": true,
            "restartOnCrash": true
        })))
        .respond_with(
            ResponseTemplate::new(201).set_body_json(success_envelope(server_fixture("srv_new"))),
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

    let args = ServerCreateArgs {
        name: "Lobby-1".to_string(),
        node: Some("node_1".to_string()),
        software: Some("paper".to_string()),
        version: Some("1.21.4".to_string()),
        port: Some(25565),
        memory: Some(4096),
        disk: None,
        cores: None,
        max_players: Some(100),
        template: Some("tpl_1".to_string()),
        proxy_mode: false,
        java_path: Some("/usr/bin/java".to_string()),
        jvm_args: vec!["-Xms2G".to_string()],
        server_args: vec!["nogui".to_string()],
        auto_start: true,
        auto_start_on_boot: true,
        restart_on_crash: true,
    };

    let dry_ctx = dry_run_test_context(server.uri(), config_path.clone());
    create(&dry_ctx, &args).await.unwrap();

    let ctx = test_context(server.uri(), config_path.clone());
    create(&ctx, &args).await.unwrap();

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn lifecycle_actions_including_kill_post_to_stub_server() {
    init_test_output();

    if let Some(base_url) = live_backend_url() {
        let jwt = live_backend_jwt_token().expect("AELION_CLI_TEST_JWT is required when AELION_CLI_TEST_BACKEND_URL is set for authenticated command tests");
        let temp_dir = tempdir().unwrap();
        let config_path = temp_dir.path().join("config.json");
        save_authenticated_config(config_path.as_path(), &base_url, AuthKind::Jwt, &jwt);

        let context = test_context(base_url.clone(), config_path.clone());
        start(&context, "srv_1").await.unwrap();
        stop(&context, "srv_1").await.unwrap();
        restart(&context, "srv_1").await.unwrap();

        cleanup_config(config_path.as_path());
        return;
    }

    let server = MockServer::start().await;
    for action in ["start", "stop", "restart", "kill"] {
        Mock::given(method("POST"))
            .and(path(format!("/api/servers/srv_1/{action}")))
            .and(header("authorization", "Bearer stub-access-token"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(success_envelope(json!({ "action": action }))),
            )
            .mount(&server)
            .await;
    }

    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");
    save_authenticated_config(
        config_path.as_path(),
        &server.uri(),
        AuthKind::Jwt,
        "stub-access-token",
    );

    let context = test_context(server.uri(), config_path.clone());
    start(&context, "srv_1").await.unwrap();
    stop(&context, "srv_1").await.unwrap();
    restart(&context, "srv_1").await.unwrap();
    kill(&context, "srv_1").await.unwrap();

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn command_calls_connect_rpc_for_jwt_auth() {
    init_test_output();

    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/rpc/aelion.cloud.v2.PanelService/SendConsoleCommand"))
        .and(header("authorization", "Bearer stub-access-token"))
        .and(header("connect-protocol-version", "1"))
        .and(body_json(json!({
            "serverId": "srv_1",
            "command": "say hello world"
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "success": true })))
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

    let tokens = vec!["say".to_string(), "hello".to_string(), "world".to_string()];
    let dry_ctx = dry_run_test_context(server.uri(), config_path.clone());
    command(&dry_ctx, "srv_1", &tokens).await.unwrap();

    let ctx = test_context(server.uri(), config_path.clone());
    command(&ctx, "srv_1", &tokens).await.unwrap();
    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn proxy_children_list_attach_detach_and_resync_work() {
    init_test_output();

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/servers/proxy_1/proxy-children"))
        .and(header("authorization", "Bearer stub-access-token"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "children": [{
                    "id": "rel_1",
                    "parentId": "proxy_1",
                    "childId": "lobby_1",
                    "role": "lobby",
                    "configName": "lobby",
                    "registryName": "lobby",
                    "addressOverride": null,
                    "address": "127.0.0.1:25566",
                    "childName": "Lobby",
                    "childStatus": "running",
                    "parentName": "Proxy",
                    "createdAt": "2026-05-01T10:00:00Z"
                }],
                "occupiedBackends": []
            }))),
        )
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/servers/proxy_1/proxy-children"))
        .and(body_json(json!({
            "childId": "lobby_1",
            "role": "lobby",
            "configName": "lobby"
        })))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "count": 1,
                "activeCount": 1,
                "aeroApplied": true
            }))),
        )
        .mount(&server)
        .await;

    Mock::given(method("DELETE"))
        .and(path("/api/servers/proxy_1/proxy-children/lobby_1"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "count": 0,
                "activeCount": 0,
                "aeroApplied": true
            }))),
        )
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/servers/proxy_1/proxy-resync"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "count": 1,
                "activeCount": 1,
                "aeroApplied": true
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

    let ctx = confirmed_test_context(server.uri(), config_path.clone());
    proxy_children_list(&ctx, "proxy_1").await.unwrap();
    proxy_children_attach(
        &ctx,
        "proxy_1",
        "lobby_1",
        Some("lobby".to_string()),
        Some("lobby".to_string()),
    )
    .await
    .unwrap();
    proxy_children_resync(&ctx, "proxy_1").await.unwrap();
    proxy_children_detach(&ctx, "proxy_1", "lobby_1", true)
        .await
        .unwrap();

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn delete_uses_force_query_when_confirmations_are_skipped() {
    init_test_output();

    if let Some(base_url) = live_backend_url() {
        let jwt = live_backend_jwt_token().expect("AELION_CLI_TEST_JWT is required when AELION_CLI_TEST_BACKEND_URL is set for authenticated command tests");
        let temp_dir = tempdir().unwrap();
        let config_path = temp_dir.path().join("config.json");
        save_authenticated_config(config_path.as_path(), &base_url, AuthKind::Jwt, &jwt);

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

    let context = confirmed_test_context(server.uri(), config_path.clone());
    delete(&context, "srv_1", false).await.unwrap();

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn command_uses_rest_endpoint_with_api_key_auth() {
    init_test_output();
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/api/servers/srv_1/command"))
        .and(header("x-api-key", "ael_test_key"))
        .and(body_json(json!({ "command": "say hello" })))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "success": true,
                "command": "say hello"
            }))),
        )
        .mount(&server)
        .await;

    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");
    save_authenticated_config(
        config_path.as_path(),
        &server.uri(),
        AuthKind::ApiKey,
        "ael_test_key",
    );

    let context = test_context(server.uri(), config_path.clone());
    command(&context, "srv_1", &["say".to_string(), "hello".to_string()])
        .await
        .unwrap();

    cleanup_config(config_path.as_path());
}
