use super::{
    build_update_request, build_update_restart_payload, command, create, delete,
    delete_with_confirm, format_cores, format_server_update_summary, get, kill, list,
    list_filtered, parse_env_pairs, proxy_children_attach, proxy_children_detach,
    proxy_children_list, proxy_children_resync, restart, start, stop, update,
};
use crate::cli::{CommandContext, GlobalArgs, ServerCreateArgs, ServerListArgs, ServerUpdateArgs};
use crate::commands::test_support::{
    cleanup_config, confirmed_test_context, dry_run_test_context, init_test_output,
    live_backend_jwt_token, live_backend_url, save_authenticated_config, server_fixture,
    success_envelope, test_context,
};
use crate::config::AuthKind;
use crate::error::CliError;
use serde_json::json;
use std::path::PathBuf;
use tempfile::tempdir;
use wiremock::matchers::{body_json, header, method, path, query_param};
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

fn minimal_create_args(name: &str) -> ServerCreateArgs {
    ServerCreateArgs {
        name: name.to_string(),
        node: None,
        software: None,
        version: None,
        port: None,
        memory: None,
        disk: None,
        cores: None,
        max_players: None,
        template: None,
        proxy_mode: false,
        java_path: None,
        jvm_args: Vec::new(),
        server_args: Vec::new(),
        auto_start: false,
        auto_start_on_boot: false,
        restart_on_crash: false,
    }
}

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

    let human_ctx = human_context(server.uri(), config_path.clone());
    create(&human_ctx, &args).await.unwrap();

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

    let dry_ctx = dry_run_test_context(server.uri(), config_path.clone());
    start(&dry_ctx, "srv_1").await.unwrap();

    let context = test_context(server.uri(), config_path.clone());
    start(&context, "srv_1").await.unwrap();
    stop(&context, "srv_1").await.unwrap();
    restart(&context, "srv_1").await.unwrap();
    kill(&context, "srv_1").await.unwrap();

    let human_ctx = human_context(server.uri(), config_path.clone());
    start(&human_ctx, "srv_1").await.unwrap();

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

    let human_ctx = human_context(server.uri(), config_path.clone());
    command(&human_ctx, "srv_1", &tokens).await.unwrap();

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

    let dry_ctx = dry_run_test_context(server.uri(), config_path.clone());
    proxy_children_attach(
        &dry_ctx,
        "proxy_1",
        "lobby_1",
        Some("lobby".to_string()),
        Some("lobby".to_string()),
    )
    .await
    .unwrap();
    proxy_children_detach(&dry_ctx, "proxy_1", "lobby_1", false)
        .await
        .unwrap();
    proxy_children_resync(&dry_ctx, "proxy_1").await.unwrap();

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

    // Human rendering paths
    let human_ctx = human_context(server.uri(), config_path.clone());
    proxy_children_list(&human_ctx, "proxy_1").await.unwrap();
    proxy_children_attach(
        &human_ctx,
        "proxy_1",
        "lobby_1",
        Some("lobby".to_string()),
        Some("lobby".to_string()),
    )
    .await
    .unwrap();
    proxy_children_resync(&human_ctx, "proxy_1").await.unwrap();
    proxy_children_detach(&human_ctx, "proxy_1", "lobby_1", true)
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

#[tokio::test]
async fn list_filtered_and_get_cover_query_filters_empty_and_human_tables() {
    init_test_output();

    let server = MockServer::start().await;

    let mut srv_full = server_fixture("srv_12345678901234");
    srv_full["software"] = json!("paper");
    srv_full["version"] = json!("1.21.4");
    let mut srv_sw_only = server_fixture("srv_2");
    srv_sw_only["software"] = json!("velocity");
    srv_sw_only["version"] = json!("");
    srv_sw_only["nodeId"] = json!(null);
    srv_sw_only["port"] = json!(null);
    srv_sw_only["currentPlayers"] = json!(null);
    srv_sw_only["maxPlayers"] = json!(null);
    srv_sw_only["memory"] = json!(null);
    srv_sw_only["group"] = json!(null);
    srv_sw_only["groupId"] = json!(null);
    let srv_type_fallback = server_fixture("srv_3");

    Mock::given(method("GET"))
        .and(path("/api/servers"))
        .and(query_param("nodeId", "node_1"))
        .and(query_param("groupId", "grp_1"))
        .and(query_param("type", "paper"))
        .and(query_param("status", "online"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!([
                srv_full,
                srv_sw_only,
                srv_type_fallback
            ]))),
        )
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/servers"))
        .and(query_param("status", "stopped"))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_envelope(json!([]))))
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/servers/srv_12345678901234"))
        .respond_with(ResponseTemplate::new(200).set_body_json(srv_full))
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/servers/srv_2"))
        .respond_with(ResponseTemplate::new(200).set_body_json(srv_sw_only))
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/servers/proxy_empty/proxy-children"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "children": [],
                "occupiedBackends": []
            }))),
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
    list_filtered(
        &human_ctx,
        &ServerListArgs {
            node: Some("node_1".to_string()),
            group: Some("grp_1".to_string()),
            server_type: Some("paper".to_string()),
            status: Some("online".to_string()),
            pagination: Default::default(),
        },
    )
    .await
    .unwrap();

    list_filtered(
        &human_ctx,
        &ServerListArgs {
            status: Some("stopped".to_string()),
            ..Default::default()
        },
    )
    .await
    .unwrap();

    get(&human_ctx, "srv_12345678901234").await.unwrap();
    get(&human_ctx, "srv_2").await.unwrap();
    proxy_children_list(&human_ctx, "proxy_empty")
        .await
        .unwrap();

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn delete_with_confirm_handles_prompt_error_cancel_accept_and_dry_run_without_panic() {
    init_test_output();

    let server = MockServer::start().await;
    Mock::given(method("DELETE"))
        .and(path("/api/servers/srv_1"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(serde_json::Value::Null)),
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
        "stub-access-token",
    );

    let unconfirmed_ctx = CommandContext::new(GlobalArgs {
        host: Some(server.uri()),
        config: Some(config_path.clone()),
        json: false,
        quiet: false,
        no_color: true,
        yes: false,
        ..Default::default()
    });

    // Non-interactive prompt failure returns clean CliError::Config instead of panicking
    let err = delete_with_confirm(&unconfirmed_ctx, "srv_1", false, || {
        Err(CliError::Config("prompt failed: not a tty".to_string()))
    })
    .await
    .unwrap_err();
    assert!(matches!(err, CliError::Config(_)));

    // User cancels -> no DELETE request sent
    delete_with_confirm(&unconfirmed_ctx, "srv_1", false, || Ok(false))
        .await
        .unwrap();

    // User accepts interactively -> calls DELETE without force=true
    delete_with_confirm(&unconfirmed_ctx, "srv_1", false, || Ok(true))
        .await
        .unwrap();

    // Dry-run does not prompt or send DELETE
    let dry_ctx = dry_run_test_context(server.uri(), config_path.clone());
    delete_with_confirm(&dry_ctx, "srv_1", false, || {
        unreachable!("dry-run must not prompt")
    })
    .await
    .unwrap();

    // Forced human delete
    let human_ctx = human_context(server.uri(), config_path.clone());
    delete(&human_ctx, "srv_1", true).await.unwrap();

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn servers_url_encode_special_ids_validate_inputs_and_propagate_errors() {
    init_test_output();

    let tricky_id = "srv 1?x=1#y";
    let encoded_id = "srv%201%3Fx%3D1%23y";
    let tricky_child = "child 2#z";
    let encoded_child = "child%202%23z";

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("/api/servers/{encoded_id}")))
        .respond_with(ResponseTemplate::new(404).set_body_json(json!({
            "success": false,
            "error": { "code": "NOT_FOUND", "message": "Server not found" }
        })))
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path(format!("/api/servers/{encoded_id}/start")))
        .respond_with(ResponseTemplate::new(409).set_body_json(json!({
            "success": false,
            "error": { "code": "CONFLICT", "message": "Server already starting" }
        })))
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path(format!("/api/servers/{encoded_id}/command")))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "success": false,
                "error": "Server is offline"
            }))),
        )
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/rpc/aelion.cloud.v2.PanelService/SendConsoleCommand"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "success": false
        })))
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("DELETE"))
        .and(path(format!(
            "/api/servers/{encoded_id}/proxy-children/{encoded_child}"
        )))
        .respond_with(ResponseTemplate::new(403).set_body_json(json!({
            "success": false,
            "error": { "code": "FORBIDDEN", "message": "Permission denied" }
        })))
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path(format!("/api/servers/{encoded_id}/proxy-resync")))
        .respond_with(ResponseTemplate::new(500).set_body_json(json!({
            "success": false,
            "error": { "code": "INTERNAL", "message": "Daemon unavailable" }
        })))
        .expect(1)
        .mount(&server)
        .await;

    let temp_dir = tempdir().unwrap();
    let jwt_path = temp_dir.path().join("jwt.json");
    save_authenticated_config(
        jwt_path.as_path(),
        &server.uri(),
        AuthKind::Jwt,
        "stub-access-token",
    );
    let jwt_ctx = confirmed_test_context(server.uri(), jwt_path.clone());

    // Input validation errors before network
    assert!(matches!(
        create(&jwt_ctx, &minimal_create_args("   "))
            .await
            .unwrap_err(),
        CliError::Config(_)
    ));
    for bad_id in ["..", "../srv", "srv/1", "srv\\1"] {
        assert!(matches!(
            get(&jwt_ctx, bad_id).await.unwrap_err(),
            CliError::Config(_)
        ));
    }
    assert!(matches!(
        proxy_children_detach(&jwt_ctx, "proxy_1", "child/2", true)
            .await
            .unwrap_err(),
        CliError::Config(_)
    ));
    assert!(matches!(
        command(&jwt_ctx, "srv_1", &["   ".to_string()])
            .await
            .unwrap_err(),
        CliError::Config(_)
    ));
    assert!(matches!(
        proxy_children_attach(
            &jwt_ctx,
            "proxy_1",
            "child_1",
            Some("invalid".to_string()),
            None
        )
        .await
        .unwrap_err(),
        CliError::Config(_)
    ));

    // URL-encoded special IDs + HTTP error propagation
    assert!(matches!(
        get(&jwt_ctx, tricky_id).await.unwrap_err(),
        CliError::NotFound(_)
    ));
    assert!(matches!(
        start(&jwt_ctx, tricky_id).await.unwrap_err(),
        CliError::Api(_)
    ));
    assert!(matches!(
        command(&jwt_ctx, "srv_1", &["list".to_string()])
            .await
            .unwrap_err(),
        CliError::Api(_)
    ));
    assert!(matches!(
        proxy_children_detach(&jwt_ctx, tricky_id, tricky_child, true)
            .await
            .unwrap_err(),
        CliError::Forbidden(_)
    ));
    assert!(matches!(
        proxy_children_resync(&jwt_ctx, tricky_id)
            .await
            .unwrap_err(),
        CliError::Api(_)
    ));

    // API key REST command with URL-encoded ID returning success: false
    let api_path = temp_dir.path().join("api.json");
    save_authenticated_config(
        api_path.as_path(),
        &server.uri(),
        AuthKind::ApiKey,
        "aelion_test_key",
    );
    let api_ctx = test_context(server.uri(), api_path.clone());
    let rest_err = command(&api_ctx, tricky_id, &["list".to_string()])
        .await
        .unwrap_err();
    assert!(rest_err.to_string().contains("Server is offline"));

    cleanup_config(jwt_path.as_path());
    cleanup_config(api_path.as_path());
}

#[tokio::test]
async fn servers_list_forwards_pagination_params_and_validates_limit() {
    init_test_output();
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/servers"))
        .and(wiremock::matchers::query_param("limit", "25"))
        .and(wiremock::matchers::query_param("offset", "50"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "success": true,
            "data": [server_fixture("srv_p1")],
            "pagination": { "total": 100, "limit": 25, "offset": 50, "hasMore": true }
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
    list_filtered(
        &ctx,
        &ServerListArgs {
            pagination: crate::cli::PaginationArgs {
                limit: Some(25),
                offset: Some(50),
            },
            ..Default::default()
        },
    )
    .await
    .unwrap();

    let err = list_filtered(
        &ctx,
        &ServerListArgs {
            pagination: crate::cli::PaginationArgs {
                limit: Some(0),
                offset: None,
            },
            ..Default::default()
        },
    )
    .await
    .unwrap_err();
    assert!(matches!(err, CliError::Config(_)));
    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn server_stop_and_restart_graceful_drain_validation_and_rest() {
    init_test_output();
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/api/servers/srv_1/stop"))
        .and(wiremock::matchers::body_json(serde_json::json!({
            "gracefulDrain": true,
            "countdownSeconds": 45,
            "transferGroupId": "grp_lobby",
            "message": "Server restarting"
        })))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(success_envelope(serde_json::json!({ "accepted": true }))),
        )
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/servers/srv_1/restart"))
        .and(wiremock::matchers::body_json(serde_json::json!({
            "gracefulDrain": true,
            "countdownSeconds": 30
        })))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(success_envelope(serde_json::json!({ "accepted": true }))),
        )
        .mount(&server)
        .await;

    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");
    save_authenticated_config(&config_path, &server.uri(), AuthKind::Jwt, "tok_drain_srv");

    let dry_ctx = dry_run_test_context(server.uri(), config_path.clone());

    // Reject --transfer-group without --drain
    let err = super::stop_with_options(
        &dry_ctx,
        &crate::cli::ServerPowerDrainArgs {
            id: "srv_1".to_string(),
            drain: false,
            countdown: 30,
            transfer_group: Some("grp_lobby".to_string()),
            message: None,
        },
    )
    .await
    .unwrap_err();
    assert!(matches!(err, CliError::Config(_)));

    // Reject zero countdown with --drain
    let err = super::restart_with_options(
        &dry_ctx,
        &crate::cli::ServerPowerDrainArgs {
            id: "srv_1".to_string(),
            drain: true,
            countdown: 0,
            transfer_group: None,
            message: None,
        },
    )
    .await
    .unwrap_err();
    assert!(matches!(err, CliError::Config(_)));

    // Dry-run with drain
    super::stop_with_options(
        &dry_ctx,
        &crate::cli::ServerPowerDrainArgs {
            id: "srv_1".to_string(),
            drain: true,
            countdown: 45,
            transfer_group: Some("grp_lobby".to_string()),
            message: Some("Server restarting".to_string()),
        },
    )
    .await
    .unwrap();

    // Live calls (JSON + human)
    let json_ctx = test_context(server.uri(), config_path.clone());
    super::stop_with_options(
        &json_ctx,
        &crate::cli::ServerPowerDrainArgs {
            id: "srv_1".to_string(),
            drain: true,
            countdown: 45,
            transfer_group: Some("grp_lobby".to_string()),
            message: Some("Server restarting".to_string()),
        },
    )
    .await
    .unwrap();

    let human_ctx = crate::cli::CommandContext::new(crate::cli::GlobalArgs {
        host: Some(server.uri()),
        config: Some(config_path.clone()),
        json: false,
        quiet: true,
        no_color: true,
        ..Default::default()
    });
    super::restart_with_options(
        &human_ctx,
        &crate::cli::ServerPowerDrainArgs {
            id: "srv_1".to_string(),
            drain: true,
            countdown: 30,
            transfer_group: None,
            message: None,
        },
    )
    .await
    .unwrap();

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn server_broadcast_validates_and_sends_chat_title_actionbar() {
    init_test_output();
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/api/servers/srv_1/broadcast"))
        .and(body_json(json!({
            "type": "title",
            "message": "Maintenance Soon",
            "subtitle": "Saving worlds"
        })))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "delivered": true,
                "via": "aero"
            }))),
        )
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/servers/srv_1/broadcast"))
        .and(body_json(json!({
            "type": "actionbar",
            "message": "Double XP active"
        })))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "delivered": true,
                "via": "console"
            }))),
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
        "tok_bcast",
    );

    let json_ctx = test_context(server.uri(), config_path.clone());
    let human_ctx = human_context(server.uri(), config_path.clone());
    let dry_ctx = dry_run_test_context(server.uri(), config_path.clone());

    // Validation errors
    assert!(matches!(
        super::broadcast(
            &json_ctx,
            &crate::cli::ServerBroadcastArgs {
                id: "srv_1".to_string(),
                message: "   ".to_string(),
                broadcast_type: "chat".to_string(),
                subtitle: None,
            },
        )
        .await
        .unwrap_err(),
        CliError::Config(_)
    ));
    assert!(matches!(
        super::broadcast(
            &json_ctx,
            &crate::cli::ServerBroadcastArgs {
                id: "srv_1".to_string(),
                message: "Hello".to_string(),
                broadcast_type: "bossbar".to_string(),
                subtitle: None,
            },
        )
        .await
        .unwrap_err(),
        CliError::Config(_)
    ));
    assert!(matches!(
        super::broadcast(
            &json_ctx,
            &crate::cli::ServerBroadcastArgs {
                id: "srv_1".to_string(),
                message: "Hello".to_string(),
                broadcast_type: "chat".to_string(),
                subtitle: Some("Not valid for chat".to_string()),
            },
        )
        .await
        .unwrap_err(),
        CliError::Config(_)
    ));

    // Dry run
    super::broadcast(
        &dry_ctx,
        &crate::cli::ServerBroadcastArgs {
            id: "srv_1".to_string(),
            message: "Maintenance Soon".to_string(),
            broadcast_type: "title".to_string(),
            subtitle: Some("Saving worlds".to_string()),
        },
    )
    .await
    .unwrap();

    // Live JSON + human
    super::broadcast(
        &json_ctx,
        &crate::cli::ServerBroadcastArgs {
            id: "srv_1".to_string(),
            message: "Maintenance Soon".to_string(),
            broadcast_type: "TITLE".to_string(),
            subtitle: Some("Saving worlds".to_string()),
        },
    )
    .await
    .unwrap();
    super::broadcast(
        &human_ctx,
        &crate::cli::ServerBroadcastArgs {
            id: "srv_1".to_string(),
            message: "Double XP active".to_string(),
            broadcast_type: "actionbar".to_string(),
            subtitle: None,
        },
    )
    .await
    .unwrap();

    cleanup_config(config_path.as_path());
}

fn minimal_update_args(id: &str) -> ServerUpdateArgs {
    ServerUpdateArgs {
        id: id.to_string(),
        countdown: 30,
        ..Default::default()
    }
}

#[test]
fn server_update_unit_request_serialization_matches_backend_contract() {
    let mut args = minimal_update_args("srv-1");
    args.name = Some("  Lobby Prime  ".to_string());
    args.memory = Some(4096);
    args.cores = Some(2.5);
    args.disk = Some(20480);
    args.max_players = Some(100);
    args.proxy_mode = Some(true);
    args.auto_start = Some(false);
    args.auto_start_on_boot = Some(true);
    args.restart_on_crash = Some(true);
    args.max_restarts = Some(3);
    args.jvm_args = vec!["-XX:+UseG1GC".to_string()];
    args.server_args = vec!["nogui".to_string()];
    args.env = vec![
        "Z_KEY=last".to_string(),
        "A_KEY=first=with=eq".to_string(),
        "EMPTY_VAL=".to_string(),
    ];

    let req = build_update_request(&args).unwrap();
    assert!(!req.is_empty());
    let serialized = serde_json::to_value(&req).unwrap();
    assert_eq!(
        serialized,
        json!({
            "name": "Lobby Prime",
            "proxyMode": true,
            "memory": 4096,
            "disk": 20480,
            "cores": 2.5,
            "maxPlayers": 100,
            "autoStart": false,
            "autoStartOnBoot": true,
            "restartOnCrash": true,
            "maxRestarts": 3,
            "jvmArgs": ["-XX:+UseG1GC"],
            "serverArgs": ["nogui"],
            "environment": {
                "A_KEY": "first=with=eq",
                "EMPTY_VAL": "",
                "Z_KEY": "last"
            }
        })
    );

    // Minimal update omits unset optional fields cleanly
    let mut minimal = minimal_update_args("srv-1");
    minimal.memory = Some(2048);
    minimal.cores = Some(4.0);
    let min_req = build_update_request(&minimal).unwrap();
    assert_eq!(
        serde_json::to_value(&min_req).unwrap(),
        json!({
            "memory": 2048,
            "cores": 4.0
        })
    );
}

#[test]
fn server_update_unit_rejects_empty_and_invalid_inputs() {
    // No update flags provided
    let err = build_update_request(&minimal_update_args("srv-1")).unwrap_err();
    assert!(matches!(err, CliError::Config(_)));
    assert!(err.to_string().contains("at least one field"));

    // --restart alone without any update field still fails
    let mut restart_only = minimal_update_args("srv-1");
    restart_only.restart = true;
    assert!(matches!(
        build_update_request(&restart_only).unwrap_err(),
        CliError::Config(_)
    ));

    // Invalid memory (0, negative, below 512 MB minimum)
    for bad_mem in [0, -1024, 256, 511] {
        let mut args = minimal_update_args("srv-1");
        args.memory = Some(bad_mem);
        let err = build_update_request(&args).unwrap_err();
        assert!(matches!(err, CliError::Config(_)));
        assert!(err.to_string().contains("512"));
    }

    // Invalid cores (0, negative, NaN, infinity)
    for bad_cores in [0.0, -1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let mut args = minimal_update_args("srv-1");
        args.cores = Some(bad_cores);
        let err = build_update_request(&args).unwrap_err();
        assert!(matches!(err, CliError::Config(_)));
        assert!(err.to_string().contains("CPU cores"));
    }

    // Invalid disk (0, negative)
    for bad_disk in [0, -512] {
        let mut args = minimal_update_args("srv-1");
        args.disk = Some(bad_disk);
        let err = build_update_request(&args).unwrap_err();
        assert!(matches!(err, CliError::Config(_)));
        assert!(err.to_string().contains("Disk"));
    }

    // Invalid name, max_players, max_restarts
    let mut empty_name = minimal_update_args("srv-1");
    empty_name.name = Some("   ".to_string());
    assert!(matches!(
        build_update_request(&empty_name).unwrap_err(),
        CliError::Config(_)
    ));

    let mut bad_players = minimal_update_args("srv-1");
    bad_players.max_players = Some(0);
    assert!(matches!(
        build_update_request(&bad_players).unwrap_err(),
        CliError::Config(_)
    ));

    let mut bad_restarts = minimal_update_args("srv-1");
    bad_restarts.max_restarts = Some(-1);
    assert!(matches!(
        build_update_request(&bad_restarts).unwrap_err(),
        CliError::Config(_)
    ));

    // Invalid --env entries
    for bad_env in [
        "MISSING_EQUALS",
        "=value",
        "   =value",
        "BAD KEY=value",
        "KEY\nBAD=value",
        "KEY=bad\0val",
    ] {
        assert!(
            matches!(
                parse_env_pairs(&[bad_env.to_string()]).unwrap_err(),
                CliError::Config(_)
            ),
            "expected error for --env entry {bad_env:?}"
        );
    }
}

#[test]
fn server_update_unit_restart_and_drain_payload_validation() {
    // No restart -> None
    let base = minimal_update_args("srv-1");
    assert!(build_update_restart_payload(&base).unwrap().is_none());

    // --drain / --transfer-group / --message without --restart -> Config error
    let mut drain_no_restart = minimal_update_args("srv-1");
    drain_no_restart.drain = true;
    assert!(matches!(
        build_update_restart_payload(&drain_no_restart).unwrap_err(),
        CliError::Config(_)
    ));

    let mut tg_no_restart = minimal_update_args("srv-1");
    tg_no_restart.transfer_group = Some("grp_1".to_string());
    assert!(matches!(
        build_update_restart_payload(&tg_no_restart).unwrap_err(),
        CliError::Config(_)
    ));

    // --restart without --drain -> empty object
    let mut simple_restart = minimal_update_args("srv-1");
    simple_restart.restart = true;
    assert_eq!(
        build_update_restart_payload(&simple_restart).unwrap(),
        Some(json!({}))
    );

    // --restart + --transfer-group without --drain -> Config error
    let mut tg_no_drain = minimal_update_args("srv-1");
    tg_no_drain.restart = true;
    tg_no_drain.transfer_group = Some("grp_1".to_string());
    assert!(matches!(
        build_update_restart_payload(&tg_no_drain).unwrap_err(),
        CliError::Config(_)
    ));

    // --restart --drain --countdown 0 -> Config error
    let mut zero_countdown = minimal_update_args("srv-1");
    zero_countdown.restart = true;
    zero_countdown.drain = true;
    zero_countdown.countdown = 0;
    assert!(matches!(
        build_update_restart_payload(&zero_countdown).unwrap_err(),
        CliError::Config(_)
    ));

    // --restart --drain full payload
    let mut drain_restart = minimal_update_args("srv-1");
    drain_restart.restart = true;
    drain_restart.drain = true;
    drain_restart.countdown = 45;
    drain_restart.transfer_group = Some("grp_lobby".to_string());
    drain_restart.message = Some("Applying resources".to_string());
    assert_eq!(
        build_update_restart_payload(&drain_restart).unwrap(),
        Some(json!({
            "gracefulDrain": true,
            "countdownSeconds": 45,
            "transferGroupId": "grp_lobby",
            "message": "Applying resources"
        }))
    );
}

#[test]
fn server_update_unit_output_formatting() {
    assert_eq!(format_cores(4.0), "4");
    assert_eq!(format_cores(2.5), "2.5");
    assert_eq!(format_cores(1.25), "1.25");

    let mut srv: crate::types::Server = serde_json::from_value(server_fixture("srv_1")).unwrap();
    srv.memory = Some(4096.0);
    srv.cores = Some(4.0);
    srv.disk = Some(20480.0);

    assert_eq!(
        format_server_update_summary(&srv, false, false),
        "Server 'Lobby' updated (ID: srv_1, Memory: 4096 MB, Cores: 4, Disk: 20480 MB)"
    );
    assert_eq!(
        format_server_update_summary(&srv, true, false),
        "Server 'Lobby' updated and restart command accepted (ID: srv_1, Memory: 4096 MB, Cores: 4, Disk: 20480 MB)"
    );
    srv.cores = Some(2.5);
    assert_eq!(
        format_server_update_summary(&srv, true, true),
        "Server 'Lobby' updated and graceful drain + restart command accepted (ID: srv_1, Memory: 4096 MB, Cores: 2.5, Disk: 20480 MB)"
    );
}

#[tokio::test]
async fn server_update_unit_dry_run_and_path_validation_without_network() {
    init_test_output();
    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");
    let dry_json_ctx = dry_run_test_context("http://127.0.0.1:1".to_string(), config_path.clone());
    let dry_human_ctx = CommandContext::new(GlobalArgs {
        host: Some("http://127.0.0.1:1".to_string()),
        config: Some(config_path),
        json: false,
        quiet: true,
        no_color: true,
        dry_run: true,
        ..Default::default()
    });

    // Reject traversal / separator IDs before any network call
    for bad_id in ["../srv", "srv/1", "srv\\1", ""] {
        let mut args = minimal_update_args(bad_id);
        args.memory = Some(4096);
        assert!(matches!(
            update(&dry_json_ctx, &args).await.unwrap_err(),
            CliError::Config(_)
        ));
    }

    // Dry-run without restart (JSON + human)
    let mut args = minimal_update_args("srv_1");
    args.memory = Some(4096);
    args.cores = Some(4.0);
    update(&dry_json_ctx, &args).await.unwrap();
    update(&dry_human_ctx, &args).await.unwrap();

    // Dry-run with --restart and --restart --drain
    args.restart = true;
    update(&dry_json_ctx, &args).await.unwrap();
    args.drain = true;
    args.countdown = 45;
    update(&dry_human_ctx, &args).await.unwrap();
}

#[tokio::test]
async fn server_update_put_and_restart_wiremock() {
    init_test_output();
    let server = MockServer::start().await;

    let mut updated_srv = server_fixture("srv_1");
    updated_srv["memory"] = json!(4096);
    updated_srv["cores"] = json!(4.0);
    updated_srv["disk"] = json!(20480);

    Mock::given(method("PUT"))
        .and(path("/api/servers/srv_1"))
        .and(header("authorization", "Bearer stub-access-token"))
        .and(body_json(json!({
            "memory": 4096,
            "cores": 4.0,
            "disk": 20480,
            "environment": {
                "PAPER_ENV": "staging"
            }
        })))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(updated_srv.clone())),
        )
        .expect(4)
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/servers/srv_1/restart"))
        .and(header("authorization", "Bearer stub-access-token"))
        .and(body_json(json!({})))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({ "accepted": true }))),
        )
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/servers/srv_1/restart"))
        .and(header("authorization", "Bearer stub-access-token"))
        .and(body_json(json!({
            "gracefulDrain": true,
            "countdownSeconds": 45,
            "transferGroupId": "grp_lobby",
            "message": "Applying resources"
        })))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({ "accepted": true }))),
        )
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("PUT"))
        .and(path("/api/servers/srv%20missing%231"))
        .respond_with(ResponseTemplate::new(404).set_body_json(json!({
            "success": false,
            "error": { "code": "NOT_FOUND", "message": "Server not found" }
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

    let json_ctx = test_context(server.uri(), config_path.clone());
    let human_ctx = human_context(server.uri(), config_path.clone());

    let mut args = minimal_update_args("srv_1");
    args.memory = Some(4096);
    args.cores = Some(4.0);
    args.disk = Some(20480);
    args.env = vec!["PAPER_ENV=staging".to_string()];

    // Update only (JSON + human)
    update(&json_ctx, &args).await.unwrap();
    update(&human_ctx, &args).await.unwrap();

    // Update + simple restart (JSON)
    let mut restart_args = args.clone();
    restart_args.restart = true;
    update(&json_ctx, &restart_args).await.unwrap();

    // Update + graceful drain restart (human)
    let mut drain_args = args;
    drain_args.restart = true;
    drain_args.drain = true;
    drain_args.countdown = 45;
    drain_args.transfer_group = Some("grp_lobby".to_string());
    drain_args.message = Some("Applying resources".to_string());
    update(&human_ctx, &drain_args).await.unwrap();

    // URL-encoded ID + 404 propagation
    let mut missing_args = minimal_update_args("srv missing#1");
    missing_args.memory = Some(4096);
    assert!(matches!(
        update(&json_ctx, &missing_args).await.unwrap_err(),
        CliError::NotFound(_)
    ));

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn server_release_posts_to_release_endpoint() {
    init_test_output();
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/api/servers/srv_1/release"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(server_fixture("srv_1"))),
        )
        .expect(1)
        .mount(&server)
        .await;

    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");
    save_authenticated_config(&config_path, &server.uri(), AuthKind::Jwt, "tok_rel");
    let dry_ctx = dry_run_test_context(server.uri(), config_path.clone());
    super::release(&dry_ctx, "srv_1").await.unwrap();

    let ctx = test_context(server.uri(), config_path.clone());
    super::release(&ctx, "srv_1").await.unwrap();

    cleanup_config(config_path.as_path());
}
