use super::{create, delete, get, list, rollout, scale, update};
use crate::cli::{
    CommandContext, GlobalArgs, GroupCreateArgs, GroupRolloutArgs, GroupScaleArgs, GroupUpdateArgs,
};
use crate::commands::test_support::{
    cleanup_config, confirmed_test_context, dry_run_test_context, init_test_output,
    save_authenticated_config, success_envelope, test_context,
};
use crate::config::AuthKind;
use crate::error::CliError;
use serde_json::json;
use std::path::PathBuf;
use tempfile::tempdir;
use wiremock::matchers::{body_json, header, method, path};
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

fn empty_update_args(id: &str) -> GroupUpdateArgs {
    GroupUpdateArgs {
        id: id.to_string(),
        name: None,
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
        node_tags: Vec::new(),
        preferred_nodes: Vec::new(),
        clear_node_selector: false,
    }
}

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
    let mut update_args = empty_update_args("grp_1");
    update_args.name = Some("Minigames-v2".to_string());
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
    delete(&dry_ctx, "grp_1", false).await.unwrap();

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
        .and(path("/api/groups/grp_gradual/template-rollout"))
        .and(body_json(json!({ "mode": "gradual" })))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "group": group_fixture("grp_gradual", 1, 2)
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
    let human_ctx = human_context(server.uri(), config_path.clone());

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

    // NO_DRIFT returns Ok(()) cleanly in both JSON and human modes
    rollout(
        &ctx,
        &GroupRolloutArgs {
            id: "grp_clean".to_string(),
            mode: "full".to_string(),
        },
    )
    .await
    .unwrap();

    // Human output branches for full, gradual, needsSync, and NO_DRIFT
    rollout(
        &human_ctx,
        &GroupRolloutArgs {
            id: "grp_full".to_string(),
            mode: "full".to_string(),
        },
    )
    .await
    .unwrap();
    rollout(
        &human_ctx,
        &GroupRolloutArgs {
            id: "grp_gradual".to_string(),
            mode: "gradual".to_string(),
        },
    )
    .await
    .unwrap();
    rollout(
        &human_ctx,
        &GroupRolloutArgs {
            id: "grp_sync".to_string(),
            mode: "gradual".to_string(),
        },
    )
    .await
    .unwrap();
    rollout(
        &human_ctx,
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

#[tokio::test]
async fn groups_human_rendering_full_update_merge_and_empty_list() {
    init_test_output();

    let server = MockServer::start().await;
    let mut paused_group = group_fixture("grp_2", 1, 3);
    paused_group["template"] = json!(null);
    paused_group["scaling"]["enabled"] = json!(false);
    paused_group["description"] = json!(null);

    Mock::given(method("GET"))
        .and(path("/api/groups"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!([
                group_fixture("grp_1", 1, 4),
                paused_group.clone()
            ]))),
        )
        .expect(1)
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

    Mock::given(method("GET"))
        .and(path("/api/groups/grp_2"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(paused_group.clone())),
        )
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/groups"))
        .respond_with(
            ResponseTemplate::new(201)
                .set_body_json(success_envelope(group_fixture("grp_1", 1, 4))),
        )
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("PUT"))
        .and(path("/api/groups/grp_1"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(paused_group.clone())),
        )
        .mount(&server)
        .await;

    Mock::given(method("DELETE"))
        .and(path("/api/groups/grp_1"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(serde_json::Value::Null)),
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
    list(&human_ctx).await.unwrap();
    get(&human_ctx, "grp_1").await.unwrap();
    get(&human_ctx, "grp_2").await.unwrap();

    // Create with node_tags, preferred_nodes, proxy_server, target_players
    let create_args = GroupCreateArgs {
        name: "Arenas".to_string(),
        group_type: "game".to_string(),
        template: "tpl_1".to_string(),
        description: Some("Arena pool".to_string()),
        min: 1,
        max: 4,
        min_non_empty: 1,
        target_players: Some(12),
        disabled: true,
        scale_up_threshold: 80,
        scale_down_threshold: 20,
        cooldown: 90,
        memory: 2048,
        max_players: 16,
        proxy_server: Some("proxy_1".to_string()),
        proxy_role: Some("backend".to_string()),
        player_distribution: "fill".to_string(),
        node_tags: vec!["eu".to_string()],
        preferred_nodes: vec!["node_1".to_string()],
    };
    create(&human_ctx, &create_args).await.unwrap();

    // Update merging top-level + scaling + serverConfig
    let full_update = GroupUpdateArgs {
        id: "grp_1".to_string(),
        name: Some("Arenas-2".to_string()),
        description: Some("Updated".to_string()),
        group_type: Some("lobby".to_string()),
        template: Some("tpl_2".to_string()),
        status: Some("paused".to_string()),
        player_distribution: Some("random".to_string()),
        min: Some(1),
        max: Some(6),
        min_non_empty: Some(1),
        enabled: Some(false),
        memory: Some(4096),
        max_players: Some(32),
        proxy_server: Some("proxy_2".to_string()),
        proxy_role: Some("TRY".to_string()),
        node_tags: Vec::new(),
        preferred_nodes: Vec::new(),
        clear_node_selector: false,
    };
    update(&human_ctx, &full_update).await.unwrap();

    // Scale with min_non_empty and enabled=false in human mode
    scale(
        &human_ctx,
        &GroupScaleArgs {
            id: "grp_1".to_string(),
            min: Some(1),
            max: Some(3),
            min_non_empty: Some(1),
            enabled: Some(false),
        },
    )
    .await
    .unwrap();

    // Merged min > existing max fails cleanly on both update and scale
    let mut bad_merged_update = empty_update_args("grp_1");
    bad_merged_update.min = Some(99);
    assert!(matches!(
        update(&human_ctx, &bad_merged_update).await.unwrap_err(),
        CliError::Config(_)
    ));

    assert!(matches!(
        scale(
            &human_ctx,
            &GroupScaleArgs {
                id: "grp_1".to_string(),
                min: Some(99),
                max: None,
                min_non_empty: None,
                enabled: None,
            }
        )
        .await
        .unwrap_err(),
        CliError::Config(_)
    ));

    delete(&human_ctx, "grp_1", true).await.unwrap();

    // Empty list in human mode
    let empty_server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/groups"))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_envelope(json!([]))))
        .expect(1)
        .mount(&empty_server)
        .await;
    let empty_cfg = temp_dir.path().join("empty.json");
    save_authenticated_config(
        empty_cfg.as_path(),
        &empty_server.uri(),
        AuthKind::Jwt,
        "stub-access-token",
    );
    let empty_ctx = human_context(empty_server.uri(), empty_cfg.clone());
    list(&empty_ctx).await.unwrap();

    cleanup_config(config_path.as_path());
    cleanup_config(empty_cfg.as_path());
}

#[tokio::test]
async fn groups_validation_url_encoding_and_http_errors() {
    init_test_output();

    let tricky_id = "grp 1?a=1#b";
    let encoded_id = "grp%201%3Fa%3D1%23b";

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("/api/groups/{encoded_id}")))
        .respond_with(ResponseTemplate::new(404).set_body_json(json!({
            "success": false,
            "error": { "code": "NOT_FOUND", "message": "Group not found" }
        })))
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path(format!("/api/groups/{encoded_id}")))
        .respond_with(ResponseTemplate::new(403).set_body_json(json!({
            "success": false,
            "error": { "code": "FORBIDDEN", "message": "Permission denied" }
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(format!("/api/groups/{encoded_id}/template-rollout")))
        .respond_with(ResponseTemplate::new(500).set_body_json(json!({
            "success": false,
            "error": { "code": "INTERNAL", "message": "Rollout failed" }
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
    let ctx = confirmed_test_context(server.uri(), config_path.clone());

    // Create validation failures
    let base_create = GroupCreateArgs {
        name: "Valid".to_string(),
        group_type: "game".to_string(),
        template: "tpl_1".to_string(),
        description: None,
        min: 1,
        max: 3,
        min_non_empty: 0,
        target_players: None,
        disabled: false,
        scale_up_threshold: 75,
        scale_down_threshold: 25,
        cooldown: 60,
        memory: 2048,
        max_players: 20,
        proxy_server: None,
        proxy_role: None,
        player_distribution: "balance".to_string(),
        node_tags: Vec::new(),
        preferred_nodes: Vec::new(),
    };

    let mut bad_name = base_create.clone();
    bad_name.name = "  ".to_string();
    assert!(matches!(
        create(&ctx, &bad_name).await.unwrap_err(),
        CliError::Config(_)
    ));

    let mut bad_tpl = base_create.clone();
    bad_tpl.template = "".to_string();
    assert!(matches!(
        create(&ctx, &bad_tpl).await.unwrap_err(),
        CliError::Config(_)
    ));

    let mut neg_min = base_create.clone();
    neg_min.min = -1;
    assert!(matches!(
        create(&ctx, &neg_min).await.unwrap_err(),
        CliError::Config(_)
    ));

    let mut min_gt_max = base_create.clone();
    min_gt_max.min = 5;
    min_gt_max.max = 2;
    assert!(matches!(
        create(&ctx, &min_gt_max).await.unwrap_err(),
        CliError::Config(_)
    ));

    let mut bad_role = base_create;
    bad_role.proxy_role = Some("invalid".to_string());
    assert!(matches!(
        create(&ctx, &bad_role).await.unwrap_err(),
        CliError::Config(_)
    ));

    // Update validation failures (fail before network!)
    assert!(matches!(
        update(&ctx, &empty_update_args("grp_1")).await.unwrap_err(),
        CliError::Config(_)
    ));
    let mut upd_neg = empty_update_args("grp_1");
    upd_neg.min = Some(-2);
    assert!(matches!(
        update(&ctx, &upd_neg).await.unwrap_err(),
        CliError::Config(_)
    ));
    let mut upd_bounds = empty_update_args("grp_1");
    upd_bounds.min = Some(5);
    upd_bounds.max = Some(1);
    assert!(matches!(
        update(&ctx, &upd_bounds).await.unwrap_err(),
        CliError::Config(_)
    ));
    let mut upd_role = empty_update_args("grp_1");
    upd_role.proxy_role = Some("bogus".to_string());
    assert!(matches!(
        update(&ctx, &upd_role).await.unwrap_err(),
        CliError::Config(_)
    ));

    // Scale validation failures
    assert!(matches!(
        scale(
            &ctx,
            &GroupScaleArgs {
                id: "grp_1".to_string(),
                min: None,
                max: None,
                min_non_empty: None,
                enabled: None,
            }
        )
        .await
        .unwrap_err(),
        CliError::Config(_)
    ));
    assert!(matches!(
        scale(
            &ctx,
            &GroupScaleArgs {
                id: "grp_1".to_string(),
                min: Some(-1),
                max: None,
                min_non_empty: None,
                enabled: None,
            }
        )
        .await
        .unwrap_err(),
        CliError::Config(_)
    ));

    // Encoded IDs + traversal rejection + HTTP error propagation
    for bad_id in ["..", "../grp", "grp/1", "grp\\1"] {
        assert!(matches!(
            get(&ctx, bad_id).await.unwrap_err(),
            CliError::Config(_)
        ));
    }
    assert!(matches!(
        get(&ctx, tricky_id).await.unwrap_err(),
        CliError::NotFound(_)
    ));
    let mut upd_tricky = empty_update_args(tricky_id);
    upd_tricky.min = Some(1);
    assert!(matches!(
        update(&ctx, &upd_tricky).await.unwrap_err(),
        CliError::NotFound(_)
    ));
    assert!(matches!(
        scale(
            &ctx,
            &GroupScaleArgs {
                id: tricky_id.to_string(),
                min: Some(1),
                max: None,
                min_non_empty: None,
                enabled: None,
            }
        )
        .await
        .unwrap_err(),
        CliError::NotFound(_)
    ));
    assert!(matches!(
        delete(&ctx, tricky_id, true).await.unwrap_err(),
        CliError::Forbidden(_)
    ));
    assert!(matches!(
        rollout(
            &ctx,
            &GroupRolloutArgs {
                id: tricky_id.to_string(),
                mode: "full".to_string(),
            }
        )
        .await
        .unwrap_err(),
        CliError::Api(_)
    ));

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn groups_list_paginated_forwards_query_params() {
    init_test_output();
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/groups"))
        .and(wiremock::matchers::query_param("limit", "5"))
        .and(wiremock::matchers::query_param("offset", "5"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "success": true,
            "data": [],
            "pagination": { "total": 5, "limit": 5, "offset": 5, "hasMore": false }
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
    super::list_paginated(
        &ctx,
        &crate::cli::PaginationArgs {
            limit: Some(5),
            offset: Some(5),
        },
    )
    .await
    .unwrap();
    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn group_drain_rollout_cancel_and_heal_reset_work_end_to_end() {
    init_test_output();
    let server = MockServer::start().await;

    let grp = serde_json::json!({
        "id": "grp_1",
        "name": "Lobby",
        "type": "lobby",
        "templateId": "tpl_1",
        "status": "active",
        "mode": "dynamic",
        "servers": [],
        "createdAt": "2026-05-01T10:00:00Z"
    });

    for ep in [
        "/api/groups/grp_1/drain-capacity",
        "/api/groups/grp_1/drain-capacity/cancel",
        "/api/groups/grp_1/template-rollout/cancel",
        "/api/groups/grp_1/heal-circuit/reset",
    ] {
        Mock::given(method("POST"))
            .and(path(ep))
            .respond_with(ResponseTemplate::new(200).set_body_json(success_envelope(grp.clone())))
            .mount(&server)
            .await;
    }

    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");
    save_authenticated_config(&config_path, &server.uri(), AuthKind::Jwt, "tok_grp_ops");

    let dry_ctx = dry_run_test_context(server.uri(), config_path.clone());
    super::drain(&dry_ctx, "grp_1", Some("Restarting soon".to_string()))
        .await
        .unwrap();
    super::drain_cancel(&dry_ctx, "grp_1").await.unwrap();
    super::rollout_cancel(&dry_ctx, "grp_1").await.unwrap();
    super::heal_reset(&dry_ctx, "grp_1").await.unwrap();

    let json_ctx = test_context(server.uri(), config_path.clone());
    super::drain(&json_ctx, "grp_1", Some("Maintenance".to_string()))
        .await
        .unwrap();
    super::drain_cancel(&json_ctx, "grp_1").await.unwrap();
    super::rollout_cancel(&json_ctx, "grp_1").await.unwrap();
    super::heal_reset(&json_ctx, "grp_1").await.unwrap();

    let hctx = human_context(server.uri(), config_path.clone());
    super::drain(&hctx, "grp_1", None).await.unwrap();
    super::drain_cancel(&hctx, "grp_1").await.unwrap();
    super::rollout_cancel(&hctx, "grp_1").await.unwrap();
    super::heal_reset(&hctx, "grp_1").await.unwrap();

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn group_update_node_selector_and_release_servers_work() {
    init_test_output();
    let server = MockServer::start().await;

    let grp = serde_json::json!({
        "id": "grp_1",
        "name": "Lobby",
        "type": "lobby",
        "templateId": "tpl_1",
        "status": "active",
        "mode": "dynamic",
        "servers": [],
        "createdAt": "2026-05-01T10:00:00Z"
    });

    for id in ["grp_1", "grp_2"] {
        Mock::given(method("GET"))
            .and(path(format!("/api/groups/{id}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(success_envelope(grp.clone())))
            .expect(1)
            .mount(&server)
            .await;
    }

    Mock::given(method("PUT"))
        .and(path("/api/groups/grp_1"))
        .and(body_json(json!({
            "nodeSelector": {
                "excludeNodes": [],
                "preferredNodes": ["node_1"],
                "tags": ["staging"]
            }
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_envelope(grp.clone())))
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("PUT"))
        .and(path("/api/groups/grp_2"))
        .and(body_json(json!({
            "nodeSelector": {
                "excludeNodes": [],
                "preferredNodes": [],
                "tags": []
            }
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_envelope(grp)))
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/groups/grp_1/release-servers"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "released": 2
            }))),
        )
        .expect(1)
        .mount(&server)
        .await;

    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");
    save_authenticated_config(&config_path, &server.uri(), AuthKind::Jwt, "tok_grp_sel");
    let ctx = test_context(server.uri(), config_path.clone());

    let mut pin = empty_update_args("grp_1");
    pin.node_tags = vec!["staging".to_string()];
    pin.preferred_nodes = vec!["node_1".to_string()];
    update(&ctx, &pin).await.unwrap();

    let mut clear = empty_update_args("grp_2");
    clear.clear_node_selector = true;
    update(&ctx, &clear).await.unwrap();

    super::release_servers(&ctx, "grp_1").await.unwrap();

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn group_update_keeps_node_selector_fields_that_were_not_passed() {
    init_test_output();
    let temp_dir = tempdir().unwrap();

    let mut tags_only = empty_update_args("grp_1");
    tags_only.node_tags = vec!["eu".to_string()];
    let mut preferred_only = empty_update_args("grp_1");
    preferred_only.preferred_nodes = vec!["node_2".to_string()];
    let mut clear = empty_update_args("grp_1");
    clear.clear_node_selector = true;

    let cases = [
        (tags_only, json!(["eu"]), json!(["node_1"])),
        (preferred_only, json!(["old"]), json!(["node_2"])),
        (clear, json!([]), json!([])),
    ];
    for (index, (args, tags, preferred)) in cases.into_iter().enumerate() {
        let server = MockServer::start().await;
        let mut group = group_fixture("grp_1", 1, 4);
        group["nodeSelector"] = json!({
            "tags": ["old"],
            "excludeNodes": ["node_9"],
            "preferredNodes": ["node_1"]
        });
        Mock::given(method("GET"))
            .and(path("/api/groups/grp_1"))
            .respond_with(ResponseTemplate::new(200).set_body_json(success_envelope(group.clone())))
            .mount(&server)
            .await;
        Mock::given(method("PUT"))
            .and(path("/api/groups/grp_1"))
            .and(body_json(json!({
                "nodeSelector": {
                    "tags": tags,
                    "excludeNodes": ["node_9"],
                    "preferredNodes": preferred
                }
            })))
            .respond_with(ResponseTemplate::new(200).set_body_json(success_envelope(group)))
            .expect(1)
            .mount(&server)
            .await;

        let config_path = temp_dir.path().join(format!("config-{index}.json"));
        save_authenticated_config(&config_path, &server.uri(), AuthKind::Jwt, "tok_grp_keep");
        let ctx = test_context(server.uri(), config_path.clone());
        update(&ctx, &args).await.unwrap();
        cleanup_config(config_path.as_path());
    }
}
