use super::{
    cache_clear, cache_delete, custom_install, custom_list, custom_prefetch, list, prefetch,
};
use crate::commands::test_support::{
    cleanup_config, dry_run_test_context, init_test_output, save_authenticated_config,
    success_envelope, test_context,
};
use crate::config::AuthKind;
use serde_json::json;
use tempfile::tempdir;
use wiremock::matchers::{header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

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
    custom_install(&dry_ctx, "example-plugin", "srv_1")
        .await
        .unwrap();

    cleanup_config(config_path.as_path());
}
