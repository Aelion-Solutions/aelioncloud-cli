use super::{kick, players, rotate_tokens, transfer};
use crate::cli::{AeroTransferArgs, CommandContext, GlobalArgs};
use crate::commands::test_support::{
    cleanup_config, dry_run_test_context, init_test_output, save_authenticated_config,
    success_envelope, test_context,
};
use crate::config::AuthKind;
use crate::error::CliError;
use serde_json::json;
use std::path::PathBuf;
use tempfile::tempdir;
use wiremock::matchers::{body_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn table_context(host: String, config_path: PathBuf) -> CommandContext {
    CommandContext::new(GlobalArgs {
        host: Some(host),
        config: Some(config_path),
        json: false,
        quiet: true,
        no_color: true,
        ..Default::default()
    })
}

fn empty_transfer_args(server_id: &str, uuid: &str) -> AeroTransferArgs {
    AeroTransferArgs {
        server_id: server_id.to_string(),
        uuid: uuid.to_string(),
        proxy_server: None,
        server: None,
        server_name: None,
        group: None,
        group_name: None,
    }
}

#[tokio::test]
async fn aero_commands_hit_expected_routes() {
    init_test_output();
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/api/servers/srv_1/aero/players"))
        .and(header("x-api-key", "ael_test_key"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "players": [{"uuid": "00000000-0000-0000-0000-000000000001", "name": "Steve"}]
            }))),
        )
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/servers/srv_1/aero/players/kick"))
        .and(body_json(json!({
            "uuid": "00000000-0000-0000-0000-000000000001",
            "message": "Maintenance"
        })))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({"ok": true}))),
        )
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/servers/srv_1/aero/players/transfer"))
        .and(body_json(json!({
            "uuid": "00000000-0000-0000-0000-000000000001",
            "groupName": "lobby"
        })))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "ok": true,
                "proxyServerName": "lobby-1"
            }))),
        )
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/servers/srv_1/aero/rotate-tokens"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "rotated": true,
                "prefix": "aero_abc",
                "controlPort": 25990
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
    let ctx = test_context(server.uri(), config_path.clone());

    players(&ctx, "srv_1").await.unwrap();
    kick(
        &ctx,
        "srv_1",
        "00000000-0000-0000-0000-000000000001",
        Some("Maintenance".to_string()),
    )
    .await
    .unwrap();

    let missing_target = empty_transfer_args("srv_1", "00000000-0000-0000-0000-000000000001");
    assert!(transfer(&ctx, &missing_target).await.is_err());

    let args = AeroTransferArgs {
        group_name: Some("lobby".to_string()),
        ..missing_target
    };
    transfer(&ctx, &args).await.unwrap();
    rotate_tokens(&ctx, "srv_1").await.unwrap();

    let dry_ctx = dry_run_test_context(server.uri(), config_path.clone());
    kick(
        &dry_ctx,
        "srv_1",
        "00000000-0000-0000-0000-000000000001",
        None,
    )
    .await
    .unwrap();
    transfer(&dry_ctx, &args).await.unwrap();
    rotate_tokens(&dry_ctx, "srv_1").await.unwrap();

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn aero_table_rendering_empty_players_and_rotate_false_work() {
    init_test_output();
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/api/servers/srv_1/aero/players"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "players": [
                    {"uuid": "00000000-0000-0000-0000-000000000001", "name": "Steve"},
                    {"uuid": "00000000-0000-0000-0000-000000000002", "name": "Alex"}
                ]
            }))),
        )
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/servers/srv_empty/aero/players"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "players": []
            }))),
        )
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/servers/srv_1/aero/players/kick"))
        .and(body_json(json!({
            "uuid": "00000000-0000-0000-0000-000000000001",
            "message": ""
        })))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({"ok": true}))),
        )
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/servers/srv_1/aero/players/transfer"))
        .and(body_json(json!({
            "uuid": "00000000-0000-0000-0000-000000000001",
            "proxyServerName": "hub-1"
        })))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "ok": true,
                "proxyServerName": null
            }))),
        )
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/servers/srv_1/aero/rotate-tokens"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "rotated": true,
                "prefix": null,
                "controlPort": null
            }))),
        )
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/servers/srv_noop/aero/rotate-tokens"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "rotated": false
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
        "stub-jwt-token",
    );
    let tbl_ctx = table_context(server.uri(), config_path.clone());

    players(&tbl_ctx, "srv_1").await.unwrap();
    players(&tbl_ctx, "srv_empty").await.unwrap();
    kick(
        &tbl_ctx,
        "srv_1",
        "00000000-0000-0000-0000-000000000001",
        None,
    )
    .await
    .unwrap();
    transfer(
        &tbl_ctx,
        &AeroTransferArgs {
            proxy_server: Some("hub-1".to_string()),
            ..empty_transfer_args("srv_1", "00000000-0000-0000-0000-000000000001")
        },
    )
    .await
    .unwrap();
    rotate_tokens(&tbl_ctx, "srv_1").await.unwrap();
    rotate_tokens(&tbl_ctx, "srv_noop").await.unwrap();

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn aero_validates_ids_uuids_transfer_targets_and_handles_errors() {
    init_test_output();
    let server = MockServer::start().await;
    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");

    // Unauthenticated returns Auth
    let unauth_ctx = test_context(server.uri(), config_path.clone());
    assert!(matches!(
        players(&unauth_ctx, "srv_1").await,
        Err(CliError::Auth(_))
    ));

    save_authenticated_config(
        config_path.as_path(),
        &server.uri(),
        AuthKind::ApiKey,
        "aero-secret-api-key",
    );
    let ctx = test_context(server.uri(), config_path.clone());

    // Path traversal / invalid server IDs rejected before network calls
    for bad in [
        "", "  ", ".", "..", "../other", "srv/1", "srv\\1", "s\0id", "s\nid",
    ] {
        assert!(matches!(players(&ctx, bad).await, Err(CliError::Config(_))));
        assert!(matches!(
            kick(&ctx, bad, "00000000-0000-0000-0000-000000000001", None).await,
            Err(CliError::Config(_))
        ));
        assert!(matches!(
            rotate_tokens(&ctx, bad).await,
            Err(CliError::Config(_))
        ));
        let args = AeroTransferArgs {
            group: Some("grp_1".to_string()),
            ..empty_transfer_args(bad, "00000000-0000-0000-0000-000000000001")
        };
        assert!(matches!(
            transfer(&ctx, &args).await,
            Err(CliError::Config(_))
        ));
    }

    // Invalid UUIDs rejected
    for bad_uuid in ["", "   ", "bad\0uuid", "bad\nuuid"] {
        assert!(matches!(
            kick(&ctx, "srv_1", bad_uuid, None).await,
            Err(CliError::Config(_))
        ));
        let args = AeroTransferArgs {
            server: Some("srv_2".to_string()),
            ..empty_transfer_args("srv_1", bad_uuid)
        };
        assert!(matches!(
            transfer(&ctx, &args).await,
            Err(CliError::Config(_))
        ));
    }

    // Blank transfer target rejected
    let blank_target = AeroTransferArgs {
        server_name: Some("   ".to_string()),
        ..empty_transfer_args("srv_1", "00000000-0000-0000-0000-000000000001")
    };
    assert!(matches!(
        transfer(&ctx, &blank_target).await,
        Err(CliError::Config(_))
    ));

    // Multiple conflicting transfer targets rejected
    let multi_target = AeroTransferArgs {
        server: Some("srv_2".to_string()),
        group: Some("grp_1".to_string()),
        ..empty_transfer_args("srv_1", "00000000-0000-0000-0000-000000000001")
    };
    let err = transfer(&ctx, &multi_target).await.unwrap_err();
    assert!(matches!(err, CliError::Config(_)));
    assert!(err.to_string().contains("only one transfer target"));

    // HTTP error handling
    Mock::given(method("GET"))
        .and(path("/api/servers/srv_1/aero/players"))
        .respond_with(ResponseTemplate::new(404).set_body_json(json!({
            "success": false,
            "error": { "code": "NOT_FOUND", "message": "Aero bridge not active" }
        })))
        .mount(&server)
        .await;
    let err = players(&ctx, "srv_1").await.unwrap_err();
    assert!(err.to_string().contains("Aero bridge not active"));
    assert!(!err.to_string().contains("aero-secret-api-key"));

    cleanup_config(config_path.as_path());
}
