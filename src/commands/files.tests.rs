use super::{delete, download, list, mkdir, normalize_remote_path, read, upload, write};
use crate::cli::FileTargetArgs;
use crate::commands::test_support::{
    cleanup_config, confirmed_test_context, dry_run_test_context, init_test_output,
    save_authenticated_config, success_envelope, test_context,
};
use crate::config::AuthKind;
use serde_json::json;
use std::fs;
use tempfile::tempdir;
use wiremock::matchers::{body_json, body_string_contains, header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[test]
fn normalize_remote_path_strips_leading_and_trailing_slashes() {
    assert_eq!(normalize_remote_path("/"), "");
    assert_eq!(normalize_remote_path("."), "");
    assert_eq!(
        normalize_remote_path("/plugins/config.yml"),
        "plugins/config.yml"
    );
    assert_eq!(normalize_remote_path("plugins\\foo\\"), "plugins/foo");
}

#[tokio::test]
async fn server_file_operations_work_end_to_end() {
    init_test_output();

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/servers/srv_1/files"))
        .and(header("authorization", "Bearer stub-access-token"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!([
                {
                    "name": "server.properties",
                    "path": "server.properties",
                    "type": "file",
                    "size": 128,
                    "modified": "2026-05-01T10:00:00Z"
                }
            ]))),
        )
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/servers/srv_1/files/content"))
        .and(query_param("path", "server.properties"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "path": "server.properties",
                "content": "motd=Hello",
                "encoding": "utf-8"
            }))),
        )
        .mount(&server)
        .await;

    Mock::given(method("PUT"))
        .and(path("/api/servers/srv_1/files/content"))
        .and(body_json(json!({
            "path": "server.properties",
            "content": "motd=Updated",
            "encoding": "utf-8"
        })))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(serde_json::Value::Null)),
        )
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/servers/srv_1/files/directories"))
        .and(body_json(json!({ "path": "plugins/custom" })))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(serde_json::Value::Null)),
        )
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/servers/srv_1/files"))
        .and(body_string_contains("name=\"files\""))
        .and(body_string_contains("name=\"targetPath\""))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "uploadedCount": 1,
                "uploadedFiles": ["plugins/demo.jar"]
            }))),
        )
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/servers/srv_1/files/download"))
        .and(query_param("path", "server.properties"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(b"motd=Downloaded".to_vec()))
        .mount(&server)
        .await;

    Mock::given(method("DELETE"))
        .and(path("/api/servers/srv_1/files"))
        .and(query_param("path", "old.log"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(serde_json::Value::Null)),
        )
        .mount(&server)
        .await;

    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");
    let local_upload = temp_dir.path().join("demo.jar");
    let local_download = temp_dir.path().join("downloaded.properties");
    fs::write(&local_upload, b"jar-bytes").unwrap();
    save_authenticated_config(
        config_path.as_path(),
        &server.uri(),
        AuthKind::Jwt,
        "stub-access-token",
    );

    let target = FileTargetArgs {
        server: Some("srv_1".to_string()),
        template: None,
    };

    let dry_ctx = dry_run_test_context(server.uri(), config_path.clone());
    write(
        &dry_ctx,
        &target,
        "server.properties",
        Some("motd=Dry".to_string()),
        None,
        false,
    )
    .await
    .unwrap();
    mkdir(&dry_ctx, &target, "plugins/custom").await.unwrap();

    let ctx = confirmed_test_context(server.uri(), config_path.clone());
    list(&ctx, &target, Some("/".to_string())).await.unwrap();
    read(&ctx, &target, "/server.properties").await.unwrap();
    write(
        &ctx,
        &target,
        "server.properties",
        Some("motd=Updated".to_string()),
        None,
        false,
    )
    .await
    .unwrap();
    mkdir(&ctx, &target, "plugins/custom").await.unwrap();
    upload(
        &ctx,
        &target,
        local_upload.as_path(),
        Some("plugins".to_string()),
    )
    .await
    .unwrap();
    download(
        &ctx,
        &target,
        "server.properties",
        Some(local_download.clone()),
    )
    .await
    .unwrap();
    assert_eq!(fs::read(&local_download).unwrap(), b"motd=Downloaded");
    delete(&ctx, &target, "old.log", true).await.unwrap();

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn template_file_operations_work_end_to_end() {
    init_test_output();

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/templates/tpl_1/files"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "uploadedCount": 1,
                "files": [{
                    "path": "plugins/config.yml",
                    "size": 64,
                    "checksum": "abc",
                    "uploadedAt": "2026-05-01T10:00:00Z",
                    "isDirectory": false
                }],
                "totalSize": 64,
                "fileCount": 1
            }))),
        )
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path(
            "/api/templates/tpl_1/files/plugins/config.yml/content",
        ))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "path": "plugins/config.yml",
                "content": "enabled: true",
                "size": 13
            }))),
        )
        .mount(&server)
        .await;

    Mock::given(method("PUT"))
        .and(path(
            "/api/templates/tpl_1/files/plugins/config.yml/content",
        ))
        .and(body_json(json!({ "content": "enabled: false" })))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "path": "plugins/config.yml",
                "size": 14
            }))),
        )
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/templates/tpl_1/files/folder"))
        .and(body_json(json!({ "path": "plugins/sub" })))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(serde_json::Value::Null)),
        )
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/templates/tpl_1/files/plugins/config.yml"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(b"enabled: true".to_vec()))
        .mount(&server)
        .await;

    Mock::given(method("DELETE"))
        .and(path("/api/templates/tpl_1/files/plugins/config.yml"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(serde_json::Value::Null)),
        )
        .mount(&server)
        .await;

    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");
    let download_dest = temp_dir.path().join("config.yml");
    save_authenticated_config(
        config_path.as_path(),
        &server.uri(),
        AuthKind::Jwt,
        "stub-access-token",
    );

    let target = FileTargetArgs {
        server: None,
        template: Some("tpl_1".to_string()),
    };
    let ctx = test_context(server.uri(), config_path.clone());
    list(&ctx, &target, Some("plugins".to_string()))
        .await
        .unwrap();
    read(&ctx, &target, "plugins/config.yml").await.unwrap();
    write(
        &ctx,
        &target,
        "plugins/config.yml",
        Some("enabled: false".to_string()),
        None,
        false,
    )
    .await
    .unwrap();
    mkdir(&ctx, &target, "plugins/sub").await.unwrap();
    download(
        &ctx,
        &target,
        "plugins/config.yml",
        Some(download_dest.clone()),
    )
    .await
    .unwrap();
    assert_eq!(fs::read(&download_dest).unwrap(), b"enabled: true");
    delete(&ctx, &target, "plugins/config.yml", true)
        .await
        .unwrap();

    cleanup_config(config_path.as_path());
}
