use super::{create, delete, entrypoint, get, list, sync, upload_zip};
use crate::cli::{CommandContext, GlobalArgs, TemplateCreateArgs};
use crate::commands::test_support::{
    cleanup_config, confirmed_test_context, dry_run_test_context, init_test_output,
    save_authenticated_config, success_envelope, test_context,
};
use crate::config::AuthKind;
use crate::error::CliError;
use serde_json::json;
use std::fs;
use std::path::PathBuf;
use tempfile::tempdir;
use wiremock::matchers::{body_json, body_string_contains, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const MINIMAL_ZIP_BYTES: &[u8] =
    b"PK\x05\x06\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00";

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

fn template_fixture(id: &str) -> serde_json::Value {
    json!({
        "id": id,
        "name": "Lobby Base",
        "description": "Default lobby template",
        "serverSoftware": "paper",
        "minecraftVersion": "1.21.4",
        "category": "lobby",
        "type": "lobby",
        "version": "1.21.4",
        "entryPointJar": "paper.jar",
        "totalSize": 1048576,
        "fileCount": 12,
        "checksum": "abc123def45678901234567890",
        "revision": 3,
        "createdAt": "2026-05-01T10:00:00Z",
        "updatedAt": "2026-05-01T12:00:00Z",
        "allowedNodeIds": [],
        "defaultConfig": { "memory": 2048 }
    })
}

#[tokio::test]
async fn templates_full_lifecycle_including_zip_upload_entrypoint_and_sync() {
    init_test_output();

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/templates"))
        .and(header("authorization", "Bearer stub-access-token"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(success_envelope(json!([template_fixture("tpl_1")]))),
        )
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/templates/tpl_1"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(template_fixture("tpl_1"))),
        )
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/templates"))
        .and(body_json(json!({
            "name": "Lobby Base",
            "defaultConfig": { "memory": 2048, "maxPlayers": 50 },
            "serverSoftware": "paper",
            "minecraftVersion": "1.21.4",
            "category": "lobby"
        })))
        .respond_with(
            ResponseTemplate::new(201).set_body_json(success_envelope(template_fixture("tpl_1"))),
        )
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/templates/tpl_1/files/extract-zip"))
        .and(body_string_contains("name=\"zipFile\""))
        .and(body_string_contains("name=\"clearExisting\""))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "uploadedCount": 2,
                "files": [],
                "totalSize": 2048,
                "fileCount": 2
            }))),
        )
        .mount(&server)
        .await;

    Mock::given(method("PUT"))
        .and(path("/api/templates/tpl_1/entrypoint"))
        .and(body_json(json!({ "entryPointJar": "server.jar" })))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(template_fixture("tpl_1"))),
        )
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/templates/tpl_1/sync"))
        .and(body_json(json!({ "syncAll": true, "nodeIds": [] })))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({ "jobId": "job_9" }))),
        )
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/templates/tpl_1/sync"))
        .and(body_json(
            json!({ "syncAll": false, "nodeIds": ["node_1"] }),
        ))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(success_envelope(json!({ "jobId": "job_10" }))),
        )
        .mount(&server)
        .await;

    Mock::given(method("DELETE"))
        .and(path("/api/templates/tpl_1"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(serde_json::Value::Null)),
        )
        .mount(&server)
        .await;

    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");
    let zip_path = temp_dir.path().join("bundle.zip");
    fs::write(&zip_path, MINIMAL_ZIP_BYTES).unwrap();
    save_authenticated_config(
        config_path.as_path(),
        &server.uri(),
        AuthKind::Jwt,
        "stub-access-token",
    );

    let create_args = TemplateCreateArgs {
        name: "Lobby Base".to_string(),
        description: None,
        software: Some("paper".to_string()),
        mc_version: Some("1.21.4".to_string()),
        category: Some("lobby".to_string()),
        template_type: None,
        memory: 2048,
        max_players: Some(50),
        java_path: None,
        jvm_args: Vec::new(),
        server_args: Vec::new(),
        allowed_nodes: Vec::new(),
    };

    let dry_ctx = dry_run_test_context(server.uri(), config_path.clone());
    create(&dry_ctx, &create_args).await.unwrap();
    upload_zip(&dry_ctx, "tpl_1", zip_path.as_path(), true)
        .await
        .unwrap();
    entrypoint(&dry_ctx, "tpl_1", Some("server.jar".to_string()), false)
        .await
        .unwrap();
    sync(&dry_ctx, "tpl_1", true, &[]).await.unwrap();
    delete(&dry_ctx, "tpl_1", false).await.unwrap();

    let ctx = test_context(server.uri(), config_path.clone());
    list(&ctx).await.unwrap();
    get(&ctx, "tpl_1").await.unwrap();
    create(&ctx, &create_args).await.unwrap();
    upload_zip(&ctx, "tpl_1", zip_path.as_path(), true)
        .await
        .unwrap();
    entrypoint(&ctx, "tpl_1", Some("server.jar".to_string()), false)
        .await
        .unwrap();
    sync(&ctx, "tpl_1", true, &[]).await.unwrap();
    sync(&ctx, "tpl_1", false, &["node_1".to_string()])
        .await
        .unwrap();

    let confirm_ctx = confirmed_test_context(server.uri(), config_path.clone());
    delete(&confirm_ctx, "tpl_1", true).await.unwrap();

    assert!(sync(&ctx, "tpl_1", false, &[]).await.is_err());

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn templates_human_rendering_covers_node_sync_optional_fields_and_clear_entrypoint() {
    init_test_output();

    let server = MockServer::start().await;
    let mut synced_tpl = template_fixture("tpl_1");
    synced_tpl["nodeSync"] = json!([
        {
            "nodeId": "node_1234567890",
            "nodeName": "EU-1",
            "status": "online",
            "syncedAt": "2026-05-01T12:00:00Z"
        },
        {
            "nodeId": "node_2",
            "nodeName": "EU-2",
            "status": "offline",
            "syncedAt": null
        }
    ]);
    let mut cleared_tpl = template_fixture("tpl_1");
    cleared_tpl["entryPointJar"] = json!(null);
    cleared_tpl["serverSoftware"] = json!(null);
    cleared_tpl["minecraftVersion"] = json!(null);
    cleared_tpl["version"] = json!(null);
    cleared_tpl["category"] = json!(null);

    Mock::given(method("GET"))
        .and(path("/api/templates"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!([
                synced_tpl.clone(),
                cleared_tpl.clone()
            ]))),
        )
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/templates/tpl_1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_envelope(synced_tpl)))
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/templates"))
        .and(body_json(json!({
            "name": "Full Template",
            "description": "All options set",
            "serverSoftware": "purpur",
            "minecraftVersion": "1.21.4",
            "category": "survival",
            "type": "java",
            "allowedNodeIds": ["node_1", "node_2"],
            "defaultConfig": {
                "memory": 4096,
                "maxPlayers": 100,
                "javaPath": "/usr/bin/java",
                "jvmArgs": ["-Xms2G"],
                "serverArgs": ["nogui"]
            }
        })))
        .respond_with(
            ResponseTemplate::new(201).set_body_json(success_envelope(template_fixture("tpl_2"))),
        )
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/templates/tpl_2/files/extract-zip"))
        .and(body_string_contains("name=\"zipFile\""))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "uploadedCount": 5,
                "files": [],
                "totalSize": 8192,
                "fileCount": 5
            }))),
        )
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("PUT"))
        .and(path("/api/templates/tpl_2/entrypoint"))
        .and(body_json(json!({ "entryPointJar": null })))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_envelope(cleared_tpl)))
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/templates/tpl_2/sync"))
        .and(body_json(
            json!({ "syncAll": false, "nodeIds": ["node_1"] }),
        ))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({ "jobId": "job_2" }))),
        )
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("DELETE"))
        .and(path("/api/templates/tpl_2"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(serde_json::Value::Null)),
        )
        .expect(1)
        .mount(&server)
        .await;

    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");
    let zip_path = temp_dir.path().join("full.zip");
    fs::write(&zip_path, MINIMAL_ZIP_BYTES).unwrap();
    save_authenticated_config(
        config_path.as_path(),
        &server.uri(),
        AuthKind::Jwt,
        "stub-access-token",
    );

    let human_ctx = human_context(server.uri(), config_path.clone());
    list(&human_ctx).await.unwrap();
    get(&human_ctx, "tpl_1").await.unwrap();
    create(
        &human_ctx,
        &TemplateCreateArgs {
            name: "Full Template".to_string(),
            description: Some("All options set".to_string()),
            software: Some("purpur".to_string()),
            mc_version: Some("1.21.4".to_string()),
            category: Some("survival".to_string()),
            template_type: Some("java".to_string()),
            memory: 4096,
            max_players: Some(100),
            java_path: Some("/usr/bin/java".to_string()),
            jvm_args: vec!["-Xms2G".to_string()],
            server_args: vec!["nogui".to_string()],
            allowed_nodes: vec!["node_1".to_string(), "node_2".to_string()],
        },
    )
    .await
    .unwrap();
    upload_zip(&human_ctx, "tpl_2", zip_path.as_path(), false)
        .await
        .unwrap();
    entrypoint(&human_ctx, "tpl_2", None, true).await.unwrap();
    sync(&human_ctx, "tpl_2", false, &["node_1".to_string()])
        .await
        .unwrap();
    delete(&human_ctx, "tpl_2", true).await.unwrap();

    // Empty template list in human mode
    let empty_server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/templates"))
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
async fn templates_validation_url_encoding_and_http_errors() {
    init_test_output();

    let tricky_id = "tpl 1?a=1#b";
    let encoded_id = "tpl%201%3Fa%3D1%23b";

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("/api/templates/{encoded_id}")))
        .respond_with(ResponseTemplate::new(404).set_body_json(json!({
            "success": false,
            "error": { "code": "NOT_FOUND", "message": "Template not found" }
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path(format!("/api/templates/{encoded_id}/entrypoint")))
        .respond_with(ResponseTemplate::new(403).set_body_json(json!({
            "success": false,
            "error": { "code": "FORBIDDEN", "message": "Permission denied" }
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(format!("/api/templates/{encoded_id}/sync")))
        .respond_with(ResponseTemplate::new(409).set_body_json(json!({
            "success": false,
            "error": { "code": "CONFLICT", "message": "Sync already in progress" }
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(format!(
            "/api/templates/{encoded_id}/files/extract-zip"
        )))
        .respond_with(ResponseTemplate::new(500).set_body_json(json!({
            "success": false,
            "error": { "code": "INTERNAL", "message": "Extraction failed" }
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path(format!("/api/templates/{encoded_id}")))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({
            "success": false,
            "error": { "code": "UNAUTHORIZED", "message": "Session expired" }
        })))
        .expect(1)
        .mount(&server)
        .await;

    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");
    let valid_zip = temp_dir.path().join("ok.zip");
    let empty_zip = temp_dir.path().join("empty.zip");
    fs::write(&valid_zip, MINIMAL_ZIP_BYTES).unwrap();
    fs::write(&empty_zip, b"").unwrap();
    save_authenticated_config(
        config_path.as_path(),
        &server.uri(),
        AuthKind::Jwt,
        "stub-access-token",
    );
    let ctx = confirmed_test_context(server.uri(), config_path.clone());

    // Create validation failures
    let base_create = TemplateCreateArgs {
        name: "Valid".to_string(),
        description: None,
        software: None,
        mc_version: None,
        category: None,
        template_type: None,
        memory: 1024,
        max_players: None,
        java_path: None,
        jvm_args: Vec::new(),
        server_args: Vec::new(),
        allowed_nodes: Vec::new(),
    };
    let mut bad_name = base_create.clone();
    bad_name.name = "   ".to_string();
    assert!(matches!(
        create(&ctx, &bad_name).await.unwrap_err(),
        CliError::Config(_)
    ));
    let mut bad_mem = base_create;
    bad_mem.memory = 256;
    assert!(matches!(
        create(&ctx, &bad_mem).await.unwrap_err(),
        CliError::Config(_)
    ));

    // Upload zip validation failures
    assert!(matches!(
        upload_zip(
            &ctx,
            "tpl_1",
            temp_dir.path().join("missing.zip").as_path(),
            false
        )
        .await
        .unwrap_err(),
        CliError::Config(_)
    ));
    assert!(matches!(
        upload_zip(&ctx, "tpl_1", empty_zip.as_path(), false)
            .await
            .unwrap_err(),
        CliError::Config(_)
    ));

    // Entrypoint validation failures
    assert!(matches!(
        entrypoint(&ctx, "tpl_1", None, false).await.unwrap_err(),
        CliError::Config(_)
    ));
    assert!(matches!(
        entrypoint(&ctx, "tpl_1", Some("   ".to_string()), false)
            .await
            .unwrap_err(),
        CliError::Config(_)
    ));
    assert!(matches!(
        entrypoint(&ctx, "tpl_1", Some("../../evil.jar".to_string()), false)
            .await
            .unwrap_err(),
        CliError::Config(_)
    ));
    assert!(matches!(
        entrypoint(&ctx, "tpl_1", Some("sub\\..\\evil.jar".to_string()), false)
            .await
            .unwrap_err(),
        CliError::Config(_)
    ));

    // Invalid IDs & traversal rejection + encoded special IDs + HTTP error propagation
    for bad_id in ["..", "../tpl", "tpl/1", "tpl\\1"] {
        assert!(matches!(
            get(&ctx, bad_id).await.unwrap_err(),
            CliError::Config(_)
        ));
    }
    assert!(matches!(
        get(&ctx, tricky_id).await.unwrap_err(),
        CliError::NotFound(_)
    ));
    assert!(matches!(
        entrypoint(&ctx, tricky_id, Some("paper.jar".to_string()), false)
            .await
            .unwrap_err(),
        CliError::Forbidden(_)
    ));
    assert!(matches!(
        sync(&ctx, tricky_id, true, &[]).await.unwrap_err(),
        CliError::Api(_)
    ));
    assert!(matches!(
        upload_zip(&ctx, tricky_id, valid_zip.as_path(), false)
            .await
            .unwrap_err(),
        CliError::Api(_)
    ));
    assert!(matches!(
        delete(&ctx, tricky_id, true).await.unwrap_err(),
        CliError::Auth(_)
    ));

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn templates_streaming_zip_upload_preserves_multi_chunk_payload() {
    init_test_output();

    let server = MockServer::start().await;
    let mut big_zip = MINIMAL_ZIP_BYTES.to_vec();
    big_zip.resize(131_072, b'Z');
    big_zip.extend_from_slice(b"TEMPLATE-ZIP-STREAM-TAIL");

    Mock::given(method("POST"))
        .and(path("/api/templates/tpl_stream/files/extract-zip"))
        .and(body_string_contains("name=\"zipFile\""))
        .and(body_string_contains("TEMPLATE-ZIP-STREAM-TAIL"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "uploadedCount": 1,
                "files": [],
                "totalSize": 131096,
                "fileCount": 1
            }))),
        )
        .expect(1)
        .mount(&server)
        .await;

    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");
    let zip_path = temp_dir.path().join("large-template.zip");
    fs::write(&zip_path, &big_zip).unwrap();
    save_authenticated_config(
        config_path.as_path(),
        &server.uri(),
        AuthKind::Jwt,
        "stub-access-token",
    );

    let ctx = test_context(server.uri(), config_path.clone());
    upload_zip(&ctx, "tpl_stream", zip_path.as_path(), false)
        .await
        .unwrap();

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn templates_list_paginated_forwards_query_params() {
    init_test_output();
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/templates"))
        .and(wiremock::matchers::query_param("limit", "15"))
        .and(wiremock::matchers::query_param("offset", "0"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "success": true,
            "data": [],
            "pagination": { "total": 20, "limit": 15, "offset": 0, "hasMore": true }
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
            limit: Some(15),
            offset: Some(0),
        },
    )
    .await
    .unwrap();
    cleanup_config(config_path.as_path());
}

#[test]
fn compute_local_diff_classifies_added_modified_removed_and_unchanged() {
    use crate::types::{TemplateFileMeta, TemplateManifestResponse};
    let dir = tempdir().unwrap();
    std::fs::write(dir.path().join("same.txt"), "hello").unwrap();
    std::fs::write(dir.path().join("changed.txt"), "new-body").unwrap();
    std::fs::write(dir.path().join("added.txt"), "brand-new").unwrap();
    let same_hash = super::compute_file_sha256(&dir.path().join("same.txt")).unwrap();

    let manifest = TemplateManifestResponse {
        template_id: "tpl_1".to_string(),
        template_name: "Lobby".to_string(),
        version: Some("1.21.4".to_string()),
        revision: 4,
        files: vec![
            TemplateFileMeta {
                path: "same.txt".to_string(),
                size: 5,
                checksum: format!("sha256:{}", same_hash),
                uploaded_at: String::new(),
                is_directory: false,
            },
            TemplateFileMeta {
                path: "changed.txt".to_string(),
                size: 8,
                checksum: "0000deadbeef".to_string(),
                uploaded_at: String::new(),
                is_directory: false,
            },
            TemplateFileMeta {
                path: "removed.txt".to_string(),
                size: 12,
                checksum: "1111cafe".to_string(),
                uploaded_at: String::new(),
                is_directory: false,
            },
            TemplateFileMeta {
                path: "plugins".to_string(),
                size: 0,
                checksum: String::new(),
                uploaded_at: String::new(),
                is_directory: true,
            },
        ],
        total_size: 25,
        checksum: None,
        entry_point_jar: None,
        generated_at: None,
    };

    let report = super::compute_local_diff(dir.path(), &manifest).unwrap();
    assert_eq!(report.summary.added, 1);
    assert_eq!(report.summary.modified, 1);
    assert_eq!(report.summary.removed, 1);
    assert_eq!(report.summary.unchanged, 1);
    assert_eq!(report.added[0].path, "added.txt");
    assert_eq!(report.modified[0].path, "changed.txt");
    assert_eq!(report.removed[0].path, "removed.txt");
}

#[test]
fn compute_fleet_drift_identifies_drifted_groups_and_stale_servers() {
    use crate::types::{Server, ServerGroup, Template};

    let tpl: Template = serde_json::from_value(serde_json::json!({
        "id": "tpl_1",
        "name": "Lobby Template",
        "type": "lobby",
        "revision": 5,
        "fileCount": 10,
        "totalSize": 1024,
        "createdAt": "2026-05-01T10:00:00Z"
    }))
    .unwrap();
    let groups: Vec<ServerGroup> = serde_json::from_value(serde_json::json!([
        {
            "id": "grp_1",
            "name": "Lobbies",
            "type": "lobby",
            "templateId": "tpl_1",
            "status": "active",
            "mode": "dynamic",
            "servers": ["srv_1", "srv_2"],
            "templateDeploy": { "templateId": "tpl_1", "revision": 4 },
            "templateDrift": {
                "detected": true,
                "deployedRevision": 4,
                "currentRevision": 5,
                "staleServerCount": 1,
                "rolloutActive": false
            },
            "createdAt": "2026-05-01T10:00:00Z"
        },
        {
            "id": "grp_other",
            "name": "Other",
            "type": "game",
            "templateId": "tpl_other",
            "status": "active",
            "mode": "dynamic",
            "servers": [],
            "createdAt": "2026-05-01T10:00:00Z"
        }
    ]))
    .unwrap();
    let servers: Vec<Server> = serde_json::from_value(serde_json::json!([
        {
            "id": "srv_1",
            "name": "Lobby-1",
            "groupId": "grp_1",
            "nodeId": "node_1",
            "type": "paper",
            "status": "running",
            "templateId": "tpl_1",
            "templateRevision": 5,
            "createdAt": "2026-05-01T10:00:00Z"
        },
        {
            "id": "srv_2",
            "name": "Lobby-2",
            "groupId": "grp_1",
            "nodeId": "node_1",
            "type": "paper",
            "status": "running",
            "templateId": "tpl_1",
            "templateRevision": 4,
            "createdAt": "2026-05-01T10:00:00Z"
        }
    ]))
    .unwrap();

    let report = super::compute_fleet_drift(&tpl, &groups, &servers);
    assert!(report.has_drift);
    assert_eq!(report.groups.len(), 1);
    assert_eq!(report.total_servers, 2);
    assert_eq!(report.up_to_date_servers, 1);
    assert_eq!(report.stale_servers.len(), 1);
    assert_eq!(report.stale_servers[0].server_id, "srv_2");
}

#[tokio::test]
async fn template_diff_local_and_fleet_modes_work_via_rest() {
    init_test_output();
    let server = MockServer::start().await;

    let work = tempdir().unwrap();
    let local_dir = work.path().join("tpl");
    std::fs::create_dir_all(&local_dir).unwrap();
    std::fs::write(local_dir.join("server.properties"), "motd=v2").unwrap();
    std::fs::write(local_dir.join("added.txt"), "new").unwrap();

    Mock::given(method("GET"))
        .and(path("/api/templates/tpl_1/manifest"))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_envelope(
            serde_json::json!({
                "templateId": "tpl_1",
                "templateName": "Lobby",
                "version": "1.21.4",
                "revision": 3,
                "files": [
                    { "path": "server.properties", "size": 7, "checksum": "badhash" },
                    { "path": "old.txt", "size": 3, "checksum": "aaa" }
                ],
                "totalSize": 10
            }),
        )))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/templates/tpl_1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_envelope(
            serde_json::json!({
                "id": "tpl_1",
                "name": "Lobby",
                "type": "lobby",
                "revision": 3,
                "fileCount": 2,
                "totalSize": 10,
                "createdAt": "2026-05-01T10:00:00Z"
            }),
        )))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/groups"))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_envelope(
            serde_json::json!([
                {
                    "id": "grp_1",
                    "name": "Lobbies",
                    "type": "lobby",
                    "templateId": "tpl_1",
                    "status": "active",
                    "mode": "dynamic",
                    "servers": ["srv_1"],
                    "templateDrift": {
                        "detected": true,
                        "deployedRevision": 2,
                        "currentRevision": 3,
                        "staleServerCount": 1,
                        "rolloutActive": false
                    },
                    "createdAt": "2026-05-01T10:00:00Z"
                }
            ]),
        )))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/servers"))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_envelope(
            serde_json::json!([
                {
                    "id": "srv_1",
                    "name": "Lobby-1",
                    "groupId": "grp_1",
                    "nodeId": "node_1",
                    "type": "paper",
                    "status": "running",
                    "templateId": "tpl_1",
                    "templateRevision": 2,
                    "createdAt": "2026-05-01T10:00:00Z"
                }
            ]),
        )))
        .mount(&server)
        .await;

    let config_path = work.path().join("config.json");
    save_authenticated_config(&config_path, &server.uri(), AuthKind::Jwt, "tok_diff");

    for ctx in [
        test_context(server.uri(), config_path.clone()),
        human_context(server.uri(), config_path.clone()),
    ] {
        super::diff(&ctx, "tpl_1", Some(local_dir.as_path()))
            .await
            .unwrap();
        super::diff(&ctx, "tpl_1", None).await.unwrap();
    }

    cleanup_config(config_path.as_path());
}

#[test]
fn format_rollout_group_entry_supports_strings_and_objects() {
    assert_eq!(
        super::format_rollout_group_entry(&serde_json::json!("grp_1")),
        "grp_1"
    );
    assert_eq!(
        super::format_rollout_group_entry(&serde_json::json!({
            "groupId": "grp_1",
            "groupName": "Lobbies"
        })),
        "Lobbies (grp_1)"
    );
    assert_eq!(
        super::format_rollout_group_entry(&serde_json::json!({
            "groupId": "grp_2",
            "groupName": "Arenas",
            "reason": "rollout_active"
        })),
        "Arenas (grp_2) [rollout_active]"
    );
    assert_eq!(
        super::format_rollout_group_entry(&serde_json::json!({ "id": "grp_3" })),
        "grp_3"
    );
    assert_eq!(
        super::format_rollout_group_entry(&serde_json::json!(42)),
        "42"
    );
}

#[tokio::test]
async fn template_rollout_stale_validates_dry_runs_and_renders_outcomes() {
    init_test_output();
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/api/templates/tpl_1/rollout-stale"))
        .and(wiremock::matchers::body_json(serde_json::json!({
            "mode": "gradual"
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_envelope(
            serde_json::json!({
                "triggeredGroups": [
                    { "groupId": "grp_1", "groupName": "Lobbies" }
                ],
                "skippedGroups": [
                    { "groupId": "grp_2", "groupName": "Arenas", "reason": "rollout_active" }
                ]
            }),
        )))
        .expect(2)
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/templates/tpl_empty/rollout-stale"))
        .and(wiremock::matchers::body_json(serde_json::json!({
            "mode": "full"
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_envelope(
            serde_json::json!({
                "triggeredGroups": [],
                "skippedGroups": []
            }),
        )))
        .expect(1)
        .mount(&server)
        .await;

    let work = tempdir().unwrap();
    let config_path = work.path().join("config.json");
    save_authenticated_config(&config_path, &server.uri(), AuthKind::Jwt, "tok_roll");

    let json_ctx = test_context(server.uri(), config_path.clone());
    let human_ctx = human_context(server.uri(), config_path.clone());
    let dry_ctx = dry_run_test_context(server.uri(), config_path.clone());

    assert!(matches!(
        super::rollout_stale(&json_ctx, "tpl_1", "canary")
            .await
            .unwrap_err(),
        CliError::Config(_)
    ));
    assert!(matches!(
        super::rollout_stale(&json_ctx, "../bad", "gradual")
            .await
            .unwrap_err(),
        CliError::Config(_)
    ));

    super::rollout_stale(&dry_ctx, "tpl_1", "gradual")
        .await
        .unwrap();
    super::rollout_stale(&json_ctx, "tpl_1", "GRADUAL")
        .await
        .unwrap();
    super::rollout_stale(&human_ctx, "tpl_1", "gradual")
        .await
        .unwrap();
    super::rollout_stale(&human_ctx, "tpl_empty", "full")
        .await
        .unwrap();

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn template_update_sets_and_clears_allowed_nodes() {
    init_test_output();
    let server = MockServer::start().await;

    Mock::given(method("PUT"))
        .and(path("/api/templates/tpl_1"))
        .and(wiremock::matchers::body_json(serde_json::json!({
            "allowedNodeIds": ["node_1"]
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_envelope(
            serde_json::json!({
                "id": "tpl_1",
                "name": "Lobby",
                "type": "lobby",
                "revision": 3,
                "fileCount": 2,
                "totalSize": 10,
                "createdAt": "2026-05-01T10:00:00Z"
            }),
        )))
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("PUT"))
        .and(path("/api/templates/tpl_2"))
        .and(wiremock::matchers::body_json(serde_json::json!({
            "allowedNodeIds": []
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_envelope(
            serde_json::json!({
                "id": "tpl_2",
                "name": "Lobby2",
                "type": "lobby",
                "revision": 3,
                "fileCount": 2,
                "totalSize": 10,
                "createdAt": "2026-05-01T10:00:00Z"
            }),
        )))
        .expect(1)
        .mount(&server)
        .await;

    let work = tempdir().unwrap();
    let config_path = work.path().join("config.json");
    save_authenticated_config(&config_path, &server.uri(), AuthKind::Jwt, "tok_upd");
    let ctx = test_context(server.uri(), config_path.clone());

    let pin_args = crate::cli::TemplateUpdateArgs {
        id: "tpl_1".to_string(),
        name: None,
        description: None,
        software: None,
        mc_version: None,
        category: None,
        template_type: None,
        allowed_nodes: vec!["node_1".to_string()],
        clear_allowed_nodes: false,
    };
    super::update(&ctx, &pin_args).await.unwrap();

    let clear_args = crate::cli::TemplateUpdateArgs {
        id: "tpl_2".to_string(),
        name: None,
        description: None,
        software: None,
        mc_version: None,
        category: None,
        template_type: None,
        allowed_nodes: Vec::new(),
        clear_allowed_nodes: true,
    };
    super::update(&ctx, &clear_args).await.unwrap();

    let empty_args = crate::cli::TemplateUpdateArgs {
        id: "tpl_1".to_string(),
        name: None,
        description: None,
        software: None,
        mc_version: None,
        category: None,
        template_type: None,
        allowed_nodes: Vec::new(),
        clear_allowed_nodes: false,
    };
    assert!(matches!(
        super::update(&ctx, &empty_args).await.unwrap_err(),
        CliError::Config(_)
    ));

    cleanup_config(config_path.as_path());
}
