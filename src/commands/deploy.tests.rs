use super::{
    evaluate_sync_statuses, is_rollout_complete, pack_directory_to_zip, run_with_intervals,
};
use crate::cli::{CommandContext, DeployArgs, GlobalArgs};
use crate::commands::test_support::{
    cleanup_config, dry_run_test_context, init_test_output, save_authenticated_config,
    success_envelope, test_context,
};
use crate::config::AuthKind;
use crate::error::CliError;
use crate::types::{
    GroupTemplateDeploy, GroupTemplateDrift, GroupTemplateRolloutActive, ServerGroup,
    TemplateNodeSync,
};
use serde_json::json;
use std::fs;
use std::time::Duration;
use tempfile::tempdir;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};
use zip::ZipArchive;

#[test]
fn pack_directory_to_zip_respects_ignore_and_skips_git() {
    let dir = tempdir().unwrap();
    fs::create_dir_all(dir.path().join(".git")).unwrap();
    fs::write(dir.path().join(".git/config"), "git").unwrap();
    fs::create_dir_all(dir.path().join("plugins")).unwrap();
    fs::write(dir.path().join("plugins/app.jar"), b"jar-bytes").unwrap();
    fs::write(dir.path().join("server.properties"), "motd=test").unwrap();
    fs::write(dir.path().join("debug.log"), "ignored").unwrap();
    fs::write(dir.path().join(".aelionignore"), "*.log\n").unwrap();

    let (zip_file, count, bytes) = pack_directory_to_zip(dir.path()).unwrap();
    assert_eq!(count, 2);
    assert!(bytes > 0);

    let mut archive = ZipArchive::new(zip_file.reopen().unwrap()).unwrap();
    let mut names = Vec::new();
    for i in 0..archive.len() {
        names.push(archive.by_index(i).unwrap().name().unwrap().to_string());
    }
    names.sort();
    assert_eq!(names, vec!["plugins/app.jar", "server.properties"]);
}

#[test]
fn pack_directory_rejects_empty_dir() {
    let dir = tempdir().unwrap();
    let err = pack_directory_to_zip(dir.path()).unwrap_err();
    assert!(matches!(err, CliError::Config(_)));
}

#[test]
fn evaluate_sync_statuses_handles_all_states() {
    assert!(evaluate_sync_statuses(&[]).unwrap());
    assert!(evaluate_sync_statuses(&[TemplateNodeSync {
        node_id: "n1".to_string(),
        node_name: "Node 1".to_string(),
        status: "synced".to_string(),
        synced_at: None,
    }])
    .unwrap());
    assert!(!evaluate_sync_statuses(&[TemplateNodeSync {
        node_id: "n1".to_string(),
        node_name: "Node 1".to_string(),
        status: "syncing".to_string(),
        synced_at: None,
    }])
    .unwrap());
    let err = evaluate_sync_statuses(&[TemplateNodeSync {
        node_id: "n1".to_string(),
        node_name: "Node 1".to_string(),
        status: "error".to_string(),
        synced_at: None,
    }])
    .unwrap_err();
    assert!(matches!(err, CliError::Api(_)));
}

#[test]
fn is_rollout_complete_checks_drift_and_deploy_fields() {
    let mut group: ServerGroup = serde_json::from_value(json!({
        "id": "grp_1",
        "name": "Lobby",
        "type": "lobby",
        "templateId": "tpl_1",
        "status": "active",
        "mode": "dynamic",
        "servers": [],
        "createdAt": "2026-05-01T10:00:00Z"
    }))
    .unwrap();
    assert!(is_rollout_complete(&group));

    group.template_drift = Some(GroupTemplateDrift {
        rollout_active: true,
        ..Default::default()
    });
    assert!(!is_rollout_complete(&group));

    group.template_drift = Some(GroupTemplateDrift {
        rollout_active: false,
        ..Default::default()
    });
    group.template_deploy = Some(GroupTemplateDeploy {
        template_id: "tpl_1".to_string(),
        revision: 2,
        rollout: Some(GroupTemplateRolloutActive {
            mode: "gradual".to_string(),
            target_template_id: "tpl_1".to_string(),
            target_revision: 3,
            started_at: "2026-05-01T10:00:00Z".to_string(),
        }),
        pending_rollout: None,
    });
    assert!(!is_rollout_complete(&group));

    group.template_deploy.as_mut().unwrap().rollout = None;
    assert!(is_rollout_complete(&group));
}

#[tokio::test]
async fn deploy_dry_run_and_validation() {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join("server.properties"), "motd=hi").unwrap();
    let cfg_path = dir.path().join("config.json");
    let ctx = dry_run_test_context("http://127.0.0.1:1".to_string(), cfg_path);

    run_with_intervals(
        &ctx,
        &DeployArgs {
            group_id: "grp_1".to_string(),
            dir: dir.path().to_path_buf(),
            mode: "gradual".to_string(),
            watch: true,
            clear: true,
        },
        Duration::from_millis(5),
        Duration::from_secs(5),
        Duration::from_secs(5),
    )
    .await
    .unwrap();

    let bad = run_with_intervals(
        &ctx,
        &DeployArgs {
            group_id: "grp_1".to_string(),
            dir: dir.path().to_path_buf(),
            mode: "invalid".to_string(),
            watch: false,
            clear: false,
        },
        Duration::from_millis(5),
        Duration::from_secs(5),
        Duration::from_secs(5),
    )
    .await
    .unwrap_err();
    assert!(matches!(bad, CliError::Config(_)));
}

#[tokio::test]
async fn deploy_full_workflow_uploads_syncs_and_watches_rollout() {
    init_test_output();
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/api/groups/grp_1"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "id": "grp_1",
                "name": "Lobby",
                "type": "lobby",
                "templateId": "tpl_1",
                "status": "active",
                "mode": "dynamic",
                "servers": ["srv_1"],
                "templateDrift": { "rolloutActive": false, "staleServerCount": 0 },
                "createdAt": "2026-05-01T10:00:00Z"
            }))),
        )
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/templates/tpl_1/files/extract-zip"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "uploadedCount": 1,
                "files": [],
                "totalSize": 100,
                "fileCount": 1
            }))),
        )
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/templates/tpl_1/sync"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(success_envelope(json!({ "jobId": "job_sync_1" }))),
        )
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/templates/tpl_1/sync-status"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!([
                { "nodeId": "node_1", "nodeName": "Node 1", "status": "synced" }
            ]))),
        )
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/groups/grp_1/template-rollout"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({ "started": true }))),
        )
        .mount(&server)
        .await;

    let work = tempdir().unwrap();
    let tpl_dir = work.path().join("tpl");
    fs::create_dir_all(&tpl_dir).unwrap();
    fs::write(tpl_dir.join("server.properties"), "motd=v2").unwrap();
    let cfg_path = work.path().join("config.json");
    save_authenticated_config(&cfg_path, &server.uri(), AuthKind::Jwt, "tok_deploy");

    let json_ctx = test_context(server.uri(), cfg_path.clone());
    run_with_intervals(
        &json_ctx,
        &DeployArgs {
            group_id: "grp_1".to_string(),
            dir: tpl_dir.clone(),
            mode: "gradual".to_string(),
            watch: true,
            clear: true,
        },
        Duration::from_millis(5),
        Duration::from_secs(5),
        Duration::from_secs(5),
    )
    .await
    .unwrap();

    let human_ctx = CommandContext::new(GlobalArgs {
        host: Some(server.uri()),
        config: Some(cfg_path.clone()),
        json: false,
        quiet: true,
        no_color: true,
        ..Default::default()
    });
    run_with_intervals(
        &human_ctx,
        &DeployArgs {
            group_id: "grp_1".to_string(),
            dir: tpl_dir,
            mode: "full".to_string(),
            watch: false,
            clear: false,
        },
        Duration::from_millis(5),
        Duration::from_secs(5),
        Duration::from_secs(5),
    )
    .await
    .unwrap();

    cleanup_config(&cfg_path);
}
