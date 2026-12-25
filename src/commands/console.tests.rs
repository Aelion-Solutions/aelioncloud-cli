use super::{attach_with_io, run_attach_loop, ConsoleEventStream, OPEN_CONSOLE_PROCEDURE};
use crate::api::{encode_connect_frame, ApiClient, CONNECT_FLAG_END_STREAM};
use crate::cli::{CommandContext, ConsoleAttachArgs, GlobalArgs};
use crate::commands::test_support::{
    cleanup_config, init_test_output, save_authenticated_config, success_envelope, test_context,
};
use crate::config::AuthKind;
use crate::error::{CliError, Result};
use crate::types::ConsoleEvent;
use serde_json::{json, Value};
use std::io::Cursor;
use std::path::PathBuf;
use tempfile::tempdir;
use wiremock::matchers::{body_bytes, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

struct PendingConsoleStream;

impl ConsoleEventStream for PendingConsoleStream {
    async fn next_event(&mut self) -> Result<Option<ConsoleEvent>> {
        std::future::pending::<Result<Option<ConsoleEvent>>>().await
    }
}

fn human_context(host: String, config_path: PathBuf) -> CommandContext {
    CommandContext::new(GlobalArgs {
        host: Some(host),
        config: Some(config_path),
        json: false,
        quiet: false,
        no_color: true,
        ..Default::default()
    })
}

fn frame_msg(value: &Value) -> Vec<u8> {
    encode_connect_frame(value).unwrap()
}

fn frame_end(value: &Value) -> Vec<u8> {
    let payload = serde_json::to_vec(value).unwrap();
    let mut out = Vec::with_capacity(5 + payload.len());
    out.push(CONNECT_FLAG_END_STREAM);
    out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    out.extend_from_slice(&payload);
    out
}

#[tokio::test]
async fn attach_streams_history_live_lines_and_respects_lines_limit_in_human_and_json_modes() {
    init_test_output();

    let mock_server = MockServer::start().await;
    let mut stream_body = Vec::new();
    stream_body.extend_from_slice(&frame_msg(&json!({
        "history": {
            "lines": [
                {"serverId": "srv_1", "timestamp": "2026-05-01T12:00:00Z", "type": "CONSOLE_LINE_STDOUT", "content": "old line 1"},
                {"serverId": "srv_1", "timestamp": "2026-05-01T12:00:01Z", "type": "CONSOLE_LINE_STDERR", "content": "old err 2"},
                {"serverId": "srv_1", "timestamp": "2026-05-01T12:00:02Z", "type": "CONSOLE_LINE_SYSTEM", "content": "old sys 3"}
            ]
        }
    })));
    stream_body.extend_from_slice(&frame_msg(&json!({
        "line": {"serverId": "srv_1", "timestamp": "2026-05-01T12:00:03Z", "type": "CONSOLE_LINE_COMMAND", "content": "> list"}
    })));
    stream_body.extend_from_slice(&frame_msg(&json!({
        "line": {"serverId": "srv_1", "timestamp": "2026-05-01T12:00:04Z", "type": 1, "content": "There are 2 players online"}
    })));
    stream_body.extend_from_slice(&frame_end(&json!({})));

    let expected_req = frame_msg(&json!({"serverId": "srv_1"}));
    Mock::given(method("POST"))
        .and(path(OPEN_CONSOLE_PROCEDURE))
        .and(header("content-type", "application/connect+json"))
        .and(header("connect-protocol-version", "1"))
        .and(header("x-api-key", "ael_console_key"))
        .and(body_bytes(expected_req))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "application/connect+json")
                .set_body_bytes(stream_body),
        )
        .expect(3)
        .mount(&mock_server)
        .await;

    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");
    save_authenticated_config(
        config_path.as_path(),
        &mock_server.uri(),
        AuthKind::ApiKey,
        "ael_console_key",
    );

    // 1. Human mode with --lines 2 and --read-only
    let human_ctx = human_context(mock_server.uri(), config_path.clone());
    let mut human_out = Vec::new();
    attach_with_io::<tokio::io::Empty, _>(
        &human_ctx,
        &ConsoleAttachArgs {
            id: " srv_1 ".to_string(),
            read_only: true,
            lines: Some(2),
        },
        None,
        &mut human_out,
    )
    .await
    .unwrap();
    let human_str = String::from_utf8(human_out).unwrap();
    assert!(!human_str.contains("old line 1"));
    assert!(human_str.contains("old err 2"));
    assert!(human_str.contains("old sys 3"));
    assert!(human_str.contains("> list"));
    assert!(human_str.contains("There are 2 players online"));

    // 2. JSON NDJSON mode with --lines 0 (hide history)
    let json_ctx = test_context(mock_server.uri(), config_path.clone());
    let mut json_out = Vec::new();
    attach_with_io::<tokio::io::Empty, _>(
        &json_ctx,
        &ConsoleAttachArgs {
            id: "srv_1".to_string(),
            read_only: true,
            lines: Some(0),
        },
        None,
        &mut json_out,
    )
    .await
    .unwrap();
    let json_lines: Vec<Value> = String::from_utf8(json_out)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(json_lines.len(), 2);
    assert_eq!(json_lines[0]["type"], "command");
    assert_eq!(json_lines[0]["content"], "> list");
    assert_eq!(json_lines[1]["type"], "stdout");

    // 3. Closed stdin (EOF) continues reading stream until completion
    let mut eof_out = Vec::new();
    attach_with_io(
        &json_ctx,
        &ConsoleAttachArgs {
            id: "srv_1".to_string(),
            read_only: false,
            lines: None,
        },
        Some(tokio::io::BufReader::new(Cursor::new(Vec::<u8>::new()))),
        &mut eof_out,
    )
    .await
    .unwrap();
    let all_lines: Vec<&str> = std::str::from_utf8(&eof_out).unwrap().lines().collect();
    assert_eq!(all_lines.len(), 5);

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn attach_sends_stdin_commands_handles_command_errors_and_detaches_cleanly() {
    init_test_output();

    let mock_server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/api/servers/srv_1/command"))
        .and(wiremock::matchers::body_json(json!({"command": "list"})))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "success": true,
                "command": "list"
            }))),
        )
        .expect(2)
        .mount(&mock_server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/servers/srv_1/command"))
        .and(wiremock::matchers::body_json(json!({"command": "bad"})))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "success": false,
                "error": "Node not connected"
            }))),
        )
        .expect(2)
        .mount(&mock_server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/servers/srv_1/command"))
        .and(wiremock::matchers::body_json(json!({"command": "boom"})))
        .respond_with(ResponseTemplate::new(502).set_body_json(json!({
            "success": false,
            "error": { "code": "COMMAND_FAILED", "message": "Daemon offline" }
        })))
        .expect(1)
        .mount(&mock_server)
        .await;

    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");
    save_authenticated_config(
        config_path.as_path(),
        &mock_server.uri(),
        AuthKind::Jwt,
        "jwt-console-token",
    );

    let json_ctx = test_context(mock_server.uri(), config_path.clone());
    let client = ApiClient::new(json_ctx.require_auth().unwrap());
    let input = b"\n   \nlist\nbad\nboom\n:detach\nignored\n".to_vec();
    let mut out = Vec::new();
    run_attach_loop(
        &json_ctx,
        &client,
        "srv_1",
        "srv_1",
        &ConsoleAttachArgs {
            id: "srv_1".to_string(),
            read_only: false,
            lines: None,
        },
        PendingConsoleStream,
        Some(tokio::io::BufReader::new(Cursor::new(input))),
        &mut out,
    )
    .await
    .unwrap();

    let rendered = String::from_utf8(out).unwrap();
    assert!(rendered.contains("Node not connected"));
    assert!(rendered.contains("Daemon offline"));
    assert!(rendered.contains("commandError"));

    // Human mode interactive command + error warning + :detach
    let human_ctx = human_context(mock_server.uri(), config_path.clone());
    let human_input = b"list\nbad\n:detach\n".to_vec();
    let mut human_out = Vec::new();
    run_attach_loop(
        &human_ctx,
        &client,
        "srv_1",
        "srv_1",
        &ConsoleAttachArgs {
            id: "srv_1".to_string(),
            read_only: false,
            lines: None,
        },
        PendingConsoleStream,
        Some(tokio::io::BufReader::new(Cursor::new(human_input))),
        &mut human_out,
    )
    .await
    .unwrap();

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn attach_surfaces_stream_error_events_and_end_stream_errors() {
    init_test_output();

    let cases = [
        ("FORBIDDEN", "Operator access required", "forbidden"),
        ("NOT_FOUND", "Server missing", "not_found"),
        ("UNAUTHENTICATED", "Expired", "auth"),
        ("INTERNAL", "", "api"),
    ];

    for (code, message, expected_kind) in cases {
        let mock_server = MockServer::start().await;
        let mut body = Vec::new();
        body.extend_from_slice(&frame_msg(&json!({
            "error": {"code": code, "message": message}
        })));
        body.extend_from_slice(&frame_end(&json!({})));

        Mock::given(method("POST"))
            .and(path(OPEN_CONSOLE_PROCEDURE))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(body))
            .mount(&mock_server)
            .await;

        let temp_dir = tempdir().unwrap();
        let config_path = temp_dir.path().join("config.json");
        save_authenticated_config(
            config_path.as_path(),
            &mock_server.uri(),
            AuthKind::Jwt,
            "tok",
        );

        let ctx = test_context(mock_server.uri(), config_path.clone());
        let mut out = Vec::new();
        let err = attach_with_io::<tokio::io::Empty, _>(
            &ctx,
            &ConsoleAttachArgs {
                id: "srv_1".to_string(),
                read_only: true,
                lines: None,
            },
            None,
            &mut out,
        )
        .await
        .unwrap_err();
        assert_eq!(err.kind(), expected_kind);
        cleanup_config(config_path.as_path());
    }

    // EndStream error frame
    let mock_server = MockServer::start().await;
    let body = frame_end(&json!({
        "error": {"code": "permission_denied", "message": "Missing servers.console"}
    }));
    Mock::given(method("POST"))
        .and(path(OPEN_CONSOLE_PROCEDURE))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(body))
        .mount(&mock_server)
        .await;

    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");
    save_authenticated_config(
        config_path.as_path(),
        &mock_server.uri(),
        AuthKind::ApiKey,
        "ael_key",
    );
    let ctx = test_context(mock_server.uri(), config_path.clone());
    let mut out = Vec::new();
    let err = attach_with_io::<tokio::io::Empty, _>(
        &ctx,
        &ConsoleAttachArgs {
            id: "srv_1".to_string(),
            read_only: true,
            lines: None,
        },
        None,
        &mut out,
    )
    .await
    .unwrap_err();
    assert!(matches!(err, CliError::Forbidden(_)));
    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn attach_rejects_invalid_ids_and_missing_auth_before_http() {
    init_test_output();

    let dir = tempdir().unwrap();
    let ctx = test_context(
        "http://127.0.0.1:3001".to_string(),
        dir.path().join("config.json"),
    );

    for invalid in ["", "   ", ".", "..", "a/b", "srv\n1", "srv\r1", "srv\0null"] {
        let mut out = Vec::new();
        let err = attach_with_io::<tokio::io::Empty, _>(
            &ctx,
            &ConsoleAttachArgs {
                id: invalid.to_string(),
                read_only: true,
                lines: None,
            },
            None,
            &mut out,
        )
        .await
        .unwrap_err();
        assert!(
            matches!(err, CliError::Config(_)),
            "expected Config error for {invalid:?}, got {err:?}"
        );
    }

    let mut out = Vec::new();
    let auth_err = attach_with_io::<tokio::io::Empty, _>(
        &ctx,
        &ConsoleAttachArgs {
            id: "srv_1".to_string(),
            read_only: true,
            lines: None,
        },
        None,
        &mut out,
    )
    .await
    .unwrap_err();
    assert!(matches!(auth_err, CliError::Auth(_)));
}
