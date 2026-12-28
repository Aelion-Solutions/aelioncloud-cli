use super::{
    delete, download, download_with_limit, encode_remote_path_segments, list, mkdir,
    normalize_remote_path, parse_server_file_list, read, resolve_download_destination, upload,
    validate_remote_path, write,
};
use crate::api::ApiClient;
use crate::cli::{CommandContext, FileTargetArgs, GlobalArgs};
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
use wiremock::matchers::{body_json, body_string_contains, header, method, path, query_param};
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

#[test]
fn normalize_remote_path_strips_leading_and_trailing_slashes() {
    assert_eq!(normalize_remote_path("/"), "");
    assert_eq!(normalize_remote_path("."), "");
    assert_eq!(
        normalize_remote_path("/plugins/config.yml"),
        "plugins/config.yml"
    );
    assert_eq!(normalize_remote_path("plugins\\foo\\"), "plugins/foo");
    assert_eq!(
        normalize_remote_path("plugins//./sub/a.yml"),
        "plugins/sub/a.yml"
    );
}

#[test]
fn path_and_segment_encoders_block_traversal_and_encode_special_chars() {
    assert_eq!(ApiClient::encode_path_segment("srv_1").unwrap(), "srv_1");
    assert_eq!(
        ApiClient::encode_path_segment("srv 1?a=1#b%20").unwrap(),
        "srv%201%3Fa%3D1%23b%2520"
    );
    assert_eq!(ApiClient::encode_path_segment("café").unwrap(), "caf%C3%A9");

    for bad_id in [
        "",
        "   ",
        ".",
        "..",
        "../admin",
        "srv/1",
        "srv\\1",
        "a..b",
        "srv\n1",
        "srv\0null",
    ] {
        assert!(
            matches!(
                ApiClient::encode_path_segment(bad_id).unwrap_err(),
                CliError::Config(_)
            ),
            "expected Config error for {bad_id:?}"
        );
    }

    assert_eq!(validate_remote_path("/", true).unwrap(), "");
    assert_eq!(
        validate_remote_path("./plugins/a.yml", false).unwrap(),
        "plugins/a.yml"
    );
    for bad_path in [
        "..",
        "../etc/passwd",
        "plugins/../../secret",
        "plugins\\..\\secret",
        "C:\\Windows\\win.ini",
        "plugins/a\0b.yml",
        "plugins/a\nb.yml",
    ] {
        assert!(
            matches!(
                validate_remote_path(bad_path, true).unwrap_err(),
                CliError::Config(_)
            ),
            "expected Config error for {bad_path:?}"
        );
    }
    assert!(matches!(
        validate_remote_path("/", false).unwrap_err(),
        CliError::Config(_)
    ));

    assert_eq!(
        encode_remote_path_segments("plugins/my config?v=1#top%20.yml"),
        "plugins/my%20config%3Fv%3D1%23top%2520.yml"
    );
}

#[test]
fn resolve_download_destination_blocks_traversal_dirs_unsafe_names_and_symlinks() {
    let temp_dir = tempdir().unwrap();

    // Empty output rejected
    assert!(matches!(
        resolve_download_destination("a.txt", Some(PathBuf::from(""))).unwrap_err(),
        CliError::Config(_)
    ));

    // Parent traversal in --output rejected
    assert!(matches!(
        resolve_download_destination("a.txt", Some(PathBuf::from("../escape.txt"))).unwrap_err(),
        CliError::Config(_)
    ));
    assert!(matches!(
        resolve_download_destination("a.txt", Some(PathBuf::from("sub/../../escape.txt")))
            .unwrap_err(),
        CliError::Config(_)
    ));

    // Existing directory destination rejected
    assert!(matches!(
        resolve_download_destination("a.txt", Some(temp_dir.path().to_path_buf())).unwrap_err(),
        CliError::Config(_)
    ));

    // Unsafe default filename (Windows ADS / colon) rejected
    assert!(matches!(
        resolve_download_destination("plugins/evil:stream", None).unwrap_err(),
        CliError::Config(_)
    ));

    // Safe default filename derived cleanly
    assert_eq!(
        resolve_download_destination("plugins/config.yml", None).unwrap(),
        PathBuf::from("config.yml")
    );

    // Symlink target rejection (always runs on Unix; runs on Windows when symlink creation is permitted)
    let target_file = temp_dir.path().join("real.txt");
    fs::write(&target_file, b"real").unwrap();
    let link_path = temp_dir.path().join("link.txt");
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&target_file, &link_path).unwrap();
        assert!(matches!(
            resolve_download_destination("a.txt", Some(link_path)).unwrap_err(),
            CliError::Config(_)
        ));
    }
    #[cfg(windows)]
    {
        if std::os::windows::fs::symlink_file(&target_file, &link_path).is_ok() {
            assert!(matches!(
                resolve_download_destination("a.txt", Some(link_path)).unwrap_err(),
                CliError::Config(_)
            ));
        }
    }
}

#[test]
fn parse_server_file_list_handles_array_entries_wrapper_unknown_and_invalid_json() {
    let from_array = parse_server_file_list(json!([
        { "name": "a.txt", "path": "a.txt", "type": "file", "size": 10 }
    ]))
    .unwrap();
    assert_eq!(from_array.len(), 1);

    let from_entries = parse_server_file_list(json!({
        "entries": [
            { "name": "b.txt", "path": "b.txt", "type": "file", "size": 20 }
        ]
    }))
    .unwrap();
    assert_eq!(from_entries.len(), 1);

    let empty = parse_server_file_list(json!({ "unexpected": 1 })).unwrap();
    assert!(empty.is_empty());

    assert!(matches!(
        parse_server_file_list(json!([123])).unwrap_err(),
        CliError::Api(_)
    ));
    assert!(matches!(
        parse_server_file_list(json!({ "entries": "not-an-array" })).unwrap_err(),
        CliError::Api(_)
    ));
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
    upload(
        &dry_ctx,
        &target,
        local_upload.as_path(),
        Some("plugins".to_string()),
        None,
    )
    .await
    .unwrap();
    download(
        &dry_ctx,
        &target,
        "server.properties",
        Some(local_download.clone()),
    )
    .await
    .unwrap();
    delete(&dry_ctx, &target, "old.log", false).await.unwrap();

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
        None,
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

#[tokio::test]
async fn files_reject_traversal_and_invalid_args_before_network() {
    init_test_output();

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&server)
        .await;

    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");
    let local_file = temp_dir.path().join("demo.txt");
    fs::write(&local_file, b"hello").unwrap();
    save_authenticated_config(
        config_path.as_path(),
        &server.uri(),
        AuthKind::Jwt,
        "stub-access-token",
    );

    let ctx = confirmed_test_context(server.uri(), config_path.clone());

    // Neither --server nor --template, or both
    let empty_target = FileTargetArgs {
        server: None,
        template: None,
    };
    let both_target = FileTargetArgs {
        server: Some("s1".to_string()),
        template: Some("t1".to_string()),
    };
    assert!(matches!(
        list(&ctx, &empty_target, None).await.unwrap_err(),
        CliError::Config(_)
    ));
    assert!(matches!(
        list(&ctx, &both_target, None).await.unwrap_err(),
        CliError::Config(_)
    ));

    let srv_target = FileTargetArgs {
        server: Some("srv_1".to_string()),
        template: None,
    };

    // Remote path traversal blocked on every subcommand
    assert!(matches!(
        list(&ctx, &srv_target, Some("../etc".to_string()))
            .await
            .unwrap_err(),
        CliError::Config(_)
    ));
    assert!(matches!(
        read(&ctx, &srv_target, "plugins/../../etc/passwd")
            .await
            .unwrap_err(),
        CliError::Config(_)
    ));
    assert!(matches!(
        write(
            &ctx,
            &srv_target,
            "../evil.yml",
            Some("x".to_string()),
            None,
            false
        )
        .await
        .unwrap_err(),
        CliError::Config(_)
    ));
    assert!(matches!(
        upload(
            &ctx,
            &srv_target,
            local_file.as_path(),
            Some("../../escape".to_string()),
            None,
        )
        .await
        .unwrap_err(),
        CliError::Config(_)
    ));
    assert!(matches!(
        download(
            &ctx,
            &srv_target,
            "../../etc/shadow",
            Some(temp_dir.path().join("out.txt"))
        )
        .await
        .unwrap_err(),
        CliError::Config(_)
    ));
    assert!(matches!(
        download(
            &ctx,
            &srv_target,
            "ok.txt",
            Some(PathBuf::from("../outside.txt"))
        )
        .await
        .unwrap_err(),
        CliError::Config(_)
    ));
    assert!(matches!(
        delete(&ctx, &srv_target, "../evil.yml", true)
            .await
            .unwrap_err(),
        CliError::Config(_)
    ));
    assert!(matches!(
        mkdir(&ctx, &srv_target, "plugins/../escape")
            .await
            .unwrap_err(),
        CliError::Config(_)
    ));

    // Write without content/file/stdin and upload missing file
    assert!(matches!(
        write(&ctx, &srv_target, "a.txt", None, None, false)
            .await
            .unwrap_err(),
        CliError::Config(_)
    ));
    assert!(matches!(
        upload(
            &ctx,
            &srv_target,
            temp_dir.path().join("does-not-exist.bin").as_path(),
            None,
            None,
        )
        .await
        .unwrap_err(),
        CliError::Config(_)
    ));

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn files_encode_special_chars_in_ids_and_paths_for_server_and_template() {
    init_test_output();

    let tricky_id = "id 1?x=1#y";
    let encoded_id = "id%201%3Fx%3D1%23y";
    let tricky_file = "plugins/my config?v=1#top%20.yml";
    let encoded_file = "plugins/my%20config%3Fv%3D1%23top%2520.yml";

    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path(format!("/api/servers/{encoded_id}/files/content")))
        .and(query_param("path", tricky_file))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "path": tricky_file,
                "content": "ok\n"
            }))),
        )
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path(format!(
            "/api/templates/{encoded_id}/files/{encoded_file}/content"
        )))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "path": tricky_file,
                "content": "template-ok"
            }))),
        )
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("PUT"))
        .and(path(format!(
            "/api/templates/{encoded_id}/files/{encoded_file}/content"
        )))
        .and(body_json(json!({ "content": "updated" })))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(serde_json::Value::Null)),
        )
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path(format!(
            "/api/templates/{encoded_id}/files/{encoded_file}"
        )))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(b"bin-ok".to_vec()))
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("DELETE"))
        .and(path(format!(
            "/api/templates/{encoded_id}/files/{encoded_file}"
        )))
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

    let ctx = human_context(server.uri(), config_path.clone());
    // Traversal IDs are rejected before issuing any HTTP request
    let traversal_srv = FileTargetArgs {
        server: Some("../admin".to_string()),
        template: None,
    };
    assert!(matches!(
        read(&ctx, &traversal_srv, tricky_file).await.unwrap_err(),
        CliError::Config(_)
    ));

    let srv_target = FileTargetArgs {
        server: Some(tricky_id.to_string()),
        template: None,
    };
    read(&ctx, &srv_target, tricky_file).await.unwrap();

    let tpl_target = FileTargetArgs {
        server: None,
        template: Some(tricky_id.to_string()),
    };
    read(&ctx, &tpl_target, tricky_file).await.unwrap();
    write(
        &ctx,
        &tpl_target,
        tricky_file,
        Some("updated".to_string()),
        None,
        false,
    )
    .await
    .unwrap();
    let out_file = temp_dir.path().join("nested").join("downloaded.yml");
    download(&ctx, &tpl_target, tricky_file, Some(out_file.clone()))
        .await
        .unwrap();
    assert_eq!(fs::read(&out_file).unwrap(), b"bin-ok");
    delete(&ctx, &tpl_target, tricky_file, true).await.unwrap();

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn files_handle_empty_and_large_binary_transfers_file_write_and_atomic_overwrite() {
    init_test_output();

    let large_payload: Vec<u8> = (0..262_144usize).map(|i| (i % 251) as u8).collect();
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/api/templates/tpl_1/files"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(success_envelope(json!({ "uploadedCount": 1 }))),
        )
        .expect(2)
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/servers/srv_1/files/download"))
        .and(query_param("path", "empty.bin"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(Vec::new()))
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/servers/srv_1/files/download"))
        .and(query_param("path", "large.bin"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(large_payload.clone()))
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("PUT"))
        .and(path("/api/servers/srv_1/files/content"))
        .and(body_json(json!({
            "path": "from-file.txt",
            "content": "loaded from disk",
            "encoding": "utf-8"
        })))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(serde_json::Value::Null)),
        )
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("PUT"))
        .and(path("/api/servers/srv_1/files/content"))
        .and(body_json(json!({
            "path": "empty.txt",
            "content": "",
            "encoding": "utf-8"
        })))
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

    let ctx = human_context(server.uri(), config_path.clone());
    let tpl_target = FileTargetArgs {
        server: None,
        template: Some("tpl_1".to_string()),
    };
    let srv_target = FileTargetArgs {
        server: Some("srv_1".to_string()),
        template: None,
    };

    // 0-byte upload & large binary upload
    let empty_upload = temp_dir.path().join("empty.bin");
    fs::write(&empty_upload, b"").unwrap();
    upload(&ctx, &tpl_target, empty_upload.as_path(), None, None)
        .await
        .unwrap();

    let large_upload = temp_dir.path().join("large.bin");
    fs::write(&large_upload, &large_payload).unwrap();
    upload(
        &ctx,
        &tpl_target,
        large_upload.as_path(),
        Some("worlds".to_string()),
        None,
    )
    .await
    .unwrap();

    // 0-byte download & atomic overwrite of existing file with 256 KB binary
    let empty_dest = temp_dir.path().join("out_empty.bin");
    download(&ctx, &srv_target, "empty.bin", Some(empty_dest.clone()))
        .await
        .unwrap();
    assert_eq!(fs::read(&empty_dest).unwrap(), b"");

    let large_dest = temp_dir.path().join("out_large.bin");
    fs::write(&large_dest, b"stale-previous-contents").unwrap();
    download(&ctx, &srv_target, "large.bin", Some(large_dest.clone()))
        .await
        .unwrap();
    assert_eq!(fs::read(&large_dest).unwrap(), large_payload);

    // Write from --file and empty --content ""
    let src_txt = temp_dir.path().join("source.txt");
    fs::write(&src_txt, "loaded from disk").unwrap();
    write(
        &ctx,
        &srv_target,
        "from-file.txt",
        None,
        Some(src_txt),
        false,
    )
    .await
    .unwrap();
    write(
        &ctx,
        &srv_target,
        "empty.txt",
        Some(String::new()),
        None,
        false,
    )
    .await
    .unwrap();

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn files_human_list_formatting_and_http_error_statuses() {
    init_test_output();

    let server = MockServer::start().await;

    // Server list: root empty, subpath with dir/directory/file and missing name/modified
    Mock::given(method("GET"))
        .and(path("/api/servers/srv_empty/files"))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_envelope(json!([]))))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/servers/srv_1/files"))
        .and(query_param("path", "plugins"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "entries": [
                    { "name": "world", "path": "plugins/world", "type": "dir", "size": 0, "modified": null },
                    { "name": "", "path": "plugins/nested", "type": "directory", "size": 0, "modified": "2026-05-01T10:00:00Z" },
                    { "name": "cfg.yml", "path": "plugins/cfg.yml", "type": "file", "size": 42, "modified": "2026-05-01T10:00:00Z" }
                ]
            }))),
        )
        .mount(&server)
        .await;

    // Template list: directories, empty uploadedAt, empty filter result
    Mock::given(method("GET"))
        .and(path("/api/templates/tpl_1/files"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "uploadedCount": 2,
                "files": [
                    { "path": "plugins", "size": 0, "checksum": "", "uploadedAt": "", "isDirectory": true },
                    { "path": "plugins/a.yml", "size": 100, "checksum": "x", "uploadedAt": "2026-05-01T10:00:00Z", "isDirectory": false }
                ],
                "totalSize": 100,
                "fileCount": 2
            }))),
        )
        .mount(&server)
        .await;

    // HTTP error statuses
    Mock::given(method("GET"))
        .and(path("/api/servers/srv_401/files"))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({
            "success": false,
            "error": { "code": "UNAUTHORIZED", "message": "Expired" }
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/servers/srv_403/files/download"))
        .respond_with(ResponseTemplate::new(403).set_body_json(json!({
            "success": false,
            "error": { "code": "FORBIDDEN", "message": "Access denied" }
        })))
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path("/api/servers/srv_404/files"))
        .respond_with(ResponseTemplate::new(404).set_body_json(json!({
            "success": false,
            "error": { "code": "NOT_FOUND", "message": "Missing file" }
        })))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/servers/srv_409/files/directories"))
        .respond_with(ResponseTemplate::new(409).set_body_json(json!({
            "success": false,
            "error": { "code": "CONFLICT", "message": "Already exists" }
        })))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/templates/tpl_500/files/folder"))
        .respond_with(ResponseTemplate::new(500).set_body_json(json!({
            "success": false,
            "error": { "code": "INTERNAL", "message": "Disk full" }
        })))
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
    list(
        &ctx,
        &FileTargetArgs {
            server: Some("srv_empty".to_string()),
            template: None,
        },
        None,
    )
    .await
    .unwrap();
    list(
        &ctx,
        &FileTargetArgs {
            server: Some("srv_1".to_string()),
            template: None,
        },
        Some("plugins".to_string()),
    )
    .await
    .unwrap();
    list(
        &ctx,
        &FileTargetArgs {
            server: None,
            template: Some("tpl_1".to_string()),
        },
        None,
    )
    .await
    .unwrap();
    list(
        &ctx,
        &FileTargetArgs {
            server: None,
            template: Some("tpl_1".to_string()),
        },
        Some("nonexistent".to_string()),
    )
    .await
    .unwrap();

    // Error assertions
    assert!(matches!(
        list(
            &ctx,
            &FileTargetArgs {
                server: Some("srv_401".to_string()),
                template: None
            },
            None
        )
        .await
        .unwrap_err(),
        CliError::Auth(_)
    ));
    assert!(matches!(
        download(
            &ctx,
            &FileTargetArgs {
                server: Some("srv_403".to_string()),
                template: None
            },
            "secret.yml",
            Some(temp_dir.path().join("out.yml"))
        )
        .await
        .unwrap_err(),
        CliError::Forbidden(_)
    ));
    assert!(matches!(
        delete(
            &ctx,
            &FileTargetArgs {
                server: Some("srv_404".to_string()),
                template: None
            },
            "missing.yml",
            true
        )
        .await
        .unwrap_err(),
        CliError::NotFound(_)
    ));
    assert!(matches!(
        mkdir(
            &ctx,
            &FileTargetArgs {
                server: Some("srv_409".to_string()),
                template: None
            },
            "existing"
        )
        .await
        .unwrap_err(),
        CliError::Api(_)
    ));
    assert!(matches!(
        mkdir(
            &ctx,
            &FileTargetArgs {
                server: None,
                template: Some("tpl_500".to_string())
            },
            "broken"
        )
        .await
        .unwrap_err(),
        CliError::Api(_)
    ));

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn files_streaming_download_enforces_size_cap_and_streaming_upload_preserves_bytes() {
    init_test_output();

    let server = MockServer::start().await;
    let payload: Vec<u8> = (0..98_304usize).map(|i| ((i * 13) % 251) as u8).collect();
    let expected_marker = b"STREAMED-FILE-PAYLOAD-SENTINEL";
    let mut upload_bytes = vec![0x42u8; 65_536];
    upload_bytes.extend_from_slice(expected_marker);

    Mock::given(method("GET"))
        .and(path("/api/servers/srv_1/files/download"))
        .and(query_param("path", "huge.bin"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(payload))
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/servers/srv_1/files"))
        .and(body_string_contains("STREAMED-FILE-PAYLOAD-SENTINEL"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(success_envelope(json!({ "uploadedCount": 1 }))),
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

    let ctx = human_context(server.uri(), config_path.clone());
    let target = FileTargetArgs {
        server: Some("srv_1".to_string()),
        template: None,
    };

    // Oversized download rejected before finalizing destination or leaking temp files.
    let out_dir = temp_dir.path().join("downloads");
    let out_file = out_dir.join("huge.bin");
    let err = download_with_limit(&ctx, &target, "huge.bin", Some(out_file.clone()), 4096)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("safety limit"));
    assert!(!out_file.exists());
    assert!(!out_dir.exists());

    // Streamed upload sends full disk file contents cleanly.
    let local_upload = temp_dir.path().join("streamed.bin");
    fs::write(&local_upload, &upload_bytes).unwrap();
    upload(&ctx, &target, local_upload.as_path(), None, None)
        .await
        .unwrap();

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn files_upload_name_override_and_upload_zip_work() {
    init_test_output();
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/api/servers/srv_1/files"))
        .and(wiremock::matchers::body_string_contains(
            "filename=\"renamed.yml\"",
        ))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "uploaded": 1
            }))),
        )
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/servers/srv_1/files/extract-zip"))
        .and(wiremock::matchers::body_string_contains("name=\"zipFile\""))
        .and(wiremock::matchers::body_string_contains("worlds"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "extracted": 3
            }))),
        )
        .expect(1)
        .mount(&server)
        .await;

    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");
    save_authenticated_config(&config_path, &server.uri(), AuthKind::Jwt, "tok_files_zip");
    let ctx = test_context(server.uri(), config_path.clone());
    let target = FileTargetArgs {
        server: Some("srv_1".to_string()),
        template: None,
    };

    let local_yml = temp_dir.path().join("orig.yml");
    fs::write(&local_yml, "ok: true\n").unwrap();
    upload(
        &ctx,
        &target,
        local_yml.as_path(),
        None,
        Some("renamed.yml".to_string()),
    )
    .await
    .unwrap();

    let err = upload(
        &ctx,
        &target,
        local_yml.as_path(),
        None,
        Some("../bad.yml".to_string()),
    )
    .await
    .unwrap_err();
    assert!(matches!(err, CliError::Config(_)));

    let zip_file = temp_dir.path().join("maps.zip");
    fs::write(&zip_file, b"PK\x03\x04dummy").unwrap();
    super::upload_zip(
        &ctx,
        &target,
        zip_file.as_path(),
        Some("worlds".to_string()),
        false,
        false,
    )
    .await
    .unwrap();

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn files_upload_zip_clear_requires_confirmation() {
    init_test_output();
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/servers/srv_1/files/extract-zip"))
        .and(wiremock::matchers::body_string_contains(
            "name=\"clearExisting\"",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_envelope(json!({}))))
        .expect(1)
        .mount(&server)
        .await;

    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");
    save_authenticated_config(&config_path, &server.uri(), AuthKind::Jwt, "tok_zip_clear");
    let ctx = test_context(server.uri(), config_path.clone());
    let target = FileTargetArgs {
        server: Some("srv_1".to_string()),
        template: None,
    };
    let zip_file = temp_dir.path().join("maps.zip");
    fs::write(&zip_file, b"PK\x03\x04dummy").unwrap();

    let err = super::upload_zip(&ctx, &target, &zip_file, None, true, false)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("--yes or --force"));
    assert!(server.received_requests().await.unwrap().is_empty());

    super::upload_zip(&ctx, &target, &zip_file, None, true, true)
        .await
        .unwrap();

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn files_upload_zip_rejects_remote_dir_for_templates() {
    init_test_output();
    let server = MockServer::start().await;
    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");
    save_authenticated_config(&config_path, &server.uri(), AuthKind::Jwt, "tok_zip_tpl");
    let ctx = test_context(server.uri(), config_path.clone());
    let target = FileTargetArgs {
        server: None,
        template: Some("tpl_1".to_string()),
    };
    let zip_file = temp_dir.path().join("plugins.zip");
    fs::write(&zip_file, b"PK\x03\x04dummy").unwrap();

    for clear in [false, true] {
        let err = super::upload_zip(
            &ctx,
            &target,
            &zip_file,
            Some("plugins".to_string()),
            clear,
            true,
        )
        .await
        .unwrap_err();
        assert!(err.to_string().contains("--remote-dir"));
    }
    assert!(server.received_requests().await.unwrap().is_empty());

    cleanup_config(config_path.as_path());
}
