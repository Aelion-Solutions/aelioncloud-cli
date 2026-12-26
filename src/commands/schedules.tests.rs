use super::{create, delete, list, run_now, runs, validate_cron_expression};
use crate::cli::{CommandContext, GlobalArgs, ScheduleCreateArgs};
use crate::commands::test_support::{
    cleanup_config, confirmed_test_context, dry_run_test_context, init_test_output,
    save_authenticated_config, success_envelope,
};
use crate::config::AuthKind;
use crate::error::CliError;
use serde_json::json;
use tempfile::tempdir;
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[test]
fn validate_cron_expression_requires_five_fields() {
    assert_eq!(validate_cron_expression("0 4 * * *").unwrap(), "0 4 * * *");
    assert_eq!(
        validate_cron_expression("  */15  *   *  *  1-5 ").unwrap(),
        "*/15 * * * 1-5"
    );
    assert!(validate_cron_expression("0 4 * *").is_err());
    assert!(validate_cron_expression("0 4 * * * *").is_err());
    assert!(validate_cron_expression("").is_err());
}

#[tokio::test]
async fn schedules_validation_and_dry_run_work_offline() {
    let dir = tempdir().unwrap();
    let cfg = dir.path().join("config.json");
    let ctx = dry_run_test_context("http://127.0.0.1:1".to_string(), cfg);

    // Missing target_id for non-fleet target
    let err = create(
        &ctx,
        &ScheduleCreateArgs {
            name: "restart".to_string(),
            cron: "0 4 * * *".to_string(),
            timezone: "UTC".to_string(),
            target_type: "server".to_string(),
            target_id: None,
            action: "graceful_restart".to_string(),
            payload: None,
            disabled: false,
        },
    )
    .await
    .unwrap_err();
    assert!(matches!(err, CliError::Config(_)));

    // Invalid action
    let err = create(
        &ctx,
        &ScheduleCreateArgs {
            name: "bad".to_string(),
            cron: "0 4 * * *".to_string(),
            timezone: "UTC".to_string(),
            target_type: "fleet".to_string(),
            target_id: None,
            action: "unknown_action".to_string(),
            payload: None,
            disabled: false,
        },
    )
    .await
    .unwrap_err();
    assert!(matches!(err, CliError::Config(_)));

    // Invalid JSON payload (non-object)
    let err = create(
        &ctx,
        &ScheduleCreateArgs {
            name: "bad-payload".to_string(),
            cron: "0 4 * * *".to_string(),
            timezone: "UTC".to_string(),
            target_type: "fleet".to_string(),
            target_id: None,
            action: "plugin_update_check".to_string(),
            payload: Some("[1,2,3]".to_string()),
            disabled: false,
        },
    )
    .await
    .unwrap_err();
    assert!(matches!(err, CliError::Config(_)));

    // Valid dry-run create, delete, run_now
    create(
        &ctx,
        &ScheduleCreateArgs {
            name: "nightly".to_string(),
            cron: "0 4 * * *".to_string(),
            timezone: "UTC".to_string(),
            target_type: "group".to_string(),
            target_id: Some("grp_1".to_string()),
            action: "graceful_restart".to_string(),
            payload: Some(r#"{"countdownSeconds":30}"#.to_string()),
            disabled: false,
        },
    )
    .await
    .unwrap();
    delete(&ctx, "sch_1", true).await.unwrap();
    run_now(&ctx, "sch_1").await.unwrap();
    assert!(matches!(
        runs(&ctx, "sch_1", 0).await.unwrap_err(),
        CliError::Config(_)
    ));
}

#[tokio::test]
async fn schedules_crud_run_and_runs_via_rest() {
    init_test_output();
    let server = MockServer::start().await;

    let task = json!({
        "id": "sch_1",
        "name": "Daily Lobby Restart",
        "cronExpr": "0 4 * * *",
        "timezone": "UTC",
        "targetType": "group",
        "targetId": "grp_1",
        "action": "graceful_restart",
        "enabled": true,
        "lastStatus": "completed",
        "nextRunAt": "2026-05-02T04:00:00Z"
    });
    Mock::given(method("GET"))
        .and(path("/api/schedules"))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_envelope(json!([task]))))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/schedules"))
        .respond_with(ResponseTemplate::new(201).set_body_json(success_envelope(task)))
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path("/api/schedules/sch_1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_envelope(json!(null))))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/schedules/sch_1/run"))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_envelope(
            json!({ "runId": "run_1", "status": "queued" }),
        )))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/schedules/sch_1/runs"))
        .and(query_param("limit", "10"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!([
                {
                    "id": "run_1",
                    "taskId": "sch_1",
                    "status": "completed",
                    "startedAt": "2026-05-01T04:00:00Z",
                    "completedAt": "2026-05-01T04:00:12Z"
                }
            ]))),
        )
        .mount(&server)
        .await;

    let dir = tempdir().unwrap();
    let cfg = dir.path().join("config.json");
    save_authenticated_config(&cfg, &server.uri(), AuthKind::Jwt, "tok_sched");

    let json_ctx = confirmed_test_context(server.uri(), cfg.clone());
    list(&json_ctx).await.unwrap();
    create(
        &json_ctx,
        &ScheduleCreateArgs {
            name: "Daily Lobby Restart".to_string(),
            cron: "0 4 * * *".to_string(),
            timezone: "UTC".to_string(),
            target_type: "group".to_string(),
            target_id: Some("grp_1".to_string()),
            action: "graceful_restart".to_string(),
            payload: Some(r#"{"countdownSeconds":30}"#.to_string()),
            disabled: false,
        },
    )
    .await
    .unwrap();
    run_now(&json_ctx, "sch_1").await.unwrap();
    runs(&json_ctx, "sch_1", 10).await.unwrap();
    delete(&json_ctx, "sch_1", true).await.unwrap();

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
    run_now(&human_ctx, "sch_1").await.unwrap();
    runs(&human_ctx, "sch_1", 10).await.unwrap();
    delete(&human_ctx, "sch_1", true).await.unwrap();

    cleanup_config(&cfg);
}
