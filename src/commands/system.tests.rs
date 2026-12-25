use super::{
    auth_method_label, check_auth_endpoint_with_timeout, check_health_endpoint_with_timeout,
    collect_backend_version_info, decode_public_health, doctor, doctor_with_env,
    format_status_label, format_uptime, health, normalize_status_label, status, version,
};
use crate::cli::{CommandContext, GlobalArgs};
use crate::commands::test_support::{
    cleanup_config, cli_user_fixture, init_test_output, save_authenticated_config,
    success_envelope, test_context,
};
use crate::config::{AuthKind, Config};
use crate::error::CliError;
use serde_json::json;
use std::net::TcpListener;
use std::path::PathBuf;
use std::time::Duration;
use tempfile::tempdir;
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn human_context(host: Option<String>, config_path: PathBuf) -> CommandContext {
    CommandContext::new(GlobalArgs {
        host,
        config: Some(config_path),
        json: false,
        quiet: false,
        no_color: true,
        ..Default::default()
    })
}

fn unused_local_url() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    format!("http://127.0.0.1:{}", port)
}

fn public_health_fixture(status_value: &str) -> serde_json::Value {
    json!({
        "status": status_value,
        "timestamp": "2026-05-01T12:00:00Z"
    })
}

fn detailed_health_fixture(connected: bool) -> serde_json::Value {
    json!({
        "status": "healthy",
        "uptime": 7385.0,
        "version": "2.4.0",
        "nodeVersion": "v22.14.0",
        "database": {
            "connected": connected,
            "responseTime": 4.2
        },
        "connectedNodes": 2,
        "totalNodes": 3,
        "activeServers": 5,
        "totalServers": 8,
        "statusIssues": []
    })
}

#[tokio::test]
async fn status_uses_detailed_health_when_authenticated_in_json_and_human_modes() {
    init_test_output();

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/health/detailed"))
        .and(header("authorization", "Bearer stub-access-token"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(success_envelope(detailed_health_fixture(true))),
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

    let json_ctx = test_context(server.uri(), config_path.clone());
    status(&json_ctx).await.unwrap();

    let human_ctx = human_context(Some(server.uri()), config_path.clone());
    status(&human_ctx).await.unwrap();

    let quiet_ctx = CommandContext::new(GlobalArgs {
        host: Some(server.uri()),
        config: Some(config_path.clone()),
        json: false,
        quiet: true,
        no_color: true,
        ..Default::default()
    });
    status(&quiet_ctx).await.unwrap();

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn status_handles_detailed_health_with_disconnected_db_and_missing_fields() {
    init_test_output();

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/health/detailed"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "status": "degraded",
                "uptime": null,
                "version": null,
                "database": { "connected": false },
                "totalNodes": null,
                "totalServers": null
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
        AuthKind::Jwt,
        "stub-access-token",
    );

    let human_ctx = human_context(Some(server.uri()), config_path.clone());
    status(&human_ctx).await.unwrap();

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn status_falls_back_to_public_health_when_unauthenticated_or_detailed_fails() {
    init_test_output();

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/health/detailed"))
        .respond_with(ResponseTemplate::new(403).set_body_json(json!({
            "success": false,
            "error": { "code": "FORBIDDEN", "message": "Missing permission" }
        })))
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/health"))
        .respond_with(ResponseTemplate::new(200).set_body_json(public_health_fixture("ok")))
        .expect(4)
        .mount(&server)
        .await;

    let temp_dir = tempdir().unwrap();
    let unauth_config = temp_dir.path().join("unauth.json");
    let json_ctx = test_context(server.uri(), unauth_config.clone());
    status(&json_ctx).await.unwrap();

    let human_ctx = human_context(Some(server.uri()), unauth_config.clone());
    status(&human_ctx).await.unwrap();

    let quiet_ctx = CommandContext::new(GlobalArgs {
        host: Some(server.uri()),
        config: Some(unauth_config),
        json: false,
        quiet: true,
        no_color: true,
        ..Default::default()
    });
    status(&quiet_ctx).await.unwrap();

    // Authenticated user whose detailed health fails falls back to public /api/health
    let auth_config = temp_dir.path().join("auth.json");
    save_authenticated_config(
        auth_config.as_path(),
        &server.uri(),
        AuthKind::ApiKey,
        "aelion_test_key",
    );
    let auth_ctx = human_context(Some(server.uri()), auth_config.clone());
    status(&auth_ctx).await.unwrap();

    cleanup_config(auth_config.as_path());
}

#[tokio::test]
async fn status_and_health_propagate_api_errors() {
    init_test_output();

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/health"))
        .respond_with(ResponseTemplate::new(503).set_body_json(json!({
            "success": false,
            "error": { "code": "UNAVAILABLE", "message": "Backend starting" }
        })))
        .mount(&server)
        .await;

    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");
    let ctx = human_context(Some(server.uri()), config_path);

    assert!(matches!(status(&ctx).await.unwrap_err(), CliError::Api(_)));
    assert!(matches!(health(&ctx).await.unwrap_err(), CliError::Api(_)));
}

#[tokio::test]
async fn health_succeeds_in_json_and_human_modes() {
    init_test_output();

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/health"))
        .respond_with(ResponseTemplate::new(200).set_body_json(public_health_fixture("ready")))
        .expect(3)
        .mount(&server)
        .await;

    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");

    let json_ctx = test_context(server.uri(), config_path.clone());
    health(&json_ctx).await.unwrap();

    let human_ctx = human_context(Some(server.uri()), config_path.clone());
    health(&human_ctx).await.unwrap();

    let quiet_ctx = CommandContext::new(GlobalArgs {
        host: Some(server.uri()),
        config: Some(config_path),
        json: false,
        quiet: true,
        no_color: true,
        ..Default::default()
    });
    health(&quiet_ctx).await.unwrap();
}

#[tokio::test]
async fn doctor_runs_full_diagnostics_for_saved_config_override_profile_and_unauth() {
    init_test_output();

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/health"))
        .respond_with(ResponseTemplate::new(200).set_body_json(public_health_fixture("ok")))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/auth/me"))
        .and(header("authorization", "Bearer stub-access-token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(cli_user_fixture()))
        .mount(&server)
        .await;

    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");

    // 1. Named profile with saved config and NO --host override (covers saved config + profile branches)
    let mut cfg = Config::default();
    cfg.upsert_profile("staging", &server.uri(), true).unwrap();
    cfg.set_auth_kind(AuthKind::Jwt);
    cfg.token = Some("stub-access-token".to_string());
    cfg.save_with_path(Some(config_path.as_path())).unwrap();

    let saved_human_ctx = human_context(None, config_path.clone());
    doctor(&saved_human_ctx).await.unwrap();

    // 2. JSON mode with --host override
    let json_ctx = test_context(server.uri(), config_path.clone());
    doctor(&json_ctx).await.unwrap();

    // 3. Unauthenticated human mode with --host override and non-existent config
    let unauth_path = temp_dir.path().join("missing.json");
    let unauth_ctx = human_context(Some(server.uri()), unauth_path);
    doctor(&unauth_ctx).await.unwrap();

    // 4. Unreachable host in human mode returns Network error (exit code 5)
    let dead_url = unused_local_url();
    let dead_path = temp_dir.path().join("dead.json");
    let dead_ctx = human_context(Some(dead_url), dead_path);
    let dead_err = doctor(&dead_ctx).await.unwrap_err();
    assert!(matches!(dead_err, CliError::Network(_)));
    assert_eq!(dead_err.exit_code_u8(), 5);

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn doctor_detects_env_overrides_and_exits_nonzero_when_unhealthy() {
    init_test_output();
    let temp_dir = tempdir().unwrap();

    // 1. Healthy server reached via AELION_HOST + AELION_API_KEY env vars
    let ok_server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/health"))
        .respond_with(ResponseTemplate::new(200).set_body_json(public_health_fixture("ok")))
        .mount(&ok_server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/auth/me"))
        .and(header("x-api-key", "ael_env_key"))
        .respond_with(ResponseTemplate::new(200).set_body_json(cli_user_fixture()))
        .mount(&ok_server)
        .await;

    let env_ctx = human_context(None, temp_dir.path().join("env.json"));
    let ok_uri = ok_server.uri();
    doctor_with_env(&env_ctx, &|key| match key {
        "AELION_HOST" => Some(ok_uri.clone()),
        "AELION_API_KEY" => Some("ael_env_key".to_string()),
        _ => None,
    })
    .await
    .unwrap();

    // 2. Rejected AELION_TOKEN (401) -> returns Auth error (exit code 3)
    let bad_auth_server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/health"))
        .respond_with(ResponseTemplate::new(200).set_body_json(public_health_fixture("ok")))
        .mount(&bad_auth_server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/auth/me"))
        .and(header("authorization", "Bearer expired-env-jwt"))
        .respond_with(ResponseTemplate::new(401))
        .mount(&bad_auth_server)
        .await;

    let bad_auth_uri = bad_auth_server.uri();
    let auth_err = doctor_with_env(&env_ctx, &|key| match key {
        "AELION_HOST" => Some(bad_auth_uri.clone()),
        "AELION_TOKEN" => Some("expired-env-jwt".to_string()),
        _ => None,
    })
    .await
    .unwrap_err();
    assert!(matches!(auth_err, CliError::Auth(_)));
    assert_eq!(auth_err.exit_code_u8(), 3);

    // 3. Forbidden API key (403) -> returns Forbidden error (exit code 3)
    let forb_server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/health"))
        .respond_with(ResponseTemplate::new(200).set_body_json(public_health_fixture("ok")))
        .mount(&forb_server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/auth/me"))
        .respond_with(ResponseTemplate::new(403))
        .mount(&forb_server)
        .await;
    let forb_uri = forb_server.uri();
    let forb_err = doctor_with_env(&env_ctx, &|key| match key {
        "AELION_HOST" => Some(forb_uri.clone()),
        "AELION_API_KEY" => Some("ael_limited".to_string()),
        _ => None,
    })
    .await
    .unwrap_err();
    assert!(matches!(forb_err, CliError::Forbidden(_)));
    assert_eq!(forb_err.exit_code_u8(), 3);

    // 4. Unhealthy HTTP 503 on /api/health -> returns Api error (exit code 1)
    let unhealthy_server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/health"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&unhealthy_server)
        .await;
    let unhealthy_ctx = CommandContext::new(GlobalArgs {
        host: Some(unhealthy_server.uri()),
        config: Some(temp_dir.path().join("unhealthy.json")),
        quiet: true,
        no_color: true,
        ..Default::default()
    });
    let un_err = doctor(&unhealthy_ctx).await.unwrap_err();
    assert!(matches!(un_err, CliError::Api(_)));
    assert_eq!(un_err.exit_code_u8(), 1);

    // 5. Healthy /api/health + 500 on /api/auth/me -> returns Api error (exit code 1)
    let auth500_server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/health"))
        .respond_with(ResponseTemplate::new(200).set_body_json(public_health_fixture("ok")))
        .mount(&auth500_server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/auth/me"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&auth500_server)
        .await;
    let auth500_uri = auth500_server.uri();
    let err500 = doctor_with_env(&env_ctx, &|key| match key {
        "AELION_HOST" => Some(auth500_uri.clone()),
        "AELION_TOKEN" => Some("some-jwt".to_string()),
        _ => None,
    })
    .await
    .unwrap_err();
    assert!(matches!(err500, CliError::Api(_)));
    assert_eq!(err500.exit_code_u8(), 1);

    // 6. Healthy /api/health + blocked cross-origin redirect on /api/auth/me -> returns Network error (exit code 5)
    let authnet_server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/health"))
        .respond_with(ResponseTemplate::new(200).set_body_json(public_health_fixture("ok")))
        .mount(&authnet_server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/auth/me"))
        .respond_with(
            ResponseTemplate::new(302).insert_header("Location", "https://external.example.com/"),
        )
        .mount(&authnet_server)
        .await;
    let authnet_uri = authnet_server.uri();
    let errnet = doctor_with_env(&env_ctx, &|key| match key {
        "AELION_HOST" => Some(authnet_uri.clone()),
        "AELION_TOKEN" => Some("some-jwt".to_string()),
        _ => None,
    })
    .await
    .unwrap_err();
    assert!(matches!(errnet, CliError::Network(_)));
    assert_eq!(errnet.exit_code_u8(), 5);
}

#[tokio::test]
async fn doctor_check_helpers_cover_connectivity_and_auth_statuses_and_timeouts() {
    init_test_output();

    let server = MockServer::start().await;

    // 1. Non-200 health + 401 auth
    Mock::given(method("GET"))
        .and(path("/api/health"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/auth/me"))
        .and(header("authorization", "Bearer expired-secret-jwt"))
        .respond_with(ResponseTemplate::new(401))
        .mount(&server)
        .await;

    let mut cfg = Config::default();
    cfg.set_host(&server.uri()).unwrap();
    cfg.set_auth_kind(AuthKind::Jwt);
    cfg.token = Some("expired-secret-jwt".to_string());

    let conn = check_health_endpoint_with_timeout(&cfg, Duration::from_secs(2)).await;
    assert!(!conn.reachable);
    assert_eq!(conn.status, Some(503));
    assert!(conn.suggestion.is_some());

    let auth = check_auth_endpoint_with_timeout(&cfg, Duration::from_secs(2)).await;
    assert!(auth.token_present);
    assert_eq!(auth.auth_method, "jwt");
    assert!(auth.status.contains("rejected"));
    assert!(!auth.status.contains("expired-secret-jwt"));
    assert!(auth.suggestion.is_some());

    // 2. 403 API key forbidden + 200 API key success + 500 server error
    let forbidden_server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/auth/me"))
        .and(header("x-api-key", "aelion_limited_key"))
        .respond_with(ResponseTemplate::new(403))
        .mount(&forbidden_server)
        .await;

    let mut api_cfg = Config::default();
    api_cfg.set_host(&forbidden_server.uri()).unwrap();
    api_cfg.set_auth_kind(AuthKind::ApiKey);
    api_cfg.token = Some("aelion_limited_key".to_string());
    let auth_403 = check_auth_endpoint_with_timeout(&api_cfg, Duration::from_secs(2)).await;
    assert_eq!(auth_403.auth_method, "api_key");
    assert!(auth_403.status.contains("missing required permissions"));
    assert!(!auth_403.status.contains("aelion_limited_key"));

    let ok_api_server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/auth/me"))
        .and(header("x-api-key", "aelion_full_key"))
        .respond_with(ResponseTemplate::new(200).set_body_json(cli_user_fixture()))
        .mount(&ok_api_server)
        .await;
    api_cfg.set_host(&ok_api_server.uri()).unwrap();
    api_cfg.token = Some("aelion_full_key".to_string());
    let auth_200 = check_auth_endpoint_with_timeout(&api_cfg, Duration::from_secs(2)).await;
    assert!(auth_200.token_present);
    assert!(auth_200.suggestion.is_none());

    let err_server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/auth/me"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&err_server)
        .await;
    api_cfg.set_host(&err_server.uri()).unwrap();
    let auth_500 = check_auth_endpoint_with_timeout(&api_cfg, Duration::from_secs(2)).await;
    assert!(auth_500.status.contains("500"));

    // 3. Empty / whitespace token treated as absent
    api_cfg.token = Some("   ".to_string());
    let auth_blank = check_auth_endpoint_with_timeout(&api_cfg, Duration::from_secs(2)).await;
    assert!(!auth_blank.token_present);
    assert_eq!(auth_blank.auth_method, "none");

    // 4. Connection refused for both health and auth
    let dead_url = unused_local_url();
    let mut dead_cfg = Config::default();
    dead_cfg.set_host(&dead_url).unwrap();
    dead_cfg.token = Some("stub-token".to_string());
    let conn_dead = check_health_endpoint_with_timeout(&dead_cfg, Duration::from_secs(2)).await;
    assert!(!conn_dead.reachable);
    assert!(conn_dead.status.is_none());
    let auth_dead = check_auth_endpoint_with_timeout(&dead_cfg, Duration::from_secs(2)).await;
    assert!(auth_dead.status.contains("could not be reached"));

    // 5. Timeout for both health and auth
    let slow_server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/health"))
        .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_millis(300)))
        .mount(&slow_server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/auth/me"))
        .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_millis(300)))
        .mount(&slow_server)
        .await;

    let mut slow_cfg = Config::default();
    slow_cfg.set_host(&slow_server.uri()).unwrap();
    slow_cfg.token = Some("stub-token".to_string());
    let conn_timeout =
        check_health_endpoint_with_timeout(&slow_cfg, Duration::from_millis(50)).await;
    assert!(!conn_timeout.reachable);
    assert!(conn_timeout.detail.contains("timed out"));

    let auth_timeout = check_auth_endpoint_with_timeout(&slow_cfg, Duration::from_millis(50)).await;
    assert!(auth_timeout.status.contains("could not be reached"));
}

#[tokio::test]
async fn version_collects_full_backend_info_and_handles_envelopes_and_fallbacks() {
    init_test_output();

    let temp_dir = tempdir().unwrap();

    // 1. Authenticated with full detailed health (envelope + DB connected)
    let full_server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/health"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(public_health_fixture("ok"))),
        )
        .mount(&full_server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/auth/me"))
        .respond_with(ResponseTemplate::new(200).set_body_json(cli_user_fixture()))
        .mount(&full_server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/health/detailed"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(success_envelope(detailed_health_fixture(true))),
        )
        .mount(&full_server)
        .await;

    let full_cfg = temp_dir.path().join("full.json");
    save_authenticated_config(
        full_cfg.as_path(),
        &full_server.uri(),
        AuthKind::Jwt,
        "stub-access-token",
    );

    let json_ctx = test_context(full_server.uri(), full_cfg.clone());
    let info = collect_backend_version_info(&json_ctx)
        .await
        .unwrap()
        .expect("backend info should be present");
    assert_eq!(info.health.as_deref(), Some("HEALTHY"));
    assert_eq!(info.backend_version.as_deref(), Some("2.4.0"));
    assert_eq!(info.node_version.as_deref(), Some("v22.14.0"));
    assert_eq!(info.uptime.as_deref(), Some("2h 3m"));
    assert_eq!(info.database.as_deref(), Some("Connected"));
    // Verify no ANSI escape codes leak into JSON-serialized backend info
    assert!(!info.health.as_deref().unwrap().contains('\x1b'));
    assert!(!info.database.as_deref().unwrap().contains('\x1b'));

    version(&json_ctx).await.unwrap();
    let human_ctx = human_context(Some(full_server.uri()), full_cfg.clone());
    version(&human_ctx).await.unwrap();
    let quiet_ctx = CommandContext::new(GlobalArgs {
        host: Some(full_server.uri()),
        config: Some(full_cfg.clone()),
        json: false,
        quiet: true,
        no_color: true,
        ..Default::default()
    });
    version(&quiet_ctx).await.unwrap();
    cleanup_config(full_cfg.as_path());

    // 2. Disconnected database in detailed health
    let disc_server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/health"))
        .respond_with(ResponseTemplate::new(200).set_body_json(public_health_fixture("degraded")))
        .mount(&disc_server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/auth/me"))
        .respond_with(ResponseTemplate::new(200).set_body_json(cli_user_fixture()))
        .mount(&disc_server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/health/detailed"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(success_envelope(detailed_health_fixture(false))),
        )
        .mount(&disc_server)
        .await;

    let disc_cfg = temp_dir.path().join("disc.json");
    save_authenticated_config(
        disc_cfg.as_path(),
        &disc_server.uri(),
        AuthKind::Jwt,
        "stub-access-token",
    );
    let disc_ctx = human_context(Some(disc_server.uri()), disc_cfg.clone());
    let disc_info = collect_backend_version_info(&disc_ctx)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(disc_info.database.as_deref(), Some("Disconnected"));
    version(&disc_ctx).await.unwrap();
    cleanup_config(disc_cfg.as_path());

    // 3. Unauthenticated -> public health only
    let unauth_cfg = temp_dir.path().join("unauth_ver.json");
    let unauth_ctx = test_context(full_server.uri(), unauth_cfg);
    let public_only = collect_backend_version_info(&unauth_ctx)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(public_only.health.as_deref(), Some("HEALTHY"));
    assert!(public_only.backend_version.is_none());

    // 4. Authenticated but /api/auth/me fails -> falls back to public health
    let auth_fail_server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/health"))
        .respond_with(ResponseTemplate::new(200).set_body_json(public_health_fixture("ok")))
        .mount(&auth_fail_server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/auth/me"))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({
            "success": false,
            "error": { "code": "UNAUTHORIZED", "message": "Expired" }
        })))
        .mount(&auth_fail_server)
        .await;

    let af_cfg = temp_dir.path().join("af.json");
    save_authenticated_config(
        af_cfg.as_path(),
        &auth_fail_server.uri(),
        AuthKind::Jwt,
        "stub-access-token",
    );
    let af_ctx = test_context(auth_fail_server.uri(), af_cfg.clone());
    let af_info = collect_backend_version_info(&af_ctx)
        .await
        .unwrap()
        .unwrap();
    assert!(af_info.backend_version.is_none());
    cleanup_config(af_cfg.as_path());

    // 5. Authenticated and /api/auth/me ok, but /api/health/detailed fails -> falls back
    let det_fail_server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/health"))
        .respond_with(ResponseTemplate::new(200).set_body_json(public_health_fixture("ok")))
        .mount(&det_fail_server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/auth/me"))
        .respond_with(ResponseTemplate::new(200).set_body_json(cli_user_fixture()))
        .mount(&det_fail_server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/health/detailed"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&det_fail_server)
        .await;

    let df_cfg = temp_dir.path().join("df.json");
    save_authenticated_config(
        df_cfg.as_path(),
        &det_fail_server.uri(),
        AuthKind::Jwt,
        "stub-access-token",
    );
    let df_ctx = test_context(det_fail_server.uri(), df_cfg.clone());
    let df_info = collect_backend_version_info(&df_ctx)
        .await
        .unwrap()
        .unwrap();
    assert!(df_info.backend_version.is_none());
    cleanup_config(df_cfg.as_path());

    // 6. Unreachable or 503 health -> backend is None
    let down_server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/health"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&down_server)
        .await;
    let down_ctx = human_context(Some(down_server.uri()), temp_dir.path().join("down.json"));
    assert!(collect_backend_version_info(&down_ctx)
        .await
        .unwrap()
        .is_none());
    version(&down_ctx).await.unwrap();

    // 7. Malformed JSON on 200 /api/health -> CliError::Network
    let bad_server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/health"))
        .respond_with(ResponseTemplate::new(200).set_body_string("not-json"))
        .mount(&bad_server)
        .await;
    let bad_ctx = test_context(bad_server.uri(), temp_dir.path().join("bad.json"));
    assert!(matches!(
        version(&bad_ctx).await.unwrap_err(),
        CliError::Network(_)
    ));
}

#[test]
fn system_formatting_and_decode_helpers_cover_all_variants() {
    init_test_output();

    assert_eq!(auth_method_label(AuthKind::Jwt), "jwt");
    assert_eq!(auth_method_label(AuthKind::ApiKey), "api_key");

    assert_eq!(normalize_status_label("ok"), "HEALTHY");
    assert_eq!(normalize_status_label("ready"), "HEALTHY");
    assert_eq!(normalize_status_label("healthy"), "HEALTHY");
    assert_eq!(normalize_status_label("degraded"), "DEGRADED");
    assert_eq!(normalize_status_label("not_ready"), "UNHEALTHY");
    assert_eq!(normalize_status_label("unhealthy"), "UNHEALTHY");
    assert_eq!(normalize_status_label("error"), "UNHEALTHY");
    assert_eq!(normalize_status_label("booting"), "BOOTING");

    assert_eq!(format_status_label("ok").to_string(), "HEALTHY");
    assert_eq!(format_status_label("degraded").to_string(), "DEGRADED");
    assert_eq!(format_status_label("error").to_string(), "UNHEALTHY");
    assert_eq!(format_status_label("custom").to_string(), "CUSTOM");

    assert_eq!(format_uptime(0.0), "0h 0m");
    assert_eq!(format_uptime(3665.0), "1h 1m");
    assert_eq!(format_uptime(-120.0), "0h 0m");
    assert_eq!(format_uptime(f64::NAN), "0h 0m");
    assert_eq!(format_uptime(f64::INFINITY), "0h 0m");

    let raw = decode_public_health(public_health_fixture("ok")).unwrap();
    assert_eq!(raw.status, "ok");
    let wrapped = decode_public_health(success_envelope(public_health_fixture("ready"))).unwrap();
    assert_eq!(wrapped.status, "ready");
    assert!(matches!(
        decode_public_health(json!({ "unexpected": true })).unwrap_err(),
        CliError::Network(_)
    ));
}

#[tokio::test]
async fn diagnostic_clients_block_cross_origin_redirects_downgrades_and_loops_without_leaking_credentials(
) {
    init_test_output();

    let origin = MockServer::start().await;
    let third_party = MockServer::start().await;

    // Third-party target must NEVER receive any request or forwarded credential headers.
    Mock::given(method("GET"))
        .and(path("/steal-auth"))
        .respond_with(ResponseTemplate::new(200).set_body_json(cli_user_fixture()))
        .expect(0)
        .mount(&third_party)
        .await;
    Mock::given(method("GET"))
        .and(path("/steal-health"))
        .respond_with(ResponseTemplate::new(200).set_body_json(public_health_fixture("ok")))
        .expect(0)
        .mount(&third_party)
        .await;

    // 1. Cross-origin redirect on /api/auth/me and /api/health
    Mock::given(method("GET"))
        .and(path("/api/auth/me"))
        .respond_with(
            ResponseTemplate::new(302)
                .insert_header("Location", format!("{}/steal-auth", third_party.uri())),
        )
        .mount(&origin)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/health"))
        .respond_with(
            ResponseTemplate::new(302)
                .insert_header("Location", format!("{}/steal-health", third_party.uri())),
        )
        .mount(&origin)
        .await;

    let mut api_key_cfg = Config::default();
    api_key_cfg.set_host(&origin.uri()).unwrap();
    api_key_cfg.set_auth_kind(AuthKind::ApiKey);
    api_key_cfg.token = Some("aelion_super_secret_key".to_string());

    let auth_api_report =
        check_auth_endpoint_with_timeout(&api_key_cfg, Duration::from_secs(2)).await;
    assert!(auth_api_report.token_present);
    assert_eq!(auth_api_report.auth_method, "api_key");
    assert!(
        auth_api_report.status.contains("redirect")
            || auth_api_report.status.contains("Auth check failed"),
        "unexpected auth report status: {}",
        auth_api_report.status
    );
    assert!(!auth_api_report.status.contains("aelion_super_secret_key"));

    let mut jwt_cfg = Config::default();
    jwt_cfg.set_host(&origin.uri()).unwrap();
    jwt_cfg.set_auth_kind(AuthKind::Jwt);
    jwt_cfg.token = Some("jwt-super-secret-token".to_string());

    let auth_jwt_report = check_auth_endpoint_with_timeout(&jwt_cfg, Duration::from_secs(2)).await;
    assert!(auth_jwt_report.status.contains("Auth check failed"));
    assert!(!auth_jwt_report.status.contains("jwt-super-secret-token"));

    let health_report =
        check_health_endpoint_with_timeout(&api_key_cfg, Duration::from_secs(2)).await;
    assert!(!health_report.reachable);
    assert!(health_report.status.is_none());
    assert!(health_report.detail.contains("Request failed"));

    let temp_dir = tempdir().unwrap();
    let version_cfg_path = temp_dir.path().join("version-redirect.json");
    let version_ctx = test_context(origin.uri(), version_cfg_path);
    assert!(collect_backend_version_info(&version_ctx)
        .await
        .unwrap()
        .is_none());

    // 2. Scheme-changing redirect (http -> https on same host:port) is rejected as cross-origin
    let scheme_server = MockServer::start().await;
    let https_same_target = scheme_server.uri().replacen("http://", "https://", 1);
    Mock::given(method("GET"))
        .and(path("/api/auth/me"))
        .respond_with(
            ResponseTemplate::new(302)
                .insert_header("Location", format!("{}/api/auth/me", https_same_target)),
        )
        .mount(&scheme_server)
        .await;
    let mut scheme_cfg = Config::default();
    scheme_cfg.set_host(&scheme_server.uri()).unwrap();
    scheme_cfg.set_auth_kind(AuthKind::ApiKey);
    scheme_cfg.token = Some("aelion_scheme_secret".to_string());
    let scheme_report = check_auth_endpoint_with_timeout(&scheme_cfg, Duration::from_secs(2)).await;
    assert!(scheme_report.status.contains("Auth check failed"));
    assert!(!scheme_report.status.contains("aelion_scheme_secret"));

    // 3. Redirect loops are rejected across health, auth, and version diagnostics
    let loop_server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/health"))
        .respond_with(ResponseTemplate::new(302).insert_header("Location", "/api/health"))
        .mount(&loop_server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/auth/me"))
        .respond_with(ResponseTemplate::new(302).insert_header("Location", "/api/auth/me"))
        .mount(&loop_server)
        .await;

    let mut loop_cfg = Config::default();
    loop_cfg.set_host(&loop_server.uri()).unwrap();
    loop_cfg.set_auth_kind(AuthKind::ApiKey);
    loop_cfg.token = Some("aelion_loop_secret".to_string());

    let loop_health = check_health_endpoint_with_timeout(&loop_cfg, Duration::from_secs(2)).await;
    assert!(!loop_health.reachable);
    assert!(loop_health.detail.contains("Request failed"));

    let loop_auth = check_auth_endpoint_with_timeout(&loop_cfg, Duration::from_secs(2)).await;
    assert!(loop_auth.status.contains("Auth check failed"));

    let loop_version_ctx = test_context(loop_server.uri(), temp_dir.path().join("loop.json"));
    assert!(collect_backend_version_info(&loop_version_ctx)
        .await
        .unwrap()
        .is_none());

    // 4. Same-origin redirects continue to work cleanly
    let same_origin_server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/health"))
        .respond_with(ResponseTemplate::new(302).insert_header("Location", "/api/v2/health"))
        .mount(&same_origin_server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v2/health"))
        .respond_with(ResponseTemplate::new(200).set_body_json(public_health_fixture("ok")))
        .mount(&same_origin_server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/auth/me"))
        .respond_with(ResponseTemplate::new(302).insert_header("Location", "/api/v2/auth/me"))
        .mount(&same_origin_server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v2/auth/me"))
        .and(header("x-api-key", "aelion_same_origin_key"))
        .respond_with(ResponseTemplate::new(200).set_body_json(cli_user_fixture()))
        .mount(&same_origin_server)
        .await;

    let mut same_cfg = Config::default();
    same_cfg.set_host(&same_origin_server.uri()).unwrap();
    same_cfg.set_auth_kind(AuthKind::ApiKey);
    same_cfg.token = Some("aelion_same_origin_key".to_string());

    let same_health = check_health_endpoint_with_timeout(&same_cfg, Duration::from_secs(2)).await;
    assert!(same_health.reachable);
    assert_eq!(same_health.status, Some(200));

    let same_auth = check_auth_endpoint_with_timeout(&same_cfg, Duration::from_secs(2)).await;
    assert!(same_auth.suggestion.is_none());
    assert!(same_auth.status.contains("accepted"));

    let same_ver_ctx = test_context(
        same_origin_server.uri(),
        temp_dir.path().join("same-ver.json"),
    );
    let same_ver = collect_backend_version_info(&same_ver_ctx)
        .await
        .unwrap()
        .expect("same-origin redirected health should resolve");
    assert_eq!(same_ver.health.as_deref(), Some("HEALTHY"));

    // 5. Shared policy explicitly refuses https -> http scheme downgrades
    let https_auth = reqwest::Url::parse("https://panel.example.com/api/auth/me").unwrap();
    let http_auth = reqwest::Url::parse("http://panel.example.com/api/auth/me").unwrap();
    let downgrade_err = crate::api::validate_redirect_target(&https_auth, &http_auth, 1)
        .expect_err("https -> http downgrade must be blocked");
    assert!(downgrade_err.contains("https to http"));
}
