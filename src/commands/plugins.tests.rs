use super::{
    cache_clear, cache_delete, custom_install, custom_list, custom_prefetch, list, prefetch,
};
use crate::cli::{CommandContext, GlobalArgs};
use crate::commands::test_support::{
    cleanup_config, dry_run_test_context, init_test_output, save_authenticated_config,
    success_envelope, test_context,
};
use crate::config::AuthKind;
use crate::error::CliError;
use serde_json::json;
use std::path::PathBuf;
use tempfile::tempdir;
use wiremock::matchers::{header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn table_context(host: String, config_path: PathBuf) -> CommandContext {
    CommandContext::new(GlobalArgs {
        host: Some(host),
        config: Some(config_path),
        json: false,
        quiet: true,
        no_color: true,
        ..Default::default()
    })
}

#[tokio::test]
async fn list_and_prefetch_and_cache_commands_hit_expected_routes() {
    init_test_output();
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/api/plugins/aelion"))
        .and(header("x-api-key", "ael_test_key"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "packages": [{
                    "id": "aero",
                    "displayName": "Aelion Aero",
                    "description": "Fleet bridge",
                    "role": "bridge",
                    "availability": "available",
                    "defaultGithubRepo": "Aelion-Solutions/aelion-aero",
                    "softwares": ["paper", "velocity"],
                    "artifacts": [{"kind": "paper", "prefix": "aelion-aero-paper-"}],
                    "status": {
                        "enabled": true,
                        "selectedVersion": "0.6.53",
                        "latestRemoteVersion": "0.6.53",
                        "cachedVersions": ["0.6.53"]
                    }
                }]
            }))),
        )
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/plugins/aelion/aero/prefetch"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({"jobId": "job_1"}))),
        )
        .mount(&server)
        .await;

    Mock::given(method("DELETE"))
        .and(path("/api/plugins/aelion/aero/cache/0.6.50"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({"deleted": true}))),
        )
        .mount(&server)
        .await;

    Mock::given(method("DELETE"))
        .and(path("/api/plugins/aelion/aero/cache"))
        .and(query_param("mode", "unused"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({"removed": 2}))),
        )
        .mount(&server)
        .await;

    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");
    save_authenticated_config(
        config_path.as_path(),
        &server.uri(),
        AuthKind::ApiKey,
        "ael_test_key",
    );
    let ctx = test_context(server.uri(), config_path.clone());

    list(&ctx).await.unwrap();
    prefetch(&ctx, "aero").await.unwrap();
    cache_delete(&ctx, "aero", "0.6.50").await.unwrap();
    cache_clear(&ctx, "aero", "unused").await.unwrap();

    let err = cache_clear(&ctx, "aero", "invalid").await.unwrap_err();
    assert!(err.to_string().contains("unused"));

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn custom_plugin_commands_hit_expected_routes() {
    init_test_output();
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/api/plugins/custom"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "sources": [{
                    "id": "example-plugin",
                    "displayName": "Example Plugin",
                    "githubRepo": "org/example-plugin",
                    "pinnedVersion": "1.2.3",
                    "tokenEnv": "EXAMPLE_TOKEN",
                    "tokenConfigured": true,
                    "softwares": ["paper"],
                    "enabled": true,
                    "autoInstall": false
                }]
            }))),
        )
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/plugins/custom/example-plugin/prefetch"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "sourceId": "example-plugin",
                "results": [{"software": "paper", "version": "1.2.3"}]
            }))),
        )
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/plugins/custom/example-plugin/install/srv_1"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "sourceId": "example-plugin",
                "serverId": "srv_1",
                "written": true,
                "filename": "example-plugin-1.2.3.jar",
                "version": "1.2.3"
            }))),
        )
        .mount(&server)
        .await;

    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");
    save_authenticated_config(
        config_path.as_path(),
        &server.uri(),
        AuthKind::ApiKey,
        "ael_test_key",
    );
    let ctx = test_context(server.uri(), config_path.clone());

    custom_list(&ctx).await.unwrap();
    custom_prefetch(&ctx, "example-plugin").await.unwrap();
    custom_install(&ctx, "example-plugin", "srv_1")
        .await
        .unwrap();

    let dry_ctx = dry_run_test_context(server.uri(), config_path.clone());
    prefetch(&dry_ctx, "aero").await.unwrap();
    cache_delete(&dry_ctx, "aero", "0.6.50").await.unwrap();
    cache_clear(&dry_ctx, "aero", "ALL").await.unwrap();
    custom_prefetch(&dry_ctx, "example-plugin").await.unwrap();
    custom_install(&dry_ctx, "example-plugin", "srv_1")
        .await
        .unwrap();

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn plugins_table_rendering_empty_lists_and_all_branches_work() {
    init_test_output();
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/api/plugins/aelion"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "packages": [
                    {
                        "id": "aero",
                        "displayName": "Aelion Aero",
                        "availability": "available",
                        "defaultGithubRepo": "Aelion-Solutions/aelion-aero",
                        "status": {
                            "enabled": true,
                            "selectedVersion": "0.6.53",
                            "latestRemoteVersion": "0.6.54",
                            "cachedVersions": ["0.6.53"]
                        }
                    },
                    {
                        "id": "signs",
                        "displayName": "Aelion Signs",
                        "availability": "available",
                        "defaultGithubRepo": "Aelion-Solutions/aelion-signs",
                        "status": {
                            "enabled": false,
                            "selectedVersion": "",
                            "latestRemoteVersion": null,
                            "cachedVersions": []
                        }
                    },
                    {
                        "id": "portal",
                        "displayName": "Aelion Portal",
                        "availability": "planned",
                        "defaultGithubRepo": "Aelion-Solutions/aelion-portal",
                        "status": null
                    }
                ]
            }))),
        )
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/plugins/aelion/aero/prefetch"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({"jobId": "job_2"}))),
        )
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("DELETE"))
        .and(path("/api/plugins/aelion/aero/cache/0.6.50"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({"deleted": true}))),
        )
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("DELETE"))
        .and(path("/api/plugins/aelion/aero/cache"))
        .and(query_param("mode", "all"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({"removed": 3}))),
        )
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/plugins/custom"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "sources": [
                    {
                        "id": "src-token",
                        "githubRepo": "org/plugin-a",
                        "pinnedVersion": "1.0.0",
                        "tokenEnv": null,
                        "tokenConfigured": true,
                        "softwares": ["paper"],
                        "enabled": true,
                        "autoInstall": true
                    },
                    {
                        "id": "src-env",
                        "githubRepo": "org/plugin-b",
                        "pinnedVersion": null,
                        "tokenEnv": "GITHUB_TOKEN",
                        "tokenConfigured": false,
                        "softwares": ["velocity"],
                        "enabled": true,
                        "autoInstall": false
                    },
                    {
                        "id": "src-none",
                        "githubRepo": "org/plugin-c",
                        "pinnedVersion": null,
                        "tokenEnv": "",
                        "tokenConfigured": false,
                        "softwares": [],
                        "enabled": false,
                        "autoInstall": false
                    }
                ]
            }))),
        )
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/plugins/custom/src-token/prefetch"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "sourceId": "src-token",
                "results": []
            }))),
        )
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/plugins/custom/src-token/install/srv_written"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "sourceId": "src-token",
                "serverId": "srv_written",
                "written": true,
                "filename": "plugin-a-1.0.0.jar",
                "version": "1.0.0"
            }))),
        )
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/plugins/custom/src-token/install/srv_skipped"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "sourceId": "src-token",
                "serverId": "srv_skipped",
                "written": false,
                "filename": "",
                "version": ""
            }))),
        )
        .expect(1)
        .mount(&server)
        .await;

    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");
    save_authenticated_config(
        config_path.as_path(),
        &server.uri(),
        AuthKind::ApiKey,
        "ael_test_key",
    );
    let tbl_ctx = table_context(server.uri(), config_path.clone());

    list(&tbl_ctx).await.unwrap();
    prefetch(&tbl_ctx, "aero").await.unwrap();
    cache_delete(&tbl_ctx, "aero", "0.6.50").await.unwrap();
    cache_clear(&tbl_ctx, "aero", "ALL").await.unwrap();
    custom_list(&tbl_ctx).await.unwrap();
    custom_prefetch(&tbl_ctx, "src-token").await.unwrap();
    custom_install(&tbl_ctx, "src-token", "srv_written")
        .await
        .unwrap();
    custom_install(&tbl_ctx, "src-token", "srv_skipped")
        .await
        .unwrap();

    // Empty catalog and custom sources in table mode
    let empty_server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/plugins/aelion"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "packages": []
            }))),
        )
        .expect(1)
        .mount(&empty_server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/plugins/custom"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "sources": []
            }))),
        )
        .expect(1)
        .mount(&empty_server)
        .await;
    save_authenticated_config(
        config_path.as_path(),
        &empty_server.uri(),
        AuthKind::ApiKey,
        "ael_test_key",
    );
    let empty_tbl = table_context(empty_server.uri(), config_path.clone());
    list(&empty_tbl).await.unwrap();
    custom_list(&empty_tbl).await.unwrap();

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn plugins_block_path_traversal_and_handle_errors() {
    init_test_output();
    let server = MockServer::start().await;
    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");

    // Unauthenticated returns Auth
    let unauth_ctx = test_context(server.uri(), config_path.clone());
    assert!(matches!(list(&unauth_ctx).await, Err(CliError::Auth(_))));
    assert!(matches!(
        custom_list(&unauth_ctx).await,
        Err(CliError::Auth(_))
    ));

    save_authenticated_config(
        config_path.as_path(),
        &server.uri(),
        AuthKind::ApiKey,
        "ael_secret_key",
    );
    let ctx = test_context(server.uri(), config_path.clone());

    for bad in [
        "",
        "  ",
        ".",
        "..",
        "../custom",
        "a/b",
        "a\\b",
        "x\0y",
        "x\ny",
    ] {
        assert!(matches!(
            prefetch(&ctx, bad).await,
            Err(CliError::Config(_))
        ));
        assert!(matches!(
            cache_delete(&ctx, bad, "1.0.0").await,
            Err(CliError::Config(_))
        ));
        assert!(matches!(
            cache_delete(&ctx, "aero", bad).await,
            Err(CliError::Config(_))
        ));
        assert!(matches!(
            cache_clear(&ctx, bad, "unused").await,
            Err(CliError::Config(_))
        ));
        assert!(matches!(
            custom_prefetch(&ctx, bad).await,
            Err(CliError::Config(_))
        ));
        assert!(matches!(
            custom_install(&ctx, bad, "srv_1").await,
            Err(CliError::Config(_))
        ));
        assert!(matches!(
            custom_install(&ctx, "example-plugin", bad).await,
            Err(CliError::Config(_))
        ));
    }

    // HTTP error handling
    Mock::given(method("GET"))
        .and(path("/api/plugins/aelion"))
        .respond_with(ResponseTemplate::new(403).set_body_json(json!({
            "success": false,
            "error": { "code": "FORBIDDEN", "message": "Missing plugins.read permission" }
        })))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/plugins/aelion/aero/prefetch"))
        .respond_with(ResponseTemplate::new(500).set_body_json(json!({
            "success": false,
            "error": { "code": "INTERNAL", "message": "Queue offline" }
        })))
        .mount(&server)
        .await;

    let err = list(&ctx).await.unwrap_err();
    assert!(err.to_string().contains("plugins.read"));
    assert!(!err.to_string().contains("ael_secret_key"));

    let err = prefetch(&ctx, "aero").await.unwrap_err();
    assert!(err.to_string().contains("Queue offline"));

    cleanup_config(config_path.as_path());
}
