use super::{kick, players, rotate_tokens, transfer};
use crate::cli::AeroTransferArgs;
use crate::commands::test_support::{
    cleanup_config, dry_run_test_context, init_test_output, save_authenticated_config,
    success_envelope, test_context,
};
use crate::config::AuthKind;
use serde_json::json;
use tempfile::tempdir;
use wiremock::matchers::{body_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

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

    let missing_target = AeroTransferArgs {
        server_id: "srv_1".to_string(),
        uuid: "00000000-0000-0000-0000-000000000001".to_string(),
        proxy_server: None,
        server: None,
        server_name: None,
        group: None,
        group_name: None,
    };
    assert!(transfer(&ctx, &missing_target).await.is_err());

    let args = AeroTransferArgs {
        group_name: Some("lobby".to_string()),
        ..missing_target
    };
    transfer(&ctx, &args).await.unwrap();
    rotate_tokens(&ctx, "srv_1").await.unwrap();

    let dry_ctx = dry_run_test_context(server.uri(), config_path.clone());
    rotate_tokens(&dry_ctx, "srv_1").await.unwrap();

    cleanup_config(config_path.as_path());
}
