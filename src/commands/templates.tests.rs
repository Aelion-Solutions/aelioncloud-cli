use super::{create, delete, entrypoint, get, list, sync, upload_zip};
use crate::cli::TemplateCreateArgs;
use crate::commands::test_support::{
    cleanup_config, confirmed_test_context, dry_run_test_context, init_test_output,
    save_authenticated_config, success_envelope, test_context,
};
use crate::config::AuthKind;
use serde_json::json;
use std::fs;
use tempfile::tempdir;
use wiremock::matchers::{body_json, body_string_contains, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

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
        "checksum": "abc123def456",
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
    fs::write(
        &zip_path,
        b"PK\x05\x06\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00",
    )
    .unwrap();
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
