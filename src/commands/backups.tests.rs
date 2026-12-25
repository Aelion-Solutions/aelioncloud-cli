use super::{create, delete, list, panel_export, restore};
use crate::cli::{BackupCreateArgs, BackupRestoreArgs, CommandContext, GlobalArgs};
use crate::commands::test_support::{
    cleanup_config, confirmed_test_context, dry_run_test_context, init_test_output,
    save_authenticated_config, success_envelope, test_context,
};
use crate::config::AuthKind;
use crate::error::CliError;
use serde_json::{json, Value};
use std::fs;
use std::path::PathBuf;
use tempfile::tempdir;
use wiremock::matchers::{body_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn table_context(host: String, config_path: PathBuf, yes: bool) -> CommandContext {
    CommandContext::new(GlobalArgs {
        host: Some(host),
        config: Some(config_path),
        json: false,
        quiet: true,
        no_color: true,
        yes,
        ..Default::default()
    })
}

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

#[tokio::test]
async fn backups_table_mode_empty_list_flags_and_atomic_export_work() {
    init_test_output();
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/api/servers/srv_1/backups"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!([
                {
                    "id": "snap_1",
                    "snapshotId": "snap_1",
                    "serverId": "srv_1",
                    "timestamp": "2026-05-01T12:00:00Z",
                    "size": 8192,
                    "compressed": true,
                    "status": "completed"
                },
                {
                    "id": "snap_fallback_id",
                    "snapshotId": null,
                    "serverId": "srv_1",
                    "timestamp": null,
                    "createdAt": "2026-05-02T12:00:00Z",
                    "size": null,
                    "compressed": false,
                    "status": null
                },
                {
                    "id": "snap_nodate",
                    "snapshotId": null,
                    "timestamp": null,
                    "createdAt": null,
                    "size": null,
                    "compressed": false,
                    "status": "error"
                }
            ]))),
        )
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/servers/srv_1/backups"))
        .and(body_json(json!({
            "options": {
                "includeWorlds": false,
                "includeLogs": true,
                "includeCache": true,
                "compress": false
            }
        })))
        .respond_with(
            ResponseTemplate::new(201)
                .set_body_json(success_envelope(json!({ "id": "snap_custom" }))),
        )
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/servers/srv_1/backups/snap_1/restore"))
        .and(body_json(json!({
            "options": {
                "createSnapshot": false,
                "autoStart": false
            }
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_envelope(Value::Null)))
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("DELETE"))
        .and(path("/api/servers/srv_1/backups/snap_1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_envelope(Value::Null)))
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/backup/full"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "version": "2.1",
                "servers": []
            }))),
        )
        .expect(3)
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

    let tbl_ctx = table_context(server.uri(), config_path.clone(), true);
    list(&tbl_ctx, "srv_1").await.unwrap();

    create(
        &tbl_ctx,
        &BackupCreateArgs {
            server: "srv_1".to_string(),
            no_worlds: true,
            include_logs: true,
            include_cache: true,
            no_compress: true,
        },
    )
    .await
    .unwrap();

    restore(
        &tbl_ctx,
        &BackupRestoreArgs {
            server: "srv_1".to_string(),
            snapshot_id: "snap_1".to_string(),
            no_pre_snapshot: true,
            no_auto_start: true,
            force: true,
        },
    )
    .await
    .unwrap();

    delete(&tbl_ctx, "srv_1", "snap_1", true).await.unwrap();

    // Panel export to stdout (None) and atomic write to nested non-existent parent + overwrite
    panel_export(&tbl_ctx, None).await.unwrap();
    let nested_export = temp_dir
        .path()
        .join("nested")
        .join("dir")
        .join("panel.json");
    panel_export(&tbl_ctx, Some(nested_export.as_path()))
        .await
        .unwrap();
    let exported = fs::read_to_string(&nested_export).unwrap();
    assert!(exported.contains("\"version\": \"2.1\""));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&nested_export).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }
    // Overwrite existing file cleanly
    panel_export(&tbl_ctx, Some(nested_export.as_path()))
        .await
        .unwrap();

    // Empty backup list in table and JSON mode
    let empty_server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/servers/srv_empty/backups"))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_envelope(json!([]))))
        .expect(2)
        .mount(&empty_server)
        .await;
    save_authenticated_config(
        config_path.as_path(),
        &empty_server.uri(),
        AuthKind::Jwt,
        "stub-access-token",
    );
    list(
        &table_context(empty_server.uri(), config_path.clone(), true),
        "srv_empty",
    )
    .await
    .unwrap();
    list(
        &test_context(empty_server.uri(), config_path.clone()),
        "srv_empty",
    )
    .await
    .unwrap();

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn backups_reject_path_traversal_and_handle_http_errors() {
    init_test_output();
    let server = MockServer::start().await;
    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");

    // Unauthenticated requests return Auth error
    let unauth_ctx = confirmed_test_context(server.uri(), config_path.clone());
    assert!(matches!(
        list(&unauth_ctx, "srv_1").await,
        Err(CliError::Auth(_))
    ));
    assert!(matches!(
        panel_export(&unauth_ctx, None).await,
        Err(CliError::Auth(_))
    ));

    save_authenticated_config(
        config_path.as_path(),
        &server.uri(),
        AuthKind::Jwt,
        "backups-secret-token",
    );
    let ctx = confirmed_test_context(server.uri(), config_path.clone());

    for bad in [
        "", "  ", ".", "..", "../other", "a/b", "a\\b", "id\0x", "id\nx",
    ] {
        assert!(matches!(list(&ctx, bad).await, Err(CliError::Config(_))));
        assert!(matches!(
            create(
                &ctx,
                &BackupCreateArgs {
                    server: bad.to_string(),
                    no_worlds: false,
                    include_logs: false,
                    include_cache: false,
                    no_compress: false,
                },
            )
            .await,
            Err(CliError::Config(_))
        ));
        assert!(matches!(
            restore(
                &ctx,
                &BackupRestoreArgs {
                    server: bad.to_string(),
                    snapshot_id: "snap_1".to_string(),
                    no_pre_snapshot: false,
                    no_auto_start: false,
                    force: true,
                },
            )
            .await,
            Err(CliError::Config(_))
        ));
        assert!(matches!(
            restore(
                &ctx,
                &BackupRestoreArgs {
                    server: "srv_1".to_string(),
                    snapshot_id: bad.to_string(),
                    no_pre_snapshot: false,
                    no_auto_start: false,
                    force: true,
                },
            )
            .await,
            Err(CliError::Config(_))
        ));
        assert!(matches!(
            delete(&ctx, bad, "snap_1", true).await,
            Err(CliError::Config(_))
        ));
        assert!(matches!(
            delete(&ctx, "srv_1", bad, true).await,
            Err(CliError::Config(_))
        ));
    }

    // HTTP error handling across all backup endpoints
    let err_server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/servers/srv_1/backups"))
        .respond_with(ResponseTemplate::new(404).set_body_json(json!({
            "success": false,
            "error": { "code": "NOT_FOUND", "message": "Server not found" }
        })))
        .mount(&err_server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/servers/srv_1/backups"))
        .respond_with(ResponseTemplate::new(403).set_body_json(json!({
            "success": false,
            "error": { "code": "FORBIDDEN", "message": "Permission denied" }
        })))
        .mount(&err_server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/servers/srv_1/backups/snap_1/restore"))
        .respond_with(ResponseTemplate::new(409).set_body_json(json!({
            "success": false,
            "error": { "code": "CONFLICT", "message": "Restore already in progress" }
        })))
        .mount(&err_server)
        .await;
    Mock::given(method("DELETE"))
        .and(path("/api/servers/srv_1/backups/snap_1"))
        .respond_with(ResponseTemplate::new(500).set_body_json(json!({
            "success": false,
            "error": { "code": "INTERNAL", "message": "Storage unavailable" }
        })))
        .mount(&err_server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/backup/full"))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({
            "success": false,
            "error": { "code": "UNAUTHORIZED", "message": "Expired session" }
        })))
        .mount(&err_server)
        .await;

    save_authenticated_config(
        config_path.as_path(),
        &err_server.uri(),
        AuthKind::Jwt,
        "backups-secret-token",
    );
    let err_ctx = confirmed_test_context(err_server.uri(), config_path.clone());
    assert!(list(&err_ctx, "srv_1")
        .await
        .unwrap_err()
        .to_string()
        .contains("Server not found"));
    assert!(create(
        &err_ctx,
        &BackupCreateArgs {
            server: "srv_1".to_string(),
            no_worlds: false,
            include_logs: false,
            include_cache: false,
            no_compress: false,
        }
    )
    .await
    .unwrap_err()
    .to_string()
    .contains("Permission denied"));
    assert!(restore(
        &err_ctx,
        &BackupRestoreArgs {
            server: "srv_1".to_string(),
            snapshot_id: "snap_1".to_string(),
            no_pre_snapshot: false,
            no_auto_start: false,
            force: true,
        }
    )
    .await
    .unwrap_err()
    .to_string()
    .contains("Restore already in progress"));
    assert!(delete(&err_ctx, "srv_1", "snap_1", true)
        .await
        .unwrap_err()
        .to_string()
        .contains("Storage unavailable"));
    assert!(matches!(
        panel_export(&err_ctx, None).await,
        Err(CliError::Auth(_))
    ));

    cleanup_config(config_path.as_path());
}
