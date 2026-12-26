use super::{
    cache_clear, cache_delete, custom_add, custom_delete, custom_install, custom_list,
    custom_prefetch, custom_update, list, prefetch,
};
use crate::cli::{
    CommandContext, CustomPluginAddArgs, CustomPluginProvider, CustomPluginUpdateArgs, GlobalArgs,
};
use crate::commands::test_support::{
    cleanup_config, dry_run_test_context, init_test_output, save_authenticated_config,
    success_envelope, test_context,
};
use crate::config::AuthKind;
use crate::error::CliError;
use serde_json::json;
use std::path::PathBuf;
use tempfile::tempdir;
use wiremock::matchers::{body_json, header, method, path, query_param};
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

fn base_add_args(id: &str, provider: CustomPluginProvider) -> CustomPluginAddArgs {
    CustomPluginAddArgs {
        id: id.to_string(),
        display_name: None,
        provider,
        repo: None,
        base_url: None,
        maven_repo_url: None,
        group_id: None,
        artifacts: vec![],
        classifier: None,
        asset_prefixes: vec![],
        cleanup_prefixes: vec![],
        softwares: vec![],
        pinned_version: None,
        username_env: None,
        username: None,
        token_env: None,
        token: None,
        disabled: false,
        auto_install: false,
    }
}

fn base_update_args(source_id: &str) -> CustomPluginUpdateArgs {
    CustomPluginUpdateArgs {
        source_id: source_id.to_string(),
        display_name: None,
        provider: None,
        repo: None,
        base_url: None,
        maven_repo_url: None,
        group_id: None,
        artifacts: vec![],
        classifier: None,
        asset_prefixes: vec![],
        cleanup_prefixes: vec![],
        softwares: vec![],
        pinned_version: None,
        username_env: None,
        username: None,
        clear_username: false,
        token_env: None,
        token: None,
        clear_token: false,
        enabled: None,
        auto_install: None,
    }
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
                    "provider": "github",
                    "githubRepo": "org/example-plugin",
                    "pinnedVersion": "1.2.3",
                    "tokenEnv": "EXAMPLE_TOKEN",
                    "tokenConfigured": true,
                    "softwares": ["PAPER"],
                    "assetPrefixes": {"PAPER": "example-plugin-"},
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
                "results": [{"software": "PAPER", "version": "1.2.3"}]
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
async fn custom_plugin_add_update_and_delete_support_github_forgejo_and_maven_providers() {
    init_test_output();
    let server = MockServer::start().await;

    // 1. Add GitHub source
    Mock::given(method("POST"))
        .and(path("/api/plugins/custom"))
        .and(body_json(json!({
            "id": "gh-plugin",
            "displayName": "GH Plugin",
            "provider": "github",
            "githubRepo": "org/gh-plugin",
            "tokenEnv": "GH_PLUGIN_TOKEN",
            "softwares": ["PAPER"],
            "assetPrefixes": {"PAPER": "gh-plugin-"},
            "cleanupPrefix": {"PAPER": "gh-plugin-"},
            "enabled": true,
            "autoInstall": true
        })))
        .respond_with(
            ResponseTemplate::new(201).set_body_json(success_envelope(json!({
                "source": {
                    "id": "gh-plugin",
                    "displayName": "GH Plugin",
                    "provider": "github",
                    "githubRepo": "org/gh-plugin",
                    "tokenEnv": "GH_PLUGIN_TOKEN",
                    "tokenConfigured": true,
                    "softwares": ["PAPER"],
                    "assetPrefixes": {"PAPER": "gh-plugin-"},
                    "enabled": true,
                    "autoInstall": true
                }
            }))),
        )
        .expect(2)
        .mount(&server)
        .await;

    // 2. Add Forgejo source
    Mock::given(method("POST"))
        .and(path("/api/plugins/custom"))
        .and(body_json(json!({
            "id": "fj-plugin",
            "displayName": "fj-plugin",
            "provider": "forgejo",
            "baseUrl": "https://git.example.com",
            "repo": "team/fj-plugin",
            "pinnedVersion": "2.0.0",
            "tokenEnv": "FORGEJO_PAT",
            "softwares": ["PAPER", "VELOCITY"],
            "assetPrefixes": {"PAPER": "fj-paper-", "VELOCITY": "fj-velocity-"},
            "enabled": false,
            "autoInstall": false
        })))
        .respond_with(
            ResponseTemplate::new(201).set_body_json(success_envelope(json!({
                "source": {
                    "id": "fj-plugin",
                    "displayName": "fj-plugin",
                    "provider": "forgejo",
                    "baseUrl": "https://git.example.com",
                    "repo": "team/fj-plugin",
                    "pinnedVersion": "2.0.0",
                    "tokenEnv": "FORGEJO_PAT",
                    "tokenConfigured": true,
                    "softwares": ["PAPER", "VELOCITY"],
                    "assetPrefixes": {"PAPER": "fj-paper-", "VELOCITY": "fj-velocity-"},
                    "enabled": false,
                    "autoInstall": false
                }
            }))),
        )
        .expect(1)
        .mount(&server)
        .await;

    // 3. Add Maven source
    Mock::given(method("POST"))
        .and(path("/api/plugins/custom"))
        .and(body_json(json!({
            "id": "mvn-plugin",
            "displayName": "Maven Plugin",
            "provider": "maven",
            "mavenRepoUrl": "https://maven.example.com/private",
            "groupId": "com.example.plugins",
            "artifacts": {"PAPER": "my-plugin-paper", "VELOCITY": "my-plugin-proxy"},
            "classifier": "shaded",
            "usernameEnv": "MAVEN_USER",
            "tokenEnv": "MAVEN_TOKEN",
            "softwares": ["PAPER", "VELOCITY"],
            "enabled": true,
            "autoInstall": false
        })))
        .respond_with(
            ResponseTemplate::new(201).set_body_json(success_envelope(json!({
                "source": {
                    "id": "mvn-plugin",
                    "displayName": "Maven Plugin",
                    "provider": "maven",
                    "mavenRepoUrl": "https://maven.example.com/private",
                    "groupId": "com.example.plugins",
                    "artifacts": {"PAPER": "my-plugin-paper", "VELOCITY": "my-plugin-proxy"},
                    "classifier": "shaded",
                    "usernameEnv": "MAVEN_USER",
                    "usernameConfigured": true,
                    "tokenEnv": "MAVEN_TOKEN",
                    "tokenConfigured": true,
                    "softwares": ["PAPER", "VELOCITY"],
                    "enabled": true,
                    "autoInstall": false
                }
            }))),
        )
        .expect(1)
        .mount(&server)
        .await;

    // 4. GET for custom_update merge
    Mock::given(method("GET"))
        .and(path("/api/plugins/custom"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "sources": [{
                    "id": "mvn-plugin",
                    "displayName": "Maven Plugin",
                    "provider": "maven",
                    "mavenRepoUrl": "https://maven.example.com/private",
                    "groupId": "com.example.plugins",
                    "artifacts": {"PAPER": "my-plugin-paper"},
                    "classifier": "shaded",
                    "usernameEnv": "MAVEN_USER",
                    "usernameConfigured": true,
                    "tokenEnv": "MAVEN_TOKEN",
                    "tokenConfigured": true,
                    "softwares": ["PAPER"],
                    "enabled": true,
                    "autoInstall": false
                }]
            }))),
        )
        .mount(&server)
        .await;

    // 5. PUT /api/plugins/custom/mvn-plugin
    Mock::given(method("PUT"))
        .and(path("/api/plugins/custom/mvn-plugin"))
        .and(body_json(json!({
            "id": "mvn-plugin",
            "displayName": "Maven Plugin v2",
            "provider": "maven",
            "mavenRepoUrl": "https://maven.example.com/private",
            "groupId": "com.example.plugins",
            "artifacts": {"PAPER": "my-plugin-paper"},
            "classifier": "all",
            "pinnedVersion": "3.1.0",
            "usernameEnv": "MAVEN_USER",
            "tokenEnv": "MAVEN_TOKEN",
            "clearToken": true,
            "clearUsername": true,
            "softwares": ["PAPER"],
            "enabled": false,
            "autoInstall": true
        })))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "source": {
                    "id": "mvn-plugin",
                    "displayName": "Maven Plugin v2",
                    "provider": "maven",
                    "mavenRepoUrl": "https://maven.example.com/private",
                    "groupId": "com.example.plugins",
                    "artifacts": {"PAPER": "my-plugin-paper"},
                    "classifier": "all",
                    "pinnedVersion": "3.1.0",
                    "usernameConfigured": false,
                    "tokenConfigured": false,
                    "softwares": ["PAPER"],
                    "enabled": false,
                    "autoInstall": true
                }
            }))),
        )
        .expect(2)
        .mount(&server)
        .await;

    // 6. DELETE /api/plugins/custom/mvn-plugin
    Mock::given(method("DELETE"))
        .and(path("/api/plugins/custom/mvn-plugin"))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_envelope(
            json!({"message": "Custom plugin source deleted"}),
        )))
        .expect(2)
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
    let json_ctx = test_context(server.uri(), config_path.clone());
    let tbl_ctx = table_context(server.uri(), config_path.clone());
    let dry_ctx = dry_run_test_context(server.uri(), config_path.clone());

    let mut gh_args = base_add_args("gh-plugin", CustomPluginProvider::Github);
    gh_args.display_name = Some("GH Plugin".to_string());
    gh_args.repo = Some("org/gh-plugin".to_string());
    gh_args.asset_prefixes = vec!["paper=gh-plugin-".to_string()];
    gh_args.cleanup_prefixes = vec!["PAPER=gh-plugin-".to_string()];
    gh_args.token_env = Some("GH_PLUGIN_TOKEN".to_string());
    gh_args.auto_install = true;
    custom_add(&json_ctx, &gh_args).await.unwrap();
    custom_add(&tbl_ctx, &gh_args).await.unwrap();
    custom_add(&dry_ctx, &gh_args).await.unwrap();

    let mut fj_args = base_add_args("fj-plugin", CustomPluginProvider::Forgejo);
    fj_args.base_url = Some("https://git.example.com".to_string());
    fj_args.repo = Some("team/fj-plugin".to_string());
    fj_args.pinned_version = Some("2.0.0".to_string());
    fj_args.token_env = Some("FORGEJO_PAT".to_string());
    fj_args.asset_prefixes = vec![
        "PAPER=fj-paper-".to_string(),
        "VELOCITY=fj-velocity-".to_string(),
    ];
    fj_args.disabled = true;
    custom_add(&json_ctx, &fj_args).await.unwrap();

    let mut mvn_args = base_add_args("mvn-plugin", CustomPluginProvider::Maven);
    mvn_args.display_name = Some("Maven Plugin".to_string());
    mvn_args.maven_repo_url = Some("https://maven.example.com/private".to_string());
    mvn_args.group_id = Some("com.example.plugins".to_string());
    mvn_args.artifacts = vec![
        "PAPER=my-plugin-paper".to_string(),
        "VELOCITY=my-plugin-proxy".to_string(),
    ];
    mvn_args.classifier = Some("shaded".to_string());
    mvn_args.username_env = Some("MAVEN_USER".to_string());
    mvn_args.token_env = Some("MAVEN_TOKEN".to_string());
    custom_add(&tbl_ctx, &mvn_args).await.unwrap();

    let mut upd = base_update_args("mvn-plugin");
    upd.display_name = Some("Maven Plugin v2".to_string());
    upd.classifier = Some("all".to_string());
    upd.pinned_version = Some("3.1.0".to_string());
    upd.clear_token = true;
    upd.clear_username = true;
    upd.enabled = Some(false);
    upd.auto_install = Some(true);
    custom_update(&dry_ctx, &upd).await.unwrap();
    custom_update(&json_ctx, &upd).await.unwrap();
    custom_update(&tbl_ctx, &upd).await.unwrap();

    // Update nonexistent returns NotFound
    let missing_upd = base_update_args("does-not-exist");
    assert!(matches!(
        custom_update(&json_ctx, &missing_upd).await,
        Err(CliError::NotFound(_))
    ));

    custom_delete(&dry_ctx, "mvn-plugin", false).await.unwrap();
    custom_delete(&json_ctx, "mvn-plugin", true).await.unwrap();
    custom_delete(&tbl_ctx, "mvn-plugin", true).await.unwrap();

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn custom_plugin_add_validates_provider_specific_fields() {
    init_test_output();
    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");
    let ctx = test_context("http://127.0.0.1:3001".to_string(), config_path);

    // Invalid ID
    let mut bad_id = base_add_args("Bad_ID", CustomPluginProvider::Github);
    bad_id.repo = Some("org/repo".to_string());
    bad_id.asset_prefixes = vec!["PAPER=a-".to_string()];
    assert!(matches!(
        custom_add(&ctx, &bad_id).await,
        Err(CliError::Config(_))
    ));

    // GitHub missing repo / asset prefix
    let gh_no_repo = base_add_args("my-gh", CustomPluginProvider::Github);
    assert!(matches!(
        custom_add(&ctx, &gh_no_repo).await,
        Err(CliError::Config(_))
    ));
    let mut gh_no_prefix = base_add_args("my-gh", CustomPluginProvider::Github);
    gh_no_prefix.repo = Some("org/repo".to_string());
    assert!(matches!(
        custom_add(&ctx, &gh_no_prefix).await,
        Err(CliError::Config(_))
    ));

    // Invalid KV mapping
    let mut bad_kv = base_add_args("my-gh", CustomPluginProvider::Github);
    bad_kv.repo = Some("org/repo".to_string());
    bad_kv.asset_prefixes = vec!["MISSING_EQUALS".to_string()];
    assert!(matches!(
        custom_add(&ctx, &bad_kv).await,
        Err(CliError::Config(_))
    ));
    bad_kv.asset_prefixes = vec!["PAPER=   ".to_string()];
    assert!(matches!(
        custom_add(&ctx, &bad_kv).await,
        Err(CliError::Config(_))
    ));

    // Forgejo missing base_url, non-HTTPS base_url, missing repo, missing prefix
    let fj_no_base = base_add_args("my-fj", CustomPluginProvider::Forgejo);
    assert!(matches!(
        custom_add(&ctx, &fj_no_base).await,
        Err(CliError::Config(_))
    ));
    let mut fj_http = base_add_args("my-fj", CustomPluginProvider::Forgejo);
    fj_http.base_url = Some("http://git.example.com".to_string());
    assert!(matches!(
        custom_add(&ctx, &fj_http).await,
        Err(CliError::Config(_))
    ));
    let mut fj_no_repo = base_add_args("my-fj", CustomPluginProvider::Forgejo);
    fj_no_repo.base_url = Some("https://git.example.com".to_string());
    assert!(matches!(
        custom_add(&ctx, &fj_no_repo).await,
        Err(CliError::Config(_))
    ));
    let mut fj_no_prefix = base_add_args("my-fj", CustomPluginProvider::Forgejo);
    fj_no_prefix.base_url = Some("https://git.example.com".to_string());
    fj_no_prefix.repo = Some("org/repo".to_string());
    assert!(matches!(
        custom_add(&ctx, &fj_no_prefix).await,
        Err(CliError::Config(_))
    ));

    // Maven missing url, non-HTTPS url, missing group_id, missing artifact
    let mvn_no_url = base_add_args("my-mvn", CustomPluginProvider::Maven);
    assert!(matches!(
        custom_add(&ctx, &mvn_no_url).await,
        Err(CliError::Config(_))
    ));
    let mut mvn_http = base_add_args("my-mvn", CustomPluginProvider::Maven);
    mvn_http.maven_repo_url = Some("http://maven.example.com".to_string());
    assert!(matches!(
        custom_add(&ctx, &mvn_http).await,
        Err(CliError::Config(_))
    ));
    let mut mvn_no_group = base_add_args("my-mvn", CustomPluginProvider::Maven);
    mvn_no_group.maven_repo_url = Some("https://maven.example.com/releases".to_string());
    assert!(matches!(
        custom_add(&ctx, &mvn_no_group).await,
        Err(CliError::Config(_))
    ));
    let mut mvn_no_art = base_add_args("my-mvn", CustomPluginProvider::Maven);
    mvn_no_art.maven_repo_url = Some("https://maven.example.com/releases".to_string());
    mvn_no_art.group_id = Some("com.example".to_string());
    assert!(matches!(
        custom_add(&ctx, &mvn_no_art).await,
        Err(CliError::Config(_))
    ));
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
                        "softwares": ["PAPER"],
                        "enabled": true,
                        "autoInstall": true
                    },
                    {
                        "id": "src-forgejo",
                        "provider": "forgejo",
                        "baseUrl": "https://git.example.com",
                        "repo": "org/plugin-b",
                        "pinnedVersion": null,
                        "tokenEnv": "FORGEJO_TOKEN",
                        "tokenConfigured": false,
                        "softwares": ["VELOCITY"],
                        "enabled": true,
                        "autoInstall": false
                    },
                    {
                        "id": "src-maven",
                        "provider": "maven",
                        "mavenRepoUrl": "https://maven.example.com/private",
                        "groupId": "com.example",
                        "artifacts": {"PAPER": "plugin-c"},
                        "usernameConfigured": true,
                        "tokenConfigured": true,
                        "softwares": ["PAPER"],
                        "enabled": true,
                        "autoInstall": false
                    },
                    {
                        "id": "src-user-only",
                        "provider": "maven",
                        "mavenRepoUrl": "https://maven.example.com/pub",
                        "groupId": "com.example",
                        "usernameConfigured": true,
                        "tokenConfigured": false,
                        "softwares": [],
                        "enabled": false,
                        "autoInstall": false
                    },
                    {
                        "id": "src-none",
                        "githubRepo": "org/plugin-d",
                        "pinnedVersion": "",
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
        assert!(matches!(
            custom_delete(&ctx, bad, true).await,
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

#[tokio::test]
async fn plugin_pin_scope_rollback_check_updates_and_audit_work_end_to_end() {
    init_test_output();
    let server = MockServer::start().await;

    Mock::given(method("PUT"))
        .and(path("/api/plugins/aelion/aero/pin"))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_envelope(
            serde_json::json!({ "pinnedVersion": "1.2.3" }),
        )))
        .mount(&server)
        .await;

    Mock::given(method("PUT"))
        .and(path("/api/plugins/aelion/signs/scope"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(success_envelope(serde_json::json!({ "mode": "scoped" }))),
        )
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/plugins/aero/rollback"))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_envelope(
            serde_json::json!({ "version": "1.2.2", "rolloutTriggered": true }),
        )))
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/plugins/check-updates"))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_envelope(
            serde_json::json!({ "updatesAvailable": 2 }),
        )))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/plugins/inventory"))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_envelope(
            serde_json::json!({
                "servers": [
                    {
                        "serverId": "srv_1",
                        "serverName": "Lobby-1",
                        "nodeId": "node_1",
                        "plugins": [
                            {
                                "filename": "aelion-aero-1.2.0.jar",
                                "name": "AelionAero",
                                "version": "1.2.0",
                                "sha256": "abc123",
                                "sizeBytes": 102400,
                                "expectedVersion": "1.2.3",
                                "drifted": true
                            }
                        ]
                    }
                ]
            }),
        )))
        .mount(&server)
        .await;

    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");
    save_authenticated_config(&config_path, &server.uri(), AuthKind::Jwt, "tok_plug_ops");

    let dry_ctx = dry_run_test_context(server.uri(), config_path.clone());
    assert!(matches!(
        super::pin(&dry_ctx, "aero", "   ").await.unwrap_err(),
        crate::error::CliError::Config(_)
    ));
    super::pin(&dry_ctx, "aero", "1.2.3").await.unwrap();
    super::pin(&dry_ctx, "aero", "latest").await.unwrap();
    assert!(matches!(
        super::scope(
            &dry_ctx,
            &crate::cli::PluginScopeArgs {
                id: "signs".to_string(),
                mode: "bogus".to_string(),
                group_types: vec![],
                group_ids: vec![],
                tags: vec![],
                server_ids: vec![],
                exclude_group_ids: vec![],
                exclude_tags: vec![],
            },
        )
        .await
        .unwrap_err(),
        crate::error::CliError::Config(_)
    ));
    super::scope(
        &dry_ctx,
        &crate::cli::PluginScopeArgs {
            id: "signs".to_string(),
            mode: "scoped".to_string(),
            group_types: vec!["lobby".to_string()],
            group_ids: vec!["grp_1".to_string()],
            tags: vec!["hub".to_string()],
            server_ids: vec![],
            exclude_group_ids: vec![],
            exclude_tags: vec![],
        },
    )
    .await
    .unwrap();
    super::rollback(
        &dry_ctx,
        &crate::cli::PluginRollbackArgs {
            id: "aero".to_string(),
            version: Some("1.2.2".to_string()),
            rollout: true,
        },
    )
    .await
    .unwrap();
    super::check_updates(&dry_ctx).await.unwrap();

    for is_json in [true, false] {
        let ctx = crate::cli::CommandContext::new(crate::cli::GlobalArgs {
            host: Some(server.uri()),
            config: Some(config_path.clone()),
            json: is_json,
            quiet: true,
            no_color: true,
            ..Default::default()
        });
        super::pin(&ctx, "aero", "1.2.3").await.unwrap();
        super::pin(&ctx, "aero", "latest").await.unwrap();
        super::scope(
            &ctx,
            &crate::cli::PluginScopeArgs {
                id: "signs".to_string(),
                mode: "scoped".to_string(),
                group_types: vec!["LOBBY".to_string()],
                group_ids: vec![],
                tags: vec!["hub".to_string()],
                server_ids: vec![],
                exclude_group_ids: vec![],
                exclude_tags: vec![],
            },
        )
        .await
        .unwrap();
        super::rollback(
            &ctx,
            &crate::cli::PluginRollbackArgs {
                id: "aero".to_string(),
                version: Some("1.2.2".to_string()),
                rollout: true,
            },
        )
        .await
        .unwrap();
        super::check_updates(&ctx).await.unwrap();
        super::audit(&ctx).await.unwrap();
    }

    cleanup_config(config_path.as_path());
}
