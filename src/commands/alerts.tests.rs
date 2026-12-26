use super::{create, delete, deliveries, list, test_channel};
use crate::cli::{AlertCreateArgs, CommandContext, GlobalArgs};
use crate::commands::test_support::{
    cleanup_config, confirmed_test_context, dry_run_test_context, init_test_output,
    save_authenticated_config, success_envelope, test_context,
};
use crate::config::AuthKind;
use crate::error::CliError;
use serde_json::json;
use tempfile::tempdir;
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[test]
fn alert_create_args_debug_redacts_url_and_secret() {
    let args = AlertCreateArgs {
        name: "ops".to_string(),
        channel_type: "webhook".to_string(),
        url: "https://hooks.example.com/secret-path".to_string(),
        secret: Some("super-secret-hmac".to_string()),
        events: vec!["node.offline".to_string()],
        min_severity: Some("warning".to_string()),
        cooldown: Some(60),
        disabled: false,
    };
    let debug = format!("{:?}", args);
    assert!(!debug.contains("secret-path"));
    assert!(!debug.contains("super-secret-hmac"));
    assert!(debug.contains("[REDACTED]"));
}

#[tokio::test]
async fn alerts_validation_and_dry_run_work_offline() {
    let dir = tempdir().unwrap();
    let cfg = dir.path().join("config.json");
    let ctx = dry_run_test_context("http://127.0.0.1:1".to_string(), cfg);

    // Invalid channel type
    let err = create(
        &ctx,
        &AlertCreateArgs {
            name: "ops".to_string(),
            channel_type: "pagerduty".to_string(),
            url: "https://example.com/hook".to_string(),
            secret: None,
            events: vec![],
            min_severity: None,
            cooldown: None,
            disabled: false,
        },
    )
    .await
    .unwrap_err();
    assert!(matches!(err, CliError::Config(_)));

    // Invalid URL
    let err = create(
        &ctx,
        &AlertCreateArgs {
            name: "ops".to_string(),
            channel_type: "discord".to_string(),
            url: "ftp://bad".to_string(),
            secret: None,
            events: vec![],
            min_severity: None,
            cooldown: None,
            disabled: false,
        },
    )
    .await
    .unwrap_err();
    assert!(matches!(err, CliError::Config(_)));

    // Invalid severity
    let err = create(
        &ctx,
        &AlertCreateArgs {
            name: "ops".to_string(),
            channel_type: "slack".to_string(),
            url: "https://hooks.slack.com/x".to_string(),
            secret: None,
            events: vec![],
            min_severity: Some("fatal".to_string()),
            cooldown: None,
            disabled: false,
        },
    )
    .await
    .unwrap_err();
    assert!(matches!(err, CliError::Config(_)));

    // Invalid cooldown
    let err = create(
        &ctx,
        &AlertCreateArgs {
            name: "ops".to_string(),
            channel_type: "webhook".to_string(),
            url: "https://example.com/hook".to_string(),
            secret: None,
            events: vec![],
            min_severity: None,
            cooldown: Some(-1),
            disabled: false,
        },
    )
    .await
    .unwrap_err();
    assert!(matches!(err, CliError::Config(_)));

    // Valid dry-run create, delete, test
    create(
        &ctx,
        &AlertCreateArgs {
            name: "ops".to_string(),
            channel_type: "discord".to_string(),
            url: "https://discord.com/api/webhooks/1/2".to_string(),
            secret: Some("hmac".to_string()),
            events: vec!["node.offline".to_string()],
            min_severity: Some("warning".to_string()),
            cooldown: Some(30),
            disabled: false,
        },
    )
    .await
    .unwrap();
    delete(&ctx, "ch_1", true).await.unwrap();
    test_channel(&ctx, "ch_1").await.unwrap();

    // Invalid deliveries limit
    assert!(matches!(
        deliveries(&ctx, 0).await.unwrap_err(),
        CliError::Config(_)
    ));
}

#[tokio::test]
async fn alerts_crud_test_and_deliveries_via_rest() {
    init_test_output();
    let server = MockServer::start().await;

    let ch = json!({
        "id": "ch_1",
        "name": "Ops Discord",
        "type": "discord",
        "hasSecret": false,
        "events": ["node.offline", "server.crashed"],
        "enabled": true,
        "minSeverity": "warning",
        "cooldownSec": 60
    });
    Mock::given(method("GET"))
        .and(path("/api/notifications/channels"))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_envelope(json!([ch]))))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/notifications/channels"))
        .respond_with(ResponseTemplate::new(201).set_body_json(success_envelope(ch)))
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path("/api/notifications/channels/ch_1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_envelope(json!(null))))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/notifications/channels/ch_1/test"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "delivered": true,
                "statusCode": 204
            }))),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/notifications/deliveries"))
        .and(query_param("limit", "25"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!([
                {
                    "id": "del_1",
                    "channelId": "ch_1",
                    "channelName": "Ops Discord",
                    "event": "node.offline",
                    "delivered": true,
                    "statusCode": 204,
                    "createdAt": "2026-05-01T12:00:00Z"
                }
            ]))),
        )
        .mount(&server)
        .await;

    let dir = tempdir().unwrap();
    let cfg = dir.path().join("config.json");
    save_authenticated_config(&cfg, &server.uri(), AuthKind::Jwt, "tok_alerts");

    let json_ctx = confirmed_test_context(server.uri(), cfg.clone());
    list(&json_ctx).await.unwrap();
    create(
        &json_ctx,
        &AlertCreateArgs {
            name: "Ops Discord".to_string(),
            channel_type: "discord".to_string(),
            url: "https://discord.com/api/webhooks/1/2".to_string(),
            secret: None,
            events: vec!["node.offline".to_string()],
            min_severity: Some("warning".to_string()),
            cooldown: Some(60),
            disabled: false,
        },
    )
    .await
    .unwrap();
    test_channel(&json_ctx, "ch_1").await.unwrap();
    deliveries(&json_ctx, 25).await.unwrap();
    delete(&json_ctx, "ch_1", true).await.unwrap();

    let human_ctx = CommandContext::new(GlobalArgs {
        host: Some(server.uri()),
        config: Some(cfg.clone()),
        json: false,
        quiet: true,
        no_color: true,
        yes: true,
        ..Default::default()
    });
    list(&human_ctx).await.unwrap();
    test_channel(&human_ctx, "ch_1").await.unwrap();
    deliveries(&human_ctx, 25).await.unwrap();
    delete(&human_ctx, "ch_1", true).await.unwrap();

    let _ = test_context(server.uri(), cfg.clone());
    cleanup_config(&cfg);
}
