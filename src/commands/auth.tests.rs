use super::{
    list_sessions, login, login_with_prompts, logout, map_prompt_error, redact_secret,
    revoke_all_sessions, revoke_session, whoami,
};
use crate::cli::{CommandContext, GlobalArgs};
use crate::commands::test_support::{
    cleanup_config, cli_user_fixture, confirmed_test_context, init_test_output,
    live_backend_api_key, live_backend_jwt_token, live_backend_password, live_backend_url,
    live_backend_username, save_authenticated_config, session_fixture, success_envelope,
    test_context,
};
use crate::config::{AuthKind, Config};
use crate::error::CliError;
use serde_json::json;
use std::path::PathBuf;
use tempfile::tempdir;
use wiremock::matchers::{body_json, header, method, path};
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

#[tokio::test]
async fn login_with_password_uses_stub_cli_login_and_persists_session() {
    init_test_output();

    if let Some(base_url) = live_backend_url() {
        let username = live_backend_username().expect("AELION_CLI_TEST_USERNAME is required when AELION_CLI_TEST_BACKEND_URL is set for password-login tests");
        let password = live_backend_password().expect("AELION_CLI_TEST_PASSWORD is required when AELION_CLI_TEST_BACKEND_URL is set for password-login tests");

        let temp_dir = tempdir().unwrap();
        let config_path = temp_dir.path().join("config.json");
        let context = test_context(base_url.clone(), config_path.clone());

        login(&context, Some(username), Some(password), None)
            .await
            .unwrap();

        cleanup_config(config_path.as_path());
        return;
    }

    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/auth/cli/login"))
        .and(body_json(json!({
            "username": "cli",
            "password": "Test123!"
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "success": true,
            "data": {
                "accessToken": "stub-access-token",
                "refreshToken": "stub-refresh-token",
                "user": cli_user_fixture()
            }
        })))
        .mount(&server)
        .await;

    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");
    let context = test_context(server.uri(), config_path.clone());

    login(
        &context,
        Some("cli".to_string()),
        Some("Test123!".to_string()),
        None,
    )
    .await
    .unwrap();

    let saved = Config::load_with_path(Some(config_path.as_path())).unwrap();
    assert_eq!(saved.host, server.uri());
    assert_eq!(saved.auth_kind(), AuthKind::Jwt);
    assert_eq!(saved.token.as_deref(), Some("stub-access-token"));
    assert_eq!(saved.refresh_token.as_deref(), Some("stub-refresh-token"));
    assert_eq!(saved.user_id.as_deref(), Some("user_cli"));
    assert_eq!(saved.username.as_deref(), Some("cli"));

    // Also verify human output path
    let human_ctx = human_context(server.uri(), config_path.clone());
    login(
        &human_ctx,
        Some("cli".to_string()),
        Some("Test123!".to_string()),
        None,
    )
    .await
    .unwrap();

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn login_with_api_key_uses_stub_auth_me_and_persists_identity() {
    init_test_output();

    if let Some(base_url) = live_backend_url() {
        let api_key = live_backend_api_key().expect("AELION_CLI_TEST_API_KEY is required when AELION_CLI_TEST_BACKEND_URL is set for api-key login tests");

        let temp_dir = tempdir().unwrap();
        let config_path = temp_dir.path().join("config.json");
        let context = test_context(base_url.clone(), config_path.clone());

        login(&context, None, None, Some(api_key)).await.unwrap();

        cleanup_config(config_path.as_path());
        return;
    }

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/auth/me"))
        .and(header("x-api-key", "aelion_test_key"))
        .respond_with(ResponseTemplate::new(200).set_body_json(cli_user_fixture()))
        .mount(&server)
        .await;

    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");
    let context = test_context(server.uri(), config_path.clone());

    login(&context, None, None, Some("aelion_test_key".to_string()))
        .await
        .unwrap();

    let saved = Config::load_with_path(Some(config_path.as_path())).unwrap();
    assert_eq!(saved.host, server.uri());
    assert_eq!(saved.auth_kind(), AuthKind::ApiKey);
    assert_eq!(saved.token.as_deref(), Some("aelion_test_key"));
    assert!(saved.refresh_token.is_none());
    assert_eq!(saved.user_id.as_deref(), Some("user_cli"));
    assert_eq!(saved.username.as_deref(), Some("cli"));

    // Also verify human output path
    let human_ctx = human_context(server.uri(), config_path.clone());
    login(&human_ctx, None, None, Some("aelion_test_key".to_string()))
        .await
        .unwrap();

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn login_rejects_empty_credentials_before_sending_requests() {
    init_test_output();

    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&server)
        .await;

    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");
    let ctx = test_context(server.uri(), config_path);

    assert!(matches!(
        login(&ctx, None, None, Some("   ".to_string()))
            .await
            .unwrap_err(),
        CliError::Auth(_)
    ));
    assert!(matches!(
        login(&ctx, Some("   ".to_string()), Some("pw".to_string()), None)
            .await
            .unwrap_err(),
        CliError::Auth(_)
    ));
    assert!(matches!(
        login(&ctx, Some("cli".to_string()), Some("".to_string()), None)
            .await
            .unwrap_err(),
        CliError::Auth(_)
    ));
    assert!(matches!(
        login(&ctx, Some("cli".to_string()), Some("   ".to_string()), None)
            .await
            .unwrap_err(),
        CliError::Auth(_)
    ));
}

#[tokio::test]
async fn login_rejects_two_factor_and_empty_access_token_without_saving() {
    init_test_output();

    let payloads = [
        json!({
            "success": true,
            "data": {
                "accessToken": "",
                "requiresTwoFactor": true,
                "twoFactorToken": "2fa-opaque"
            }
        }),
        json!({
            "success": true,
            "data": {
                "accessToken": "",
                "requiresTwoFactorSetup": true
            }
        }),
        json!({
            "success": true,
            "data": {
                "accessToken": "   "
            }
        }),
    ];

    for payload in payloads {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/auth/cli/login"))
            .respond_with(ResponseTemplate::new(200).set_body_json(payload))
            .mount(&server)
            .await;

        let temp_dir = tempdir().unwrap();
        let config_path = temp_dir.path().join("config.json");
        let ctx = test_context(server.uri(), config_path.clone());

        let err = login(
            &ctx,
            Some("cli".to_string()),
            Some("Test123!".to_string()),
            None,
        )
        .await
        .unwrap_err();
        assert!(matches!(err, CliError::Auth(_)));
        assert!(!config_path.exists());
    }
}

#[tokio::test]
async fn login_redacts_secrets_when_backend_echoes_credentials_in_errors() {
    init_test_output();

    let secret_pw = "SuperSecretPass!99";
    let secret_key = "aelion_super_secret_key_99";

    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/auth/cli/login"))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({
            "success": false,
            "error": {
                "code": "INVALID_CREDENTIALS",
                "message": format!("Rejected password {}", secret_pw)
            }
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/auth/me"))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({
            "success": false,
            "error": {
                "code": "INVALID_API_KEY",
                "message": format!("Invalid key {}", secret_key)
            }
        })))
        .mount(&server)
        .await;

    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");
    let ctx = human_context(server.uri(), config_path);

    let pw_err = login(
        &ctx,
        Some("cli".to_string()),
        Some(secret_pw.to_string()),
        None,
    )
    .await
    .unwrap_err();
    let pw_msg = pw_err.to_string();
    assert!(!pw_msg.contains(secret_pw), "password leaked: {pw_msg}");
    assert!(pw_msg.contains("[REDACTED]"));

    let key_err = login(&ctx, None, None, Some(secret_key.to_string()))
        .await
        .unwrap_err();
    let key_msg = key_err.to_string();
    assert!(!key_msg.contains(secret_key), "api key leaked: {key_msg}");
    assert!(key_msg.contains("[REDACTED]"));
}

#[tokio::test]
async fn login_with_prompts_handles_non_interactive_failures_without_panicking() {
    init_test_output();

    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/auth/cli/login"))
        .and(body_json(json!({
            "username": "prompted_user",
            "password": "prompted_password"
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "success": true,
            "data": {
                "accessToken": "prompted-token"
            }
        })))
        .mount(&server)
        .await;

    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");
    let ctx = test_context(server.uri(), config_path.clone());

    let user_err = login_with_prompts(
        &ctx,
        None,
        Some("pw".to_string()),
        None,
        || Err(map_prompt_error("username", "pass --username", "EOF")),
        || unreachable!("password prompt should not run"),
    )
    .await
    .unwrap_err();
    assert!(matches!(user_err, CliError::Config(_)));
    assert!(user_err.to_string().contains("username"));

    let pass_err = login_with_prompts(
        &ctx,
        Some("cli".to_string()),
        None,
        None,
        || unreachable!("username prompt should not run"),
        || Err(map_prompt_error("password", "pass --password", "not a tty")),
    )
    .await
    .unwrap_err();
    assert!(matches!(pass_err, CliError::Config(_)));
    assert!(pass_err.to_string().contains("password"));

    // Successful prompt injection (with user: None in response)
    login_with_prompts(
        &ctx,
        None,
        None,
        None,
        || Ok("prompted_user".to_string()),
        || Ok("prompted_password".to_string()),
    )
    .await
    .unwrap();

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn logout_handles_unauthenticated_jwt_revoked_and_api_key_sessions() {
    init_test_output();

    let temp_dir = tempdir().unwrap();

    // 1. Unauthenticated (JSON + human)
    let unauth_path = temp_dir.path().join("unauth.json");
    let unauth_json = test_context("http://127.0.0.1:3001".to_string(), unauth_path.clone());
    logout(&unauth_json).await.unwrap();
    let unauth_human = human_context("http://127.0.0.1:3001".to_string(), unauth_path);
    logout(&unauth_human).await.unwrap();

    // 2. JWT authenticated -> calls POST /api/auth/cli/logout with refreshToken and clears token
    let jwt_server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/auth/cli/logout"))
        .and(header("authorization", "Bearer stub-access-token"))
        .and(body_json(json!({ "refreshToken": "stub-refresh-token" })))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(serde_json::Value::Null)),
        )
        .expect(1)
        .mount(&jwt_server)
        .await;

    let jwt_path = temp_dir.path().join("jwt.json");
    save_authenticated_config(
        jwt_path.as_path(),
        &jwt_server.uri(),
        AuthKind::Jwt,
        "stub-access-token",
    );
    let jwt_ctx = test_context(jwt_server.uri(), jwt_path.clone());
    logout(&jwt_ctx).await.unwrap();
    let after_jwt = Config::load_with_path(Some(jwt_path.as_path())).unwrap();
    assert!(!after_jwt.is_authenticated());
    cleanup_config(jwt_path.as_path());

    // 2b. Fallback when /api/auth/cli/logout returns 404 -> fetches CSRF token and sends
    //     X-CSRF-Token + Cookie (aelion_csrf_token + aelion_refresh_token) to /api/auth/logout
    let csrf_server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/auth/cli/logout"))
        .respond_with(ResponseTemplate::new(404).set_body_json(json!({
            "success": false,
            "error": { "code": "NOT_FOUND", "message": "Route not found" }
        })))
        .expect(1)
        .mount(&csrf_server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/auth/csrf-token"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "csrfToken": "nonce123.sig456"
            }))),
        )
        .expect(1)
        .mount(&csrf_server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/auth/logout"))
        .and(header("authorization", "Bearer csrf-access-token"))
        .and(header("x-csrf-token", "nonce123.sig456"))
        .and(header(
            "cookie",
            "aelion_csrf_token=nonce123.sig456; aelion_refresh_token=stub-refresh-token",
        ))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(serde_json::Value::Null)),
        )
        .expect(1)
        .mount(&csrf_server)
        .await;

    let csrf_path = temp_dir.path().join("csrf.json");
    save_authenticated_config(
        csrf_path.as_path(),
        &csrf_server.uri(),
        AuthKind::Jwt,
        "csrf-access-token",
    );
    let csrf_ctx = human_context(csrf_server.uri(), csrf_path.clone());
    logout(&csrf_ctx).await.unwrap();
    let after_csrf = Config::load_with_path(Some(csrf_path.as_path())).unwrap();
    assert!(!after_csrf.is_authenticated());
    cleanup_config(csrf_path.as_path());

    // 3. Expired/revoked JWT session (401 from /api/auth/cli/logout) STILL clears local config cleanly
    let revoked_server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/auth/cli/logout"))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({
            "success": false,
            "error": { "code": "UNAUTHORIZED", "message": "Session revoked" }
        })))
        .expect(1)
        .mount(&revoked_server)
        .await;

    let rev_path = temp_dir.path().join("revoked.json");
    save_authenticated_config(
        rev_path.as_path(),
        &revoked_server.uri(),
        AuthKind::Jwt,
        "revoked-token",
    );
    let rev_ctx = human_context(revoked_server.uri(), rev_path.clone());
    logout(&rev_ctx).await.unwrap();
    let after_rev = Config::load_with_path(Some(rev_path.as_path())).unwrap();
    assert!(!after_rev.is_authenticated());
    cleanup_config(rev_path.as_path());

    // 3b. JSON mode warning when remote revocation returns 403 -> still clears local creds
    let forbidden_server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/auth/cli/logout"))
        .respond_with(ResponseTemplate::new(403).set_body_json(json!({
            "success": false,
            "error": { "code": "FORBIDDEN", "message": "CSRF rejected" }
        })))
        .expect(1)
        .mount(&forbidden_server)
        .await;
    let forb_path = temp_dir.path().join("forb.json");
    save_authenticated_config(
        forb_path.as_path(),
        &forbidden_server.uri(),
        AuthKind::Jwt,
        "forb-token",
    );
    let forb_ctx = test_context(forbidden_server.uri(), forb_path.clone());
    logout(&forb_ctx).await.unwrap();
    assert!(!Config::load_with_path(Some(forb_path.as_path()))
        .unwrap()
        .is_authenticated());
    cleanup_config(forb_path.as_path());

    // 3c. 405 on /api/auth/cli/logout falls back to /api/auth/csrf-token; invalid csrfToken warns & clears locally
    let bad_csrf_server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/auth/cli/logout"))
        .respond_with(ResponseTemplate::new(405).set_body_string("Method Not Allowed"))
        .expect(1)
        .mount(&bad_csrf_server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/auth/csrf-token"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "csrfToken": "   "
            }))),
        )
        .expect(1)
        .mount(&bad_csrf_server)
        .await;
    let bad_csrf_path = temp_dir.path().join("bad-csrf.json");
    save_authenticated_config(
        bad_csrf_path.as_path(),
        &bad_csrf_server.uri(),
        AuthKind::Jwt,
        "bad-csrf-token",
    );
    let bad_csrf_ctx = human_context(bad_csrf_server.uri(), bad_csrf_path.clone());
    logout(&bad_csrf_ctx).await.unwrap();
    assert!(!Config::load_with_path(Some(bad_csrf_path.as_path()))
        .unwrap()
        .is_authenticated());
    cleanup_config(bad_csrf_path.as_path());

    // 4. API key auth -> does NOT call /api/auth/cli/logout or /api/auth/logout, clears local token
    let api_server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/auth/cli/logout"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&api_server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/auth/logout"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&api_server)
        .await;

    let api_path = temp_dir.path().join("api.json");
    save_authenticated_config(
        api_path.as_path(),
        &api_server.uri(),
        AuthKind::ApiKey,
        "aelion_test_key",
    );
    let api_ctx = human_context(api_server.uri(), api_path.clone());
    logout(&api_ctx).await.unwrap();
    let after_api = Config::load_with_path(Some(api_path.as_path())).unwrap();
    assert!(!after_api.is_authenticated());
    cleanup_config(api_path.as_path());
}

#[tokio::test]
async fn whoami_uses_saved_bearer_token_against_stub_server() {
    init_test_output();

    if let Some(base_url) = live_backend_url() {
        let jwt = live_backend_jwt_token().expect("AELION_CLI_TEST_JWT is required when AELION_CLI_TEST_BACKEND_URL is set for authenticated command tests");

        let temp_dir = tempdir().unwrap();
        let config_path = temp_dir.path().join("config.json");
        save_authenticated_config(config_path.as_path(), &base_url, AuthKind::Jwt, &jwt);

        let context = test_context(base_url.clone(), config_path.clone());
        whoami(&context).await.unwrap();

        cleanup_config(config_path.as_path());
        return;
    }

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/auth/me"))
        .and(header("authorization", "Bearer stub-access-token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(cli_user_fixture()))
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

    let context = test_context(server.uri(), config_path.clone());
    whoami(&context).await.unwrap();

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn whoami_covers_human_output_profile_api_key_and_redacted_errors() {
    init_test_output();

    let server = MockServer::start().await;
    let mut user_no_details = cli_user_fixture();
    user_no_details["email"] = json!(null);
    user_no_details["roleDetails"] = json!(null);

    Mock::given(method("GET"))
        .and(path("/api/auth/me"))
        .and(header("x-api-key", "aelion_profile_key"))
        .respond_with(ResponseTemplate::new(200).set_body_json(user_no_details))
        .expect(2)
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/auth/me"))
        .and(header("authorization", "Bearer expired-secret-token"))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({
            "success": false,
            "error": {
                "code": "UNAUTHORIZED",
                "message": "Token expired-secret-token is invalid"
            }
        })))
        .expect(1)
        .mount(&server)
        .await;

    let temp_dir = tempdir().unwrap();

    // Unauthenticated
    let unauth_ctx = test_context(server.uri(), temp_dir.path().join("none.json"));
    assert!(matches!(
        whoami(&unauth_ctx).await.unwrap_err(),
        CliError::Auth(_)
    ));

    // Named profile + API key in human output mode
    let profile_path = temp_dir.path().join("profile.json");
    let mut cfg = Config::default();
    cfg.upsert_profile("prod", &server.uri(), true).unwrap();
    cfg.set_auth_kind(AuthKind::ApiKey);
    cfg.token = Some("aelion_profile_key".to_string());
    cfg.save_with_path(Some(profile_path.as_path())).unwrap();

    let profile_ctx = CommandContext::new(GlobalArgs {
        profile: Some("prod".to_string()),
        config: Some(profile_path.clone()),
        json: false,
        quiet: false,
        no_color: true,
        ..Default::default()
    });
    whoami(&profile_ctx).await.unwrap();

    let quiet_profile_ctx = CommandContext::new(GlobalArgs {
        profile: Some("prod".to_string()),
        config: Some(profile_path.clone()),
        json: false,
        quiet: true,
        no_color: true,
        ..Default::default()
    });
    whoami(&quiet_profile_ctx).await.unwrap();
    cleanup_config(profile_path.as_path());

    // Expired JWT echoes token -> redacted in error
    let expired_path = temp_dir.path().join("expired.json");
    save_authenticated_config(
        expired_path.as_path(),
        &server.uri(),
        AuthKind::Jwt,
        "expired-secret-token",
    );
    let expired_ctx = human_context(server.uri(), expired_path.clone());
    let err = whoami(&expired_ctx).await.unwrap_err();
    assert!(matches!(err, CliError::Auth(_)));
    let msg = err.to_string();
    assert!(!msg.contains("expired-secret-token"), "token leaked: {msg}");
    assert!(msg.contains("[REDACTED]"));
    cleanup_config(expired_path.as_path());
}

#[tokio::test]
async fn auth_session_wrappers_delegate_to_sessions_endpoints() {
    init_test_output();

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/users/me/sessions"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(success_envelope(json!([session_fixture("sess_1")]))),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path("/api/users/me/sessions/sess_1"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(serde_json::Value::Null)),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path("/api/users/me/sessions"))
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

    let ctx = confirmed_test_context(server.uri(), config_path.clone());
    list_sessions(&ctx).await.unwrap();
    revoke_session(&ctx, "sess_1", true).await.unwrap();
    revoke_all_sessions(&ctx, true).await.unwrap();

    cleanup_config(config_path.as_path());
}

#[test]
fn redact_secret_sanitizes_all_cli_error_variants() {
    let secret = "tok_sensitive_123";
    let variants = [
        CliError::Api(format!("api {secret}")),
        CliError::Auth(format!("auth {secret}")),
        CliError::Forbidden(format!("forb {secret}")),
        CliError::NotFound(format!("nf {secret}")),
        CliError::Config(format!("cfg {secret}")),
        CliError::Network(format!("net {secret}")),
        CliError::Json(format!("json {secret}")),
        CliError::NotImplemented(format!("ni {secret}")),
        CliError::Interrupted(format!("int {secret}")),
    ];

    for err in variants {
        let redacted = redact_secret(err, &[secret, ""]);
        let rendered = redacted.to_string();
        assert!(!rendered.contains(secret));
        assert!(rendered.contains("[REDACTED]"));
    }
}
