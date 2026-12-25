use super::*;
use crate::cli::{GlobalArgs, McpArgs, McpCommands, McpConfigArgs, McpConfigClient, McpServeArgs};
use crate::commands::test_support::{
    cleanup_config, cli_user_fixture, init_test_output, job_fixture, node_fixture,
    save_authenticated_config, server_fixture, success_envelope, test_context,
};
use crate::config::AuthKind;
use serde_json::{json, Value};
use std::io::Cursor;
use tempfile::tempdir;
use tokio::sync::oneshot;
use wiremock::matchers::{body_json, header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

async fn run_session(
    context: &CommandContext,
    options: McpServerOptions,
    requests: &[&str],
) -> Vec<Value> {
    run_session_with_limit(context, options, requests, MAX_RPC_LINE_BYTES).await
}

async fn run_session_with_limit(
    context: &CommandContext,
    options: McpServerOptions,
    requests: &[&str],
    max_line_bytes: usize,
) -> Vec<Value> {
    let mut input = String::new();
    for line in requests {
        input.push_str(line);
        input.push('\n');
    }
    let reader = Cursor::new(input.into_bytes());
    let mut output = Vec::new();
    serve_with_io_and_shutdown(
        reader,
        &mut output,
        context,
        options,
        max_line_bytes,
        std::future::pending::<()>(),
    )
    .await
    .expect("mcp session should complete cleanly");

    let text = String::from_utf8(output).expect("mcp output must be valid UTF-8");
    text.lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str::<Value>(line).expect("each line must be valid JSON"))
        .collect()
}

fn rpc_request(id: i64, method: &str, params: Option<Value>) -> String {
    let mut obj = json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": method,
    });
    if let Some(p) = params {
        obj["params"] = p;
    }
    serde_json::to_string(&obj).unwrap()
}

fn tool_call_request(id: i64, name: &str, arguments: Value) -> String {
    rpc_request(
        id,
        "tools/call",
        Some(json!({
            "name": name,
            "arguments": arguments,
        })),
    )
}

fn parse_tool_json(resp: &Value) -> Value {
    assert_eq!(
        resp["result"]["isError"],
        json!(false),
        "unexpected tool error: {}",
        resp
    );
    let text = resp["result"]["content"][0]["text"]
        .as_str()
        .expect("tool content text must be a string");
    serde_json::from_str(text).expect("tool response text must be JSON")
}

fn group_fixture(id: &str) -> Value {
    json!({
        "id": id,
        "name": "Arenas",
        "description": "Minigame pool",
        "type": "game",
        "templateId": "tpl_1",
        "template": {
            "id": "tpl_1",
            "name": "Arena Base",
            "revision": 3,
            "fileCount": 12
        },
        "scaling": {
            "enabled": true,
            "minInstances": 1,
            "maxInstances": 4,
            "minNonEmpty": 1,
            "scaleUpThreshold": 75,
            "scaleDownThreshold": 25,
            "cooldownPeriod": 60
        },
        "serverConfig": { "memory": 2048, "maxPlayers": 20 },
        "playerDistribution": "balance",
        "status": "active",
        "servers": ["srv_1"],
        "mode": "dynamic",
        "createdAt": "2026-05-01T10:00:00Z"
    })
}

fn template_fixture(id: &str) -> Value {
    json!({
        "id": id,
        "name": "Lobby Base",
        "description": "Paper lobby template",
        "serverSoftware": "paper",
        "minecraftVersion": "1.21.4",
        "category": "lobby",
        "type": "java",
        "entryPointJar": "paper.jar",
        "totalSize": 1048576,
        "fileCount": 10,
        "revision": 2,
        "createdAt": "2026-05-01T10:00:00Z",
        "nodeSync": []
    })
}

#[test]
fn options_validation_and_clamping() {
    let default_opts = McpServerOptions::default();
    assert!(!default_opts.allow_mutations);
    assert_eq!(default_opts.max_log_lines, DEFAULT_MAX_LOG_LINES);
    assert_eq!(default_opts.max_file_bytes, DEFAULT_MAX_FILE_BYTES);

    let parent = McpServeArgs::default();
    let sub = McpServeArgs {
        allow_mutations: true,
        read_only: false,
        max_log_lines: Some(9_999),
        max_file_bytes: Some(9_999_999),
    };
    let merged = McpServerOptions::from_serve_args(&parent, Some(&sub)).unwrap();
    assert!(merged.allow_mutations);
    assert_eq!(merged.max_log_lines, MAX_LOG_LINES_CAP);
    assert_eq!(merged.max_file_bytes, MAX_FILE_BYTES_CAP);

    let conflict_parent = McpServeArgs {
        allow_mutations: true,
        ..Default::default()
    };
    let conflict_sub = McpServeArgs {
        read_only: true,
        ..Default::default()
    };
    assert!(McpServerOptions::from_serve_args(&conflict_parent, Some(&conflict_sub)).is_err());

    let zero_logs = McpServeArgs {
        max_log_lines: Some(0),
        ..Default::default()
    };
    assert!(McpServerOptions::from_serve_args(&zero_logs, None).is_err());

    let zero_bytes = McpServeArgs {
        max_file_bytes: Some(0),
        ..Default::default()
    };
    assert!(McpServerOptions::from_serve_args(&zero_bytes, None).is_err());
}

#[test]
fn config_snippet_generation_for_all_clients() {
    let generic = build_client_config(McpConfigClient::Generic, "aecli", false, None, None);
    assert_eq!(generic["mcpServers"]["aelion-cloud"]["command"], "aecli");
    assert_eq!(
        generic["mcpServers"]["aelion-cloud"]["args"],
        json!(["mcp", "serve"])
    );
    assert!(generic["mcpServers"]["aelion-cloud"].get("type").is_none());

    let claude = build_client_config(
        McpConfigClient::Claude,
        "/usr/local/bin/aecli",
        true,
        Some("prod"),
        Some("https://panel.example.com"),
    );
    assert_eq!(
        claude["mcpServers"]["aelion-cloud"]["command"],
        "/usr/local/bin/aecli"
    );
    assert_eq!(
        claude["mcpServers"]["aelion-cloud"]["args"],
        json!([
            "--profile",
            "prod",
            "--host",
            "https://panel.example.com",
            "mcp",
            "serve",
            "--allow-mutations"
        ])
    );

    let cursor = build_client_config(
        McpConfigClient::Cursor,
        "aecli",
        false,
        Some("staging"),
        None,
    );
    assert_eq!(cursor["mcpServers"]["aelion-cloud"]["type"], "stdio");
    assert_eq!(cursor["mcpServers"]["aelion-cloud"]["command"], "aecli");
    assert_eq!(
        cursor["mcpServers"]["aelion-cloud"]["args"],
        json!(["--profile", "staging", "mcp", "serve"])
    );

    let mut buf = Vec::new();
    write_pretty_json(&mut buf, &cursor).unwrap();
    let parsed: Value = serde_json::from_slice(&buf).unwrap();
    assert_eq!(parsed, cursor);

    assert_eq!(resolve_client_command(McpConfigClient::Generic), "aecli");
    assert_eq!(resolve_client_command(McpConfigClient::Cursor), "aecli");
    assert!(!resolve_client_command(McpConfigClient::Claude).is_empty());
}

#[tokio::test]
async fn run_dispatches_config_subcommand_cleanly() {
    init_test_output();
    let dir = tempdir().unwrap();
    let ctx = CommandContext::new(GlobalArgs {
        profile: Some("prod".to_string()),
        config: Some(dir.path().join("config.json")),
        ..Default::default()
    });
    let args = McpArgs {
        serve: McpServeArgs::default(),
        command: Some(McpCommands::Config(McpConfigArgs {
            client: McpConfigClient::Generic,
            allow_mutations: false,
        })),
    };
    run(&ctx, &args).await.unwrap();
}

#[test]
fn path_validation_and_sensitive_file_blocking() {
    assert_eq!(
        validate_server_file_path("server.properties", false).unwrap(),
        "server.properties"
    );
    assert_eq!(
        validate_server_file_path("/plugins/MyPlugin/config.yml", false).unwrap(),
        "plugins/MyPlugin/config.yml"
    );
    assert_eq!(validate_server_file_path("", true).unwrap(), "");
    assert!(validate_server_file_path("", false).is_err());
    assert!(validate_server_file_path("../secret.txt", false).is_err());
    assert!(validate_server_file_path("plugins/../server.properties", false).is_err());
    assert!(validate_server_file_path(r"plugins\..\secret.txt", false).is_err());
    assert!(validate_server_file_path("C:/windows/win.ini", false).is_err());
    assert!(validate_server_file_path("bad\npath.txt", false).is_err());

    assert!(is_blocked_secret_file(".aelion-aero.ae"));
    assert!(is_blocked_secret_file(".AELION-BRIDGE.AE"));
    assert!(is_blocked_secret_file("nested/.aelion-token.ae"));
    assert!(is_blocked_secret_file("plugins/AelionAero/aero.ae"));
    assert!(is_blocked_secret_file("plugins/aero.ae"));
    assert!(is_blocked_secret_file("plugins/deep/sub/AERO.AE"));
    assert!(!is_blocked_secret_file("server.properties"));
    assert!(!is_blocked_secret_file("plugins/AelionAero/config.yml"));
    assert!(!is_blocked_secret_file(""));
}

#[tokio::test]
async fn protocol_framing_negotiation_errors_and_shutdown() {
    init_test_output();
    let dir = tempdir().unwrap();
    let ctx = test_context(
        "http://127.0.0.1:1".to_string(),
        dir.path().join("config.json"),
    );

    let reqs = vec![
        "   ".to_string(),
        rpc_request(
            1,
            "initialize",
            Some(json!({ "protocolVersion": "2025-03-26" })),
        ),
        rpc_request(
            2,
            "initialize",
            Some(json!({ "protocolVersion": "2024-11-05" })),
        ),
        rpc_request(3, "initialize", None),
        json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }).to_string(),
        json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": 99 } })
            .to_string(),
        json!({ "jsonrpc": "2.0", "method": "notifications/custom" }).to_string(),
        rpc_request(4, "ping", None),
        "{not-json".to_string(),
        "[1, 2, 3]".to_string(),
        json!({ "jsonrpc": "2.0", "id": { "bad": true }, "method": "ping" }).to_string(),
        json!({ "jsonrpc": "1.0", "id": 5, "method": "ping" }).to_string(),
        json!({ "jsonrpc": "2.0", "id": 6, "method": "" }).to_string(),
        rpc_request(7, "does/not/exist", None),
        rpc_request(8, "tools/call", Some(json!("not-an-object"))),
        rpc_request(9, "tools/call", Some(json!({ "name": "" }))),
        rpc_request(
            10,
            "tools/call",
            Some(json!({ "name": "list_nodes", "arguments": "bad" })),
        ),
        rpc_request(11, "tools/call", Some(json!({ "name": "nonexistent_tool" }))),
        rpc_request(12, "resources/read", Some(json!({}))),
        rpc_request(
            13,
            "resources/read",
            Some(json!({ "uri": "aelion://unknown" })),
        ),
        rpc_request(14, "prompts/get", Some(json!("bad"))),
        rpc_request(15, "prompts/get", Some(json!({ "name": "" }))),
        rpc_request(16, "prompts/get", Some(json!({ "name": "unknown-prompt" }))),
        rpc_request(
            17,
            "prompts/get",
            Some(json!({ "name": "inspect-server", "arguments": {} })),
        ),
        rpc_request(
            18,
            "prompts/get",
            Some(json!({ "name": "inspect-server", "arguments": { "server_id": "../bad" } })),
        ),
    ];
    let req_refs: Vec<&str> = reqs.iter().map(String::as_str).collect();
    let responses = run_session(&ctx, McpServerOptions::default(), &req_refs).await;

    // Notifications produce zero responses -> exact count is 21.
    assert_eq!(responses.len(), 21);

    assert_eq!(responses[0]["id"], 1);
    assert_eq!(
        responses[0]["result"]["protocolVersion"],
        PROTOCOL_VERSION_LATEST
    );
    assert_eq!(responses[0]["result"]["serverInfo"]["name"], "aecli");
    assert_eq!(
        responses[0]["result"]["serverInfo"]["version"],
        env!("CARGO_PKG_VERSION")
    );
    assert_eq!(
        responses[0]["result"]["capabilities"]["tools"]["listChanged"],
        false
    );
    assert!(responses[0]["result"]["instructions"]
        .as_str()
        .unwrap()
        .contains("read-only"));

    assert_eq!(responses[1]["id"], 2);
    assert_eq!(
        responses[1]["result"]["protocolVersion"],
        PROTOCOL_VERSION_LEGACY
    );

    assert_eq!(responses[2]["id"], 3);
    assert_eq!(
        responses[2]["result"]["protocolVersion"],
        PROTOCOL_VERSION_LATEST
    );

    assert_eq!(responses[3]["id"], 4);
    assert_eq!(responses[3]["result"], json!({}));

    assert_eq!(responses[4]["error"]["code"], JSONRPC_PARSE_ERROR);
    assert_eq!(responses[5]["error"]["code"], JSONRPC_INVALID_REQUEST);
    assert_eq!(responses[6]["error"]["code"], JSONRPC_INVALID_REQUEST);
    assert_eq!(responses[7]["id"], 5);
    assert_eq!(responses[7]["error"]["code"], JSONRPC_INVALID_REQUEST);
    assert_eq!(responses[8]["id"], 6);
    assert_eq!(responses[8]["error"]["code"], JSONRPC_INVALID_REQUEST);
    assert_eq!(responses[9]["id"], 7);
    assert_eq!(responses[9]["error"]["code"], JSONRPC_METHOD_NOT_FOUND);
    assert_eq!(responses[10]["id"], 8);
    assert_eq!(responses[10]["error"]["code"], JSONRPC_INVALID_PARAMS);
    assert_eq!(responses[11]["id"], 9);
    assert_eq!(responses[11]["error"]["code"], JSONRPC_INVALID_PARAMS);
    assert_eq!(responses[12]["id"], 10);
    assert_eq!(responses[12]["error"]["code"], JSONRPC_INVALID_PARAMS);
    assert_eq!(responses[13]["id"], 11);
    assert_eq!(responses[13]["error"]["code"], JSONRPC_INVALID_PARAMS);
    assert_eq!(responses[14]["id"], 12);
    assert_eq!(responses[14]["error"]["code"], JSONRPC_INVALID_PARAMS);
    assert_eq!(responses[15]["id"], 13);
    assert_eq!(responses[15]["error"]["code"], JSONRPC_RESOURCE_NOT_FOUND);
    assert_eq!(responses[16]["id"], 14);
    assert_eq!(responses[16]["error"]["code"], JSONRPC_INVALID_PARAMS);
    assert_eq!(responses[17]["id"], 15);
    assert_eq!(responses[17]["error"]["code"], JSONRPC_INVALID_PARAMS);
    assert_eq!(responses[18]["id"], 16);
    assert_eq!(responses[18]["error"]["code"], JSONRPC_INVALID_PARAMS);
    assert_eq!(responses[19]["id"], 17);
    assert_eq!(responses[19]["error"]["code"], JSONRPC_INVALID_PARAMS);
    assert_eq!(responses[20]["id"], 18);
    assert_eq!(responses[20]["error"]["code"], JSONRPC_INVALID_PARAMS);

    // Oversized line rejection + invalid UTF-8 + recovery on subsequent valid line + no trailing newline
    let mut raw_bytes = Vec::new();
    raw_bytes.extend_from_slice(&vec![b'a'; 300]);
    raw_bytes.push(b'\n');
    raw_bytes.extend_from_slice(&[0xff, 0xfe, b'\r', b'\n']);
    raw_bytes.extend_from_slice(rpc_request(42, "ping", None).as_bytes());
    let mut out = Vec::new();
    serve_with_io_and_shutdown(
        Cursor::new(raw_bytes),
        &mut out,
        &ctx,
        McpServerOptions::default(),
        128,
        std::future::pending::<()>(),
    )
    .await
    .unwrap();
    let frames: Vec<Value> = String::from_utf8(out)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(frames.len(), 3);
    assert_eq!(frames[0]["error"]["code"], JSONRPC_INVALID_REQUEST);
    assert_eq!(frames[1]["error"]["code"], JSONRPC_PARSE_ERROR);
    assert_eq!(frames[2]["id"], 42);
    assert_eq!(frames[2]["result"], json!({}));

    // Oversized line ending at EOF without newline
    let mut out_eof = Vec::new();
    serve_with_io_and_shutdown(
        Cursor::new(vec![b'x'; 200]),
        &mut out_eof,
        &ctx,
        McpServerOptions::default(),
        64,
        std::future::pending::<()>(),
    )
    .await
    .unwrap();
    let eof_frame: Value = serde_json::from_slice(&out_eof).unwrap();
    assert_eq!(eof_frame["error"]["code"], JSONRPC_INVALID_REQUEST);

    // Clean shutdown on Ctrl+C / shutdown signal
    let (tx, rx) = oneshot::channel::<()>();
    let _ = tx.send(());
    let mut out_sig = Vec::new();
    let (client_io, _server_io) = tokio::io::duplex(64);
    serve_with_io_and_shutdown(
        BufReader::new(client_io),
        &mut out_sig,
        &ctx,
        McpServerOptions::default(),
        MAX_RPC_LINE_BYTES,
        async {
            let _ = rx.await;
        },
    )
    .await
    .unwrap();
    assert!(out_sig.is_empty());
}

#[tokio::test]
async fn read_only_mode_hides_and_blocks_mutating_tools() {
    init_test_output();
    let dir = tempdir().unwrap();
    let ctx = test_context(
        "http://127.0.0.1:1".to_string(),
        dir.path().join("config.json"),
    );

    let reqs = [
        rpc_request(1, "tools/list", None),
        tool_call_request(
            2,
            "server_power",
            json!({ "server_id": "srv_1", "action": "restart" }),
        ),
        tool_call_request(
            3,
            "server_command",
            json!({ "server_id": "srv_1", "command": "list" }),
        ),
        tool_call_request(
            4,
            "group_scale",
            json!({ "group_id": "grp_1", "min_instances": 1, "max_instances": 2 }),
        ),
        tool_call_request(5, "create_server_backup", json!({ "server_id": "srv_1" })),
    ];
    let refs: Vec<&str> = reqs.iter().map(String::as_str).collect();
    let responses = run_session(&ctx, McpServerOptions::default(), &refs).await;

    let tools = responses[0]["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 17);
    for tool in tools {
        let name = tool["name"].as_str().unwrap();
        assert!(!is_mutating_tool(name), "mutating tool leaked: {}", name);
        assert!(
            !name.contains("delete"),
            "destructive tool present: {}",
            name
        );
        assert_eq!(tool["annotations"]["readOnlyHint"], json!(true));
        assert_eq!(tool["annotations"]["destructiveHint"], json!(false));
    }

    for resp in &responses[1..=4] {
        assert_eq!(resp["result"]["isError"], json!(true));
        let msg = resp["result"]["content"][0]["text"].as_str().unwrap();
        assert!(msg.contains("read-only"));
        assert!(msg.contains("--allow-mutations"));
    }
}

#[tokio::test]
async fn all_read_only_tools_resources_and_prompts_via_wiremock() {
    init_test_output();
    let server = MockServer::start().await;
    let dir = tempdir().unwrap();
    let config_path = dir.path().join("config.json");
    save_authenticated_config(
        &config_path,
        &server.uri(),
        AuthKind::ApiKey,
        "ak_live_mcp_123",
    );
    let ctx = test_context(server.uri(), config_path.clone());

    Mock::given(method("GET"))
        .and(path("/api/health"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status": "ok",
            "timestamp": "2026-05-01T12:00:00Z"
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/auth/me"))
        .and(header("x-api-key", "ak_live_mcp_123"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(cli_user_fixture())),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/health/detailed"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "status": "ok",
                "uptime": 1200,
                "version": "2.0.0",
                "database": { "connected": true, "responseTime": 2 }
            }))),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/nodes"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(success_envelope(json!([node_fixture("node_1")]))),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/nodes/node_1"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(node_fixture("node_1"))),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/servers"))
        .and(query_param("type", "proxy"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(success_envelope(json!([server_fixture("proxy_1")]))),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/servers"))
        .and(query_param("nodeId", "node_1"))
        .and(query_param("groupId", "group_1"))
        .and(query_param("type", "paper"))
        .and(query_param("status", "online"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(success_envelope(json!([server_fixture("srv_1")]))),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/servers"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(success_envelope(json!([server_fixture("srv_1")]))),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/servers/srv_1"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(server_fixture("srv_1"))),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/servers/proxy_1"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(server_fixture("proxy_1"))),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/servers/proxy-relations"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!([
                { "parentId": "proxy_1", "childId": "srv_1", "parentName": "Velocity" }
            ]))),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/servers/proxy_1/proxy-children"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "children": [{
                    "id": "rel_1",
                    "parentId": "proxy_1",
                    "childId": "srv_1",
                    "role": "lobby",
                    "registryName": "lobby",
                    "address": "127.0.0.1:25565",
                    "childName": "Lobby",
                    "childStatus": "online",
                    "parentName": "Velocity",
                    "createdAt": "2026-05-01T10:00:00Z"
                }],
                "occupiedBackends": []
            }))),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/logs/system"))
        .and(query_param("limit", "50"))
        .and(query_param("serverId", "srv_1"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "logs": [{
                    "id": "log_1",
                    "source": "daemon",
                    "level": "info",
                    "message": "Server started",
                    "timestamp": "2026-05-01T12:00:00Z"
                }],
                "total": 1,
                "limit": 50,
                "offset": 0,
                "hasMore": false
            }))),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/groups"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(success_envelope(json!([group_fixture("grp_1")]))),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/groups/grp_1"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(group_fixture("grp_1"))),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/templates"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(success_envelope(json!([template_fixture("tpl_1")]))),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/templates/tpl_1"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(template_fixture("tpl_1"))),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/servers/srv_1/files"))
        .and(query_param("path", "plugins"))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_envelope(json!({
            "entries": [
                { "name": "config.yml", "path": "plugins/config.yml", "type": "file", "size": 64 }
            ]
        }))))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/servers/srv_1/files"))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_envelope(json!([
            { "name": "server.properties", "path": "server.properties", "type": "file", "size": 32 }
        ]))))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/servers/srv_1/files/content"))
        .and(query_param("path", "server.properties"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "path": "server.properties",
                "content": "motd=Aelion Cloud\nmax-players=20\n",
                "encoding": "utf-8",
                "size": 33
            }))),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/servers/srv_1/files/content"))
        .and(query_param("path", "big.log"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "path": "big.log",
                "content": "x".repeat(256),
                "encoding": "utf-8",
                "size": 256
            }))),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/plugins/aelion"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "packages": [{
                    "id": "aero",
                    "displayName": "Aelion Aero",
                    "availability": "available",
                    "defaultGithubRepo": "Aelion-Solutions/aelion-aero"
                }]
            }))),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/servers/srv_1/backups"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!([{
                "id": "bk_1",
                "snapshotId": "snap_1",
                "serverId": "srv_1",
                "size": 2048,
                "compressed": true,
                "status": "completed",
                "createdAt": "2026-05-01T10:00:00Z"
            }]))),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/logs/audit"))
        .and(query_param("limit", "100"))
        .and(query_param("offset", "0"))
        .and(query_param("resource", "servers"))
        .and(query_param("action", "start"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "logs": [{
                    "id": "aud_1",
                    "username": "cli",
                    "action": "start",
                    "resource": "servers",
                    "resourceId": "srv_1",
                    "timestamp": "2026-05-01T12:00:00Z"
                }],
                "total": 1,
                "limit": 100,
                "offset": 0,
                "hasMore": false
            }))),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/logs/audit"))
        .and(query_param("limit", "25"))
        .and(query_param("offset", "0"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "logs": [],
                "total": 0,
                "limit": 25,
                "offset": 0,
                "hasMore": false
            }))),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/jobs"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(success_envelope(json!([job_fixture("job_1")]))),
        )
        .mount(&server)
        .await;

    let options = McpServerOptions {
        allow_mutations: false,
        max_log_lines: 50,
        max_file_bytes: 128,
    };

    let reqs = vec![
        tool_call_request(1, "health_check", json!({})),
        tool_call_request(2, "list_nodes", json!({})),
        tool_call_request(3, "get_node", json!({ "node_id": "node_1" })),
        tool_call_request(4, "list_servers", json!({})),
        tool_call_request(
            5,
            "list_servers",
            json!({ "node_id": "node_1", "group_id": "group_1", "type": "paper", "status": "online" }),
        ),
        tool_call_request(6, "get_server", json!({ "server_id": "srv_1" })),
        // Clamped from 500 -> max_log_lines (50)
        tool_call_request(
            7,
            "get_server_logs",
            json!({ "server_id": "srv_1", "lines": 500 }),
        ),
        tool_call_request(8, "list_groups", json!({})),
        tool_call_request(9, "get_group", json!({ "group_id": "grp_1" })),
        tool_call_request(10, "list_templates", json!({})),
        tool_call_request(11, "get_template", json!({ "template_id": "tpl_1" })),
        tool_call_request(12, "list_server_files", json!({ "server_id": "srv_1" })),
        tool_call_request(
            13,
            "list_server_files",
            json!({ "server_id": "srv_1", "path": "plugins" }),
        ),
        tool_call_request(
            14,
            "read_server_file",
            json!({ "server_id": "srv_1", "path": "server.properties" }),
        ),
        // Security rejections on read_server_file
        tool_call_request(
            15,
            "read_server_file",
            json!({ "server_id": "srv_1", "path": "../etc/passwd" }),
        ),
        tool_call_request(
            16,
            "read_server_file",
            json!({ "server_id": "srv_1", "path": ".aelion-aero.ae" }),
        ),
        tool_call_request(
            17,
            "read_server_file",
            json!({ "server_id": "srv_1", "path": "plugins/AelionAero/aero.ae" }),
        ),
        tool_call_request(
            18,
            "read_server_file",
            json!({ "server_id": "srv_1", "path": "big.log" }),
        ),
        tool_call_request(19, "list_plugins", json!({})),
        tool_call_request(20, "list_aero_proxies", json!({})),
        tool_call_request(21, "list_aero_proxies", json!({ "proxy_id": "proxy_1" })),
        tool_call_request(22, "list_server_backups", json!({ "server_id": "srv_1" })),
        tool_call_request(
            23,
            "list_audit_logs",
            json!({ "limit": 999, "resource": "servers", "action": "start" }),
        ),
        tool_call_request(24, "list_jobs", json!({})),
        // Resources
        rpc_request(25, "resources/list", None),
        rpc_request(
            26,
            "resources/read",
            Some(json!({ "uri": "aelion://health" })),
        ),
        rpc_request(
            27,
            "resources/read",
            Some(json!({ "uri": "aelion://nodes" })),
        ),
        rpc_request(
            28,
            "resources/read",
            Some(json!({ "uri": "aelion://servers" })),
        ),
        rpc_request(
            29,
            "resources/read",
            Some(json!({ "uri": "aelion://groups" })),
        ),
        rpc_request(
            30,
            "resources/read",
            Some(json!({ "uri": "aelion://templates" })),
        ),
        rpc_request(
            31,
            "resources/read",
            Some(json!({ "uri": "aelion://audit/recent" })),
        ),
        // Prompts
        rpc_request(32, "prompts/list", None),
        rpc_request(33, "prompts/get", Some(json!({ "name": "triage-fleet" }))),
        rpc_request(
            34,
            "prompts/get",
            Some(json!({ "name": "inspect-server", "arguments": { "server_id": "srv_1" } })),
        ),
        rpc_request(
            35,
            "prompts/get",
            Some(json!({ "name": "capacity-review" })),
        ),
        rpc_request(
            36,
            "prompts/get",
            Some(json!({ "name": "proxy-sync-check" })),
        ),
    ];
    let refs: Vec<&str> = reqs.iter().map(String::as_str).collect();
    let resps = run_session(&ctx, options, &refs).await;
    assert_eq!(resps.len(), 36);

    let health = parse_tool_json(&resps[0]);
    assert_eq!(health["health"]["status"], "ok");
    assert_eq!(health["auth"]["authenticated"], true);
    assert_eq!(health["auth"]["valid"], true);
    assert_eq!(health["auth"]["method"], "api_key");
    assert_eq!(health["detailedHealth"]["version"], "2.0.0");

    assert_eq!(parse_tool_json(&resps[1])[0]["id"], "node_1");
    assert_eq!(parse_tool_json(&resps[2])["id"], "node_1");
    assert_eq!(parse_tool_json(&resps[3])[0]["id"], "srv_1");
    assert_eq!(parse_tool_json(&resps[4])[0]["id"], "srv_1");
    assert_eq!(parse_tool_json(&resps[5])["id"], "srv_1");
    assert_eq!(parse_tool_json(&resps[6])["logs"][0]["id"], "log_1");
    assert_eq!(parse_tool_json(&resps[7])[0]["id"], "grp_1");
    assert_eq!(parse_tool_json(&resps[8])["id"], "grp_1");
    assert_eq!(parse_tool_json(&resps[9])[0]["id"], "tpl_1");
    assert_eq!(parse_tool_json(&resps[10])["id"], "tpl_1");
    assert_eq!(parse_tool_json(&resps[11])["path"], "/");
    assert_eq!(parse_tool_json(&resps[12])["path"], "plugins");
    assert!(parse_tool_json(&resps[13])["content"]
        .as_str()
        .unwrap()
        .contains("motd=Aelion Cloud"));

    // Security rejections
    assert_eq!(resps[14]["result"]["isError"], json!(true));
    assert!(resps[14]["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains(".."));
    assert_eq!(resps[15]["result"]["isError"], json!(true));
    assert!(resps[15]["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("blocked"));
    assert_eq!(resps[16]["result"]["isError"], json!(true));
    assert!(resps[16]["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("blocked"));
    assert_eq!(resps[17]["result"]["isError"], json!(true));
    assert!(resps[17]["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("max_file_bytes"));

    assert_eq!(parse_tool_json(&resps[18])["packages"][0]["id"], "aero");
    assert_eq!(parse_tool_json(&resps[19])["proxies"][0]["id"], "proxy_1");
    assert_eq!(
        parse_tool_json(&resps[19])["relations"][0]["childId"],
        "srv_1"
    );
    assert_eq!(
        parse_tool_json(&resps[20])["children"][0]["childId"],
        "srv_1"
    );
    assert_eq!(parse_tool_json(&resps[21])[0]["snapshotId"], "snap_1");
    assert_eq!(parse_tool_json(&resps[22])["logs"][0]["id"], "aud_1");
    assert_eq!(parse_tool_json(&resps[23])[0]["id"], "job_1");

    // Resources
    assert_eq!(
        resps[24]["result"]["resources"].as_array().unwrap().len(),
        6
    );
    for resp in &resps[25..=30] {
        let content = &resp["result"]["contents"][0];
        assert_eq!(content["mimeType"], "application/json");
        let parsed: Value = serde_json::from_str(content["text"].as_str().unwrap()).unwrap();
        assert!(!parsed.is_null());
    }

    // Prompts
    assert_eq!(resps[31]["result"]["prompts"].as_array().unwrap().len(), 4);
    for resp in &resps[32..=35] {
        let text = resp["result"]["messages"][0]["content"]["text"]
            .as_str()
            .unwrap();
        assert!(!text.is_empty());
    }
    assert!(resps[33]["result"]["messages"][0]["content"]["text"]
        .as_str()
        .unwrap()
        .contains("srv_1"));

    cleanup_config(&config_path);
}

#[tokio::test]
async fn mutating_tools_and_validations_via_wiremock() {
    init_test_output();
    let server = MockServer::start().await;
    let dir = tempdir().unwrap();
    let api_cfg = dir.path().join("api_config.json");
    save_authenticated_config(&api_cfg, &server.uri(), AuthKind::ApiKey, "ak_live_mut_999");
    let api_ctx = test_context(server.uri(), api_cfg.clone());

    Mock::given(method("POST"))
        .and(path("/api/servers/srv_1/restart"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "message": "Server restarting"
            }))),
        )
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/servers/srv_1/command"))
        .and(body_json(json!({ "command": "say hello" })))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "success": true,
                "command": "say hello"
            }))),
        )
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/servers/srv_1/command"))
        .and(body_json(json!({ "command": "fail-cmd" })))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "success": false,
                "error": "server offline"
            }))),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/groups/grp_1"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(group_fixture("grp_1"))),
        )
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path("/api/groups/grp_1"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "id": "grp_1",
                "name": "Arenas",
                "type": "game",
                "templateId": "tpl_1",
                "scaling": {
                    "enabled": false,
                    "minInstances": 2,
                    "maxInstances": 6,
                    "minNonEmpty": 1
                },
                "serverConfig": {},
                "playerDistribution": "balance",
                "status": "active",
                "servers": [],
                "mode": "dynamic",
                "createdAt": "2026-05-01T10:00:00Z"
            }))),
        )
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/servers/srv_1/backups"))
        .respond_with(
            ResponseTemplate::new(201).set_body_json(success_envelope(json!({
                "id": "snap_new_1",
                "status": "completed"
            }))),
        )
        .mount(&server)
        .await;

    let mut_opts = McpServerOptions {
        allow_mutations: true,
        ..Default::default()
    };

    let reqs = vec![
        rpc_request(
            1,
            "initialize",
            Some(json!({ "protocolVersion": "2025-03-26" })),
        ),
        rpc_request(2, "tools/list", None),
        tool_call_request(
            3,
            "server_power",
            json!({ "server_id": "srv_1", "action": "restart" }),
        ),
        tool_call_request(
            4,
            "server_power",
            json!({ "server_id": "srv_1", "action": "delete" }),
        ),
        tool_call_request(
            5,
            "server_command",
            json!({ "server_id": "srv_1", "command": "say hello" }),
        ),
        tool_call_request(
            6,
            "server_command",
            json!({ "server_id": "srv_1", "command": "fail-cmd" }),
        ),
        tool_call_request(
            7,
            "server_command",
            json!({ "server_id": "srv_1", "command": "say hi\nstop" }),
        ),
        tool_call_request(
            8,
            "server_command",
            json!({ "server_id": "srv_1", "command": "   " }),
        ),
        tool_call_request(
            9,
            "server_command",
            json!({ "server_id": "srv_1", "command": "a".repeat(MAX_CONSOLE_COMMAND_LEN + 1) }),
        ),
        tool_call_request(
            10,
            "group_scale",
            json!({ "group_id": "grp_1", "min_instances": 2, "max_instances": 6, "enabled": false }),
        ),
        tool_call_request(
            11,
            "group_scale",
            json!({ "group_id": "grp_1", "min_instances": 5, "max_instances": 2 }),
        ),
        tool_call_request(
            12,
            "group_scale",
            json!({ "group_id": "grp_1", "min_instances": -1, "max_instances": 2 }),
        ),
        tool_call_request(
            13,
            "create_server_backup",
            json!({ "server_id": "srv_1", "name": "pre-upgrade" }),
        ),
        tool_call_request(
            14,
            "create_server_backup",
            json!({ "server_id": "srv_1", "name": "   " }),
        ),
        tool_call_request(
            15,
            "create_server_backup",
            json!({ "server_id": "srv_1", "name": "bad\nname" }),
        ),
        tool_call_request(
            16,
            "create_server_backup",
            json!({ "server_id": "srv_1", "name": "n".repeat(MAX_BACKUP_NAME_LEN + 1) }),
        ),
        tool_call_request(
            17,
            "create_server_backup",
            json!({ "server_id": "srv_1", "name": 123 }),
        ),
    ];
    let refs: Vec<&str> = reqs.iter().map(String::as_str).collect();
    let resps = run_session(&api_ctx, mut_opts, &refs).await;

    assert!(resps[0]["result"]["instructions"]
        .as_str()
        .unwrap()
        .contains("--allow-mutations"));
    assert_eq!(resps[1]["result"]["tools"].as_array().unwrap().len(), 21);

    assert_eq!(parse_tool_json(&resps[2])["action"], "restart");
    assert_eq!(resps[3]["result"]["isError"], json!(true));
    assert_eq!(parse_tool_json(&resps[4])["success"], true);
    assert_eq!(resps[5]["result"]["isError"], json!(true));
    assert_eq!(resps[6]["result"]["isError"], json!(true));
    assert_eq!(resps[7]["result"]["isError"], json!(true));
    assert_eq!(resps[8]["result"]["isError"], json!(true));
    assert_eq!(parse_tool_json(&resps[9])["scaling"]["minInstances"], 2);
    assert_eq!(parse_tool_json(&resps[9])["scaling"]["maxInstances"], 6);
    assert_eq!(resps[10]["result"]["isError"], json!(true));
    assert_eq!(resps[11]["result"]["isError"], json!(true));
    assert_eq!(parse_tool_json(&resps[12])["name"], "pre-upgrade");
    assert_eq!(parse_tool_json(&resps[12])["backup"]["id"], "snap_new_1");
    assert_eq!(resps[13]["result"]["isError"], json!(true));
    assert_eq!(resps[14]["result"]["isError"], json!(true));
    assert_eq!(resps[15]["result"]["isError"], json!(true));
    assert_eq!(resps[16]["result"]["isError"], json!(true));

    // JWT auth path for health_check & server_command (Connect-RPC)
    let jwt_cfg = dir.path().join("jwt_config.json");
    save_authenticated_config(&jwt_cfg, &server.uri(), AuthKind::Jwt, "jwt_token_value");
    let jwt_ctx = test_context(server.uri(), jwt_cfg.clone());
    Mock::given(method("GET"))
        .and(path("/api/health"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status": "ok",
            "timestamp": "2026-05-01T12:00:00Z"
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/auth/me"))
        .and(header("authorization", "Bearer jwt_token_value"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(cli_user_fixture())),
        )
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/rpc/aelion.cloud.v2.PanelService/SendConsoleCommand"))
        .and(body_json(json!({ "serverId": "srv_1", "command": "tps" })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "success": true })))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/rpc/aelion.cloud.v2.PanelService/SendConsoleCommand"))
        .and(body_json(
            json!({ "serverId": "srv_1", "command": "bad-rpc" }),
        ))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "success": false, "error": "denied" })),
        )
        .mount(&server)
        .await;

    let jwt_reqs = [
        tool_call_request(1, "health_check", json!({})),
        tool_call_request(
            2,
            "server_command",
            json!({ "server_id": "srv_1", "command": "tps" }),
        ),
        tool_call_request(
            3,
            "server_command",
            json!({ "server_id": "srv_1", "command": "bad-rpc" }),
        ),
        tool_call_request(
            4,
            "group_scale",
            json!({ "group_id": "grp_1", "min_instances": "bad", "max_instances": 2 }),
        ),
    ];
    let jwt_refs: Vec<&str> = jwt_reqs.iter().map(String::as_str).collect();
    let jwt_resps = run_session(&jwt_ctx, mut_opts, &jwt_refs).await;
    assert_eq!(parse_tool_json(&jwt_resps[0])["auth"]["method"], "jwt");
    assert_eq!(parse_tool_json(&jwt_resps[1])["success"], true);
    assert_eq!(jwt_resps[2]["result"]["isError"], json!(true));
    assert_eq!(jwt_resps[3]["result"]["isError"], json!(true));

    cleanup_config(&api_cfg);
    cleanup_config(&jwt_cfg);
}

#[tokio::test]
async fn secret_redaction_and_edge_cases() {
    init_test_output();
    let server = MockServer::start().await;
    let dir = tempdir().unwrap();

    // Unauthenticated health_check succeeds with auth.authenticated = false
    Mock::given(method("GET"))
        .and(path("/api/health"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status": "ok",
            "timestamp": "2026-05-01T12:00:00Z"
        })))
        .mount(&server)
        .await;
    let unauth_ctx = test_context(server.uri(), dir.path().join("unauth.json"));
    let unauth_resps = run_session(
        &unauth_ctx,
        McpServerOptions::default(),
        &[
            &tool_call_request(1, "health_check", json!({})),
            &rpc_request(
                2,
                "resources/read",
                Some(json!({ "uri": "aelion://nodes" })),
            ),
        ],
    )
    .await;
    let unauth_health = parse_tool_json(&unauth_resps[0]);
    assert_eq!(unauth_health["auth"]["authenticated"], false);
    assert_eq!(unauth_health["auth"]["method"], "none");
    assert_eq!(unauth_resps[1]["error"]["code"], JSONRPC_INTERNAL_ERROR);

    // Authenticated request whose backend error echoes secret token & Bearer header
    let secret_key = "ak_ultra_secret_token_987654";
    let cfg_path = dir.path().join("redact.json");
    save_authenticated_config(&cfg_path, &server.uri(), AuthKind::ApiKey, secret_key);
    let auth_ctx = test_context(server.uri(), cfg_path.clone());

    Mock::given(method("GET"))
        .and(path("/api/auth/me"))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({
            "success": false,
            "error": {
                "code": "UNAUTHORIZED",
                "message": format!("Rejected key {} with Bearer tok_secret_abc", secret_key)
            }
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/nodes"))
        .respond_with(ResponseTemplate::new(500).set_body_json(json!({
            "success": false,
            "error": {
                "code": "INTERNAL",
                "message": format!("Upstream error for {} ?api_key=leak_val", secret_key)
            }
        })))
        .mount(&server)
        .await;

    let resps = run_session(
        &auth_ctx,
        McpServerOptions::default(),
        &[
            &tool_call_request(1, "health_check", json!({})),
            &tool_call_request(2, "list_nodes", json!({})),
            &tool_call_request(3, "get_node", json!({ "node_id": "" })),
            &tool_call_request(4, "get_node", json!({})),
            &tool_call_request(5, "list_servers", json!({ "node_id": 123 })),
            &tool_call_request(
                6,
                "get_server_logs",
                json!({ "server_id": "srv_1", "lines": "bad" }),
            ),
            &tool_call_request(
                7,
                "group_scale",
                json!({ "group_id": "grp_1", "min_instances": "bad", "max_instances": 2 }),
            ),
            &tool_call_request(
                8,
                "list_server_files",
                json!({ "server_id": "srv_1", "path": "   " }),
            ),
        ],
    )
    .await;

    let h = parse_tool_json(&resps[0]);
    assert_eq!(h["auth"]["valid"], false);
    let auth_err = h["auth"]["error"].as_str().unwrap();
    assert!(!auth_err.contains(secret_key));
    assert!(!auth_err.contains("tok_secret_abc"));
    assert!(auth_err.contains("[REDACTED]"));

    assert_eq!(resps[1]["result"]["isError"], json!(true));
    let node_err = resps[1]["result"]["content"][0]["text"].as_str().unwrap();
    assert!(!node_err.contains(secret_key));
    assert!(!node_err.contains("leak_val"));
    assert!(node_err.contains("[REDACTED]"));

    for resp in &resps[2..=7] {
        assert_eq!(resp["result"]["isError"], json!(true));
    }

    // Clamp & parser helpers edge cases
    assert_eq!(clamp_i64_to_usize(None, 25, 1, 100), 25);
    assert_eq!(clamp_i64_to_usize(Some(-5), 25, 1, 100), 1);
    assert_eq!(clamp_i64_to_usize(Some(500), 25, 1, 100), 100);
    assert_eq!(clamp_i64_to_usize(Some(42), 25, 1, 100), 42);
    assert!(parse_server_file_entries(json!({})).unwrap().is_empty());
    assert!(optional_bool_arg(&Map::new(), "enabled").unwrap().is_none());
    let mut bad_bool = Map::new();
    bad_bool.insert("enabled".to_string(), json!("yes"));
    assert!(optional_bool_arg(&bad_bool, "enabled").is_err());

    cleanup_config(&cfg_path);
}
