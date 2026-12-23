use super::{create, delete, get, list, rollout, scale, update};
use crate::cli::{GroupCreateArgs, GroupRolloutArgs, GroupScaleArgs, GroupUpdateArgs};
use crate::commands::test_support::{
    cleanup_config, confirmed_test_context, dry_run_test_context, init_test_output,
    save_authenticated_config, success_envelope, test_context,
};
use crate::config::AuthKind;
use serde_json::json;
use tempfile::tempdir;
use wiremock::matchers::{body_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn group_fixture(id: &str, min: i32, max: i32) -> serde_json::Value {
    json!({
        "id": id,
        "name": "Minigames",
        "description": "Ephemeral arenas",
        "type": "game",
        "templateId": "tpl_1",
        "template": {
            "id": "tpl_1",
            "name": "Arena",
            "revision": 2,
            "fileCount": 10
        },
        "scaling": {
            "enabled": true,
            "minInstances": min,
            "maxInstances": max,
            "minNonEmpty": 0,
            "scalingMetric": "utilization",
            "scaleUpThreshold": 75,
            "scaleDownThreshold": 25,
            "evaluationPeriod": 60,
            "cooldownPeriod": 60,
            "scaleUpIncrement": 1,
            "scaleDownIncrement": 1
        },
        "serverConfig": {
            "memory": 2048,
            "maxPlayers": 16
        },
        "playerDistribution": "balance",
        "status": "active",
        "servers": ["srv_1"],
        "mode": "autoscaled",
        "createdAt": "2026-05-01T10:00:00Z",
        "updatedAt": "2026-05-01T12:00:00Z"
    })
}

#[tokio::test]
async fn groups_list_get_create_update_scale_and_delete() {
    init_test_output();

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/groups"))
        .and(header("authorization", "Bearer stub-access-token"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(success_envelope(json!([group_fixture("grp_1", 1, 4)]))),
        )
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/groups/grp_1"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(success_envelope(group_fixture("grp_1", 1, 4))),
        )
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/groups"))
        .respond_with(
            ResponseTemplate::new(201)
                .set_body_json(success_envelope(group_fixture("grp_1", 1, 4))),
        )
        .mount(&server)
        .await;

    Mock::given(method("PUT"))
        .and(path("/api/groups/grp_1"))
        .and(body_json(json!({ "name": "Minigames-v2" })))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(success_envelope(group_fixture("grp_1", 1, 4))),
        )
        .mount(&server)
        .await;

    Mock::given(method("PUT"))
        .and(path("/api/groups/grp_1"))
        .and(body_json(json!({
            "scaling": {
                "enabled": true,
                "minInstances": 2,
                "maxInstances": 8,
                "minNonEmpty": 0,
                "scalingMetric": "utilization",
                "scaleUpThreshold": 75,
                "scaleDownThreshold": 25,
                "evaluationPeriod": 60,
                "cooldownPeriod": 60,
                "scaleUpIncrement": 1,
                "scaleDownIncrement": 1
            }
        })))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(success_envelope(group_fixture("grp_1", 2, 8))),
        )
        .mount(&server)
        .await;

    Mock::given(method("DELETE"))
        .and(path("/api/groups/grp_1"))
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

    let create_args = GroupCreateArgs {
        name: "Minigames".to_string(),
        group_type: "game".to_string(),
        template: "tpl_1".to_string(),
        description: Some("Ephemeral arenas".to_string()),
        min: 1,
        max: 4,
        min_non_empty: 0,
        target_players: None,
        disabled: false,
        scale_up_threshold: 75,
        scale_down_threshold: 25,
        cooldown: 60,
        memory: 2048,
        max_players: 16,
        proxy_server: None,
        proxy_role: Some("lobby".to_string()),
        player_distribution: "balance".to_string(),
        node_tags: Vec::new(),
        preferred_nodes: Vec::new(),
    };
    let update_args = GroupUpdateArgs {
        id: "grp_1".to_string(),
        name: Some("Minigames-v2".to_string()),
        description: None,
        group_type: None,
        template: None,
        status: None,
        player_distribution: None,
        min: None,
        max: None,
        min_non_empty: None,
        enabled: None,
        memory: None,
        max_players: None,
        proxy_server: None,
        proxy_role: None,
    };
    let scale_args = GroupScaleArgs {
        id: "grp_1".to_string(),
        min: Some(2),
        max: Some(8),
        min_non_empty: None,
        enabled: None,
    };

    let dry_ctx = dry_run_test_context(server.uri(), config_path.clone());
    create(&dry_ctx, &create_args).await.unwrap();
    update(&dry_ctx, &update_args).await.unwrap();
    scale(&dry_ctx, &scale_args).await.unwrap();

    let ctx = test_context(server.uri(), config_path.clone());
    list(&ctx).await.unwrap();
    get(&ctx, "grp_1").await.unwrap();
    create(&ctx, &create_args).await.unwrap();
    update(&ctx, &update_args).await.unwrap();
    scale(&ctx, &scale_args).await.unwrap();

    let bad_scale = GroupScaleArgs {
        id: "grp_1".to_string(),
        min: Some(10),
        max: Some(2),
        min_non_empty: None,
        enabled: None,
    };
    assert!(scale(&ctx, &bad_scale).await.is_err());

    let confirm_ctx = confirmed_test_context(server.uri(), config_path.clone());
    delete(&confirm_ctx, "grp_1", true).await.unwrap();

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn groups_rollout_handles_full_gradual_sync_and_no_drift() {
    init_test_output();

    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/groups/grp_full/template-rollout"))
        .and(header("x-api-key", "aelion_test_key"))
        .and(body_json(json!({ "mode": "full" })))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "jobId": "job_123",
                "group": group_fixture("grp_full", 1, 2)
            }))),
        )
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/groups/grp_sync/template-rollout"))
        .and(body_json(json!({ "mode": "gradual" })))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "needsSync": true,
                "syncJobId": "sync_456"
            }))),
        )
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/groups/grp_clean/template-rollout"))
        .and(body_json(json!({ "mode": "full" })))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "success": false,
            "error": {
                "code": "NO_DRIFT",
                "message": "Group template is already up to date"
            }
        })))
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/groups/grp_err/template-rollout"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "success": false,
            "error": {
                "code": "TEMPLATE_EMPTY",
                "message": "Template has no files"
            }
        })))
        .mount(&server)
        .await;

    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");
    save_authenticated_config(
        config_path.as_path(),
        &server.uri(),
        AuthKind::ApiKey,
        "aelion_test_key",
    );

    let ctx = test_context(server.uri(), config_path.clone());
    let dry_ctx = dry_run_test_context(server.uri(), config_path.clone());

    assert!(rollout(
        &ctx,
        &GroupRolloutArgs {
            id: "grp_full".to_string(),
            mode: "invalid".to_string(),
        }
    )
    .await
    .is_err());

    rollout(
        &dry_ctx,
        &GroupRolloutArgs {
            id: "grp_full".to_string(),
            mode: "full".to_string(),
        },
    )
    .await
    .unwrap();

    rollout(
        &ctx,
        &GroupRolloutArgs {
            id: "grp_full".to_string(),
            mode: "FULL".to_string(),
        },
    )
    .await
    .unwrap();

    rollout(
        &ctx,
        &GroupRolloutArgs {
            id: "grp_sync".to_string(),
            mode: "gradual".to_string(),
        },
    )
    .await
    .unwrap();

    // NO_DRIFT returns Ok(()) cleanly
    rollout(
        &ctx,
        &GroupRolloutArgs {
            id: "grp_clean".to_string(),
            mode: "full".to_string(),
        },
    )
    .await
    .unwrap();

    // Other 400 errors still propagate as Err
    assert!(rollout(
        &ctx,
        &GroupRolloutArgs {
            id: "grp_err".to_string(),
            mode: "full".to_string(),
        }
    )
    .await
    .is_err());

    cleanup_config(config_path.as_path());
}
