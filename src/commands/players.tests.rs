use super::*;
use crate::cli::GlobalArgs;
use crate::commands::test_support::{
    cleanup_config, dry_run_test_context, init_test_output, save_authenticated_config,
    success_envelope, test_context,
};
use crate::config::AuthKind;
use serde_json::json;
use tempfile::tempdir;
use wiremock::matchers::{body_json, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn human_context(host: String, config_path: std::path::PathBuf) -> CommandContext {
    CommandContext::new(GlobalArgs {
        host: Some(host),
        config: Some(config_path),
        json: false,
        quiet: false,
        no_color: true,
        ..Default::default()
    })
}

#[test]
fn uuid_detection_and_identifier_validation() {
    assert!(is_uuid_like("550e8400-e29b-41d4-a716-446655440000"));
    assert!(is_uuid_like("550E8400-E29B-41D4-A716-446655440000"));
    assert!(is_uuid_like("550e8400e29b41d4a716446655440000"));
    assert!(!is_uuid_like("PlayerOne"));
    assert!(!is_uuid_like("550e8400-e29b-41d4-a716-44665544000g"));
    assert!(!is_uuid_like("550e8400_e29b_41d4_a716_446655440000"));
    assert!(!is_uuid_like(""));

    assert_eq!(validate_player_identifier("  Alex  ").unwrap(), "Alex");
    assert!(validate_player_identifier("   ").is_err());
    assert!(validate_player_identifier("Alex\nstop").is_err());
}

#[test]
fn build_players_list_endpoint_encodes_filters() {
    assert_eq!(
        build_players_list_endpoint(&PlayersListArgs::default()).unwrap(),
        "/api/players"
    );
    let ep = build_players_list_endpoint(&PlayersListArgs {
        server: Some("srv_1".to_string()),
        group: Some("grp_lobby".to_string()),
        search: Some("Alex".to_string()),
    })
    .unwrap();
    assert!(ep.starts_with("/api/players?"));
    assert!(ep.contains("serverId=srv_1"));
    assert!(ep.contains("groupId=grp_lobby"));
    assert!(ep.contains("search=Alex"));
}

#[tokio::test]
async fn players_list_handles_populated_empty_and_filters() {
    init_test_output();
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/api/players"))
        .and(query_param("serverId", "srv_1"))
        .and(query_param("groupId", "grp_lobby"))
        .and(query_param("search", "Steve"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "total": 2,
                "players": [
                    {
                        "uuid": "550e8400-e29b-41d4-a716-446655440000",
                        "username": "Steve",
                        "serverId": "srv_1",
                        "serverName": "Lobby-1",
                        "groupId": "grp_lobby",
                        "groupName": "Lobbies",
                        "proxyServerId": "proxy_1",
                        "proxyServerName": "Velocity-EU",
                        "pingMs": 24,
                        "protocolVersion": 769,
                        "connectedAt": "2026-05-01T12:00:00Z"
                    },
                    {
                        "uuid": "660e8400-e29b-41d4-a716-446655440001",
                        "username": "",
                        "serverId": "srv_1",
                        "pingMs": -1
                    }
                ]
            }))),
        )
        .expect(2)
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/players"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "total": 0,
                "players": []
            }))),
        )
        .expect(1)
        .mount(&server)
        .await;

    let dir = tempdir().unwrap();
    let cfg = dir.path().join("config.json");
    save_authenticated_config(&cfg, &server.uri(), AuthKind::ApiKey, "ael_players_key");

    let filtered = PlayersListArgs {
        server: Some("srv_1".to_string()),
        group: Some("grp_lobby".to_string()),
        search: Some("Steve".to_string()),
    };

    let json_ctx = test_context(server.uri(), cfg.clone());
    list(&json_ctx, &filtered).await.unwrap();

    let human_ctx = human_context(server.uri(), cfg.clone());
    list(&human_ctx, &filtered).await.unwrap();
    list(&human_ctx, &PlayersListArgs::default()).await.unwrap();

    cleanup_config(&cfg);
}

#[tokio::test]
async fn players_transfer_and_kick_support_uuid_username_resolution_and_validation() {
    init_test_output();
    let server = MockServer::start().await;
    let uuid = "550e8400-e29b-41d4-a716-446655440000";

    Mock::given(method("GET"))
        .and(path("/api/players"))
        .and(query_param("search", "Alex"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "total": 1,
                "players": [{
                    "uuid": uuid,
                    "username": "Alex",
                    "serverId": "srv_1",
                    "serverName": "Lobby-1"
                }]
            }))),
        )
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/players"))
        .and(query_param("search", "Ghost"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "total": 0,
                "players": []
            }))),
        )
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/players"))
        .and(query_param("search", "Twin"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "total": 2,
                "players": [
                    { "uuid": "550e8400-e29b-41d4-a716-446655440010", "username": "Twin" },
                    { "uuid": "550e8400-e29b-41d4-a716-446655440011", "username": "twin" }
                ]
            }))),
        )
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path(format!("/api/players/{}/transfer", uuid)))
        .and(body_json(json!({ "targetServerId": "srv_2" })))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "transferred": true,
                "target": "srv_2"
            }))),
        )
        .expect(2)
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path(format!("/api/players/{}/transfer", uuid)))
        .and(body_json(json!({ "targetGroupId": "grp_game" })))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "transferred": true,
                "target": "grp_game"
            }))),
        )
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path(format!("/api/players/{}/kick", uuid)))
        .and(body_json(json!({ "reason": "Scheduled maintenance" })))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "kicked": true
            }))),
        )
        .expect(2)
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path(format!("/api/players/{}/kick", uuid)))
        .and(body_json(json!({})))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "kicked": true
            }))),
        )
        .expect(1)
        .mount(&server)
        .await;

    let dir = tempdir().unwrap();
    let cfg = dir.path().join("config.json");
    save_authenticated_config(&cfg, &server.uri(), AuthKind::Jwt, "tok_players");

    let json_ctx = test_context(server.uri(), cfg.clone());
    let human_ctx = human_context(server.uri(), cfg.clone());
    let dry_ctx = dry_run_test_context(server.uri(), cfg.clone());

    // Dry-run paths do not hit network
    transfer(
        &dry_ctx,
        &PlayersTransferArgs {
            player: "Alex".to_string(),
            server: Some("srv_2".to_string()),
            group: None,
        },
    )
    .await
    .unwrap();
    transfer(
        &dry_ctx,
        &PlayersTransferArgs {
            player: uuid.to_string(),
            server: None,
            group: Some("grp_game".to_string()),
        },
    )
    .await
    .unwrap();
    kick(&dry_ctx, "Alex", Some("Maintenance".to_string()))
        .await
        .unwrap();

    // Validation failures
    assert!(matches!(
        transfer(
            &json_ctx,
            &PlayersTransferArgs {
                player: uuid.to_string(),
                server: None,
                group: None,
            },
        )
        .await
        .unwrap_err(),
        CliError::Config(_)
    ));
    assert!(matches!(
        transfer(
            &json_ctx,
            &PlayersTransferArgs {
                player: uuid.to_string(),
                server: Some("srv_2".to_string()),
                group: Some("grp_game".to_string()),
            },
        )
        .await
        .unwrap_err(),
        CliError::Config(_)
    ));
    assert!(matches!(
        transfer(
            &json_ctx,
            &PlayersTransferArgs {
                player: uuid.to_string(),
                server: Some("   ".to_string()),
                group: None,
            },
        )
        .await
        .unwrap_err(),
        CliError::Config(_)
    ));

    // Transfer by username (resolves via GET /api/players?search=Alex)
    transfer(
        &human_ctx,
        &PlayersTransferArgs {
            player: "Alex".to_string(),
            server: Some("srv_2".to_string()),
            group: None,
        },
    )
    .await
    .unwrap();

    // Transfer by UUID directly (JSON + group)
    transfer(
        &json_ctx,
        &PlayersTransferArgs {
            player: uuid.to_string(),
            server: Some("srv_2".to_string()),
            group: None,
        },
    )
    .await
    .unwrap();
    transfer(
        &human_ctx,
        &PlayersTransferArgs {
            player: uuid.to_string(),
            server: None,
            group: Some("grp_game".to_string()),
        },
    )
    .await
    .unwrap();

    // Kick by username (human) and UUID (JSON + no reason)
    kick(
        &human_ctx,
        "Alex",
        Some("Scheduled maintenance".to_string()),
    )
    .await
    .unwrap();
    kick(&json_ctx, uuid, Some("Scheduled maintenance".to_string()))
        .await
        .unwrap();
    kick(&human_ctx, uuid, Some("   ".to_string()))
        .await
        .unwrap();

    // Name resolution errors: not found & ambiguous
    assert!(matches!(
        transfer(
            &json_ctx,
            &PlayersTransferArgs {
                player: "Ghost".to_string(),
                server: Some("srv_2".to_string()),
                group: None,
            },
        )
        .await
        .unwrap_err(),
        CliError::NotFound(_)
    ));
    assert!(matches!(
        kick(&json_ctx, "Twin", None).await.unwrap_err(),
        CliError::Config(_)
    ));

    cleanup_config(&cfg);
}
