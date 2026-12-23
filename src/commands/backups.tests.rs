use super::{create, delete, list, panel_export, restore};
use crate::cli::{BackupCreateArgs, BackupRestoreArgs};
use crate::commands::test_support::{
    cleanup_config, confirmed_test_context, dry_run_test_context, init_test_output,
    save_authenticated_config, success_envelope, test_context,
};
use crate::config::AuthKind;
use serde_json::json;
use std::fs;
use tempfile::tempdir;
use wiremock::matchers::{body_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[tokio::test]
async fn server_backups_and_panel_export_work() {
    init_test_output();

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/servers/srv_1/backups"))
        .and(header("authorization", "Bearer stub-access-token"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!([{
                "id": "snap_1",
                "snapshotId": "snap_1",
                "serverId": "srv_1",
                "serverName": "Lobby",
                "timestamp": "2026-05-01T12:00:00Z",
                "size": 4096,
                "compressed": true,
                "status": "completed"
            }]))),
        )
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/servers/srv_1/backups"))
        .and(body_json(json!({
            "options": {
                "includeWorlds": true,
                "includeLogs": false,
                "includeCache": false,
                "compress": true
            }
        })))
        .respond_with(
            ResponseTemplate::new(201).set_body_json(success_envelope(json!({ "id": "snap_2" }))),
        )
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/servers/srv_1/backups/snap_1/restore"))
        .and(body_json(json!({
            "options": {
                "createSnapshot": true,
                "autoStart": true
            }
        })))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(serde_json::Value::Null)),
        )
        .mount(&server)
        .await;

    Mock::given(method("DELETE"))
        .and(path("/api/servers/srv_1/backups/snap_1"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(serde_json::Value::Null)),
        )
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/backup/full"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "version": "2.0",
                "exportedAt": "2026-05-01T12:00:00Z"
            }))),
        )
        .mount(&server)
        .await;

    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");
    let export_path = temp_dir.path().join("panel-backup.json");
    save_authenticated_config(
        config_path.as_path(),
        &server.uri(),
        AuthKind::Jwt,
        "stub-access-token",
    );

    let create_args = BackupCreateArgs {
        server: "srv_1".to_string(),
        no_worlds: false,
        include_logs: false,
        include_cache: false,
        no_compress: false,
    };
    let restore_args = BackupRestoreArgs {
        server: "srv_1".to_string(),
        snapshot_id: "snap_1".to_string(),
        no_pre_snapshot: false,
        no_auto_start: false,
        force: true,
    };

    let dry_ctx = dry_run_test_context(server.uri(), config_path.clone());
    create(&dry_ctx, &create_args).await.unwrap();
    restore(&dry_ctx, &restore_args).await.unwrap();
    delete(&dry_ctx, "srv_1", "snap_1", true).await.unwrap();

    let ctx = test_context(server.uri(), config_path.clone());
    list(&ctx, "srv_1").await.unwrap();
    create(&ctx, &create_args).await.unwrap();
    panel_export(&ctx, Some(export_path.as_path()))
        .await
        .unwrap();
    assert!(fs::read_to_string(&export_path).unwrap().contains("2.0"));

    let confirm_ctx = confirmed_test_context(server.uri(), config_path.clone());
    restore(&confirm_ctx, &restore_args).await.unwrap();
    delete(&confirm_ctx, "srv_1", "snap_1", true).await.unwrap();

    cleanup_config(config_path.as_path());
}
