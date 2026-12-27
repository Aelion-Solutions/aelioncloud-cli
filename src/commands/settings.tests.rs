use super::{format_setting_display, get, list, parse_setting_value, redact_setting_value, set};
use crate::cli::{CommandContext, GlobalArgs};
use crate::commands::test_support::{
    cleanup_config, dry_run_test_context, init_test_output, save_authenticated_config,
    success_envelope, test_context,
};
use crate::config::AuthKind;
use crate::error::CliError;
use serde_json::{json, Value};
use std::path::PathBuf;
use tempfile::tempdir;
use wiremock::matchers::{body_json, header, method, path};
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

#[test]
fn format_setting_display_redacts_secrets_but_keeps_numeric_durations() {
    assert!(format_setting_display("mail.password", &json!("s3cr3t")).contains("********"));
    assert!(format_setting_display("auth.webhookSecret", &json!("whsec")).contains("********"));
    assert!(format_setting_display("oauth.clientToken", &json!("tok")).contains("********"));
    assert!(format_setting_display("integrations.apiKey", &json!("k")).contains("********"));
    assert!(format_setting_display("integrations.api_key", &json!("k")).contains("********"));
    assert!(format_setting_display("tls.passphrase", &json!("p")).contains("********"));
    assert!(format_setting_display("crypto.privateKey", &json!("pem")).contains("********"));
    assert!(format_setting_display("crypto.private_key", &json!("pem")).contains("********"));
    assert!(format_setting_display("release.signingKey", &json!("sk")).contains("********"));
    assert!(format_setting_display("release.signing_key", &json!("sk")).contains("********"));

    // Empty secret string is not masked as ********
    assert_eq!(format_setting_display("mail.password", &json!("")), "");
    assert_eq!(
        redact_setting_value("mail.password", &json!("s3cr3t")),
        json!("********")
    );
    assert_eq!(redact_setting_value("mail.password", &json!("")), json!(""));
    assert_eq!(
        redact_setting_value("branding.siteName", &json!("Aelion")),
        json!("Aelion")
    );
    assert_eq!(
        redact_setting_value(
            "alerts.webhookUrl",
            &json!("https://discord.com/api/webhooks/1/secret_token")
        ),
        json!("********")
    );
    let nested = redact_setting_value(
        "integrations.config",
        &json!({
            "endpoint": "https://discord.com/api/webhooks/1/secret_token",
            "apiSecret": "top-secret-val",
            "enabled": true
        }),
    );
    assert_eq!(nested["apiSecret"], json!("********"));
    assert!(!nested["endpoint"]
        .as_str()
        .unwrap()
        .contains("secret_token"));
    assert_eq!(nested["enabled"], json!(true));

    let mut map = std::collections::BTreeMap::new();
    map.insert("mail.password".to_string(), json!("smtp-secret"));
    map.insert("branding.siteName".to_string(), json!("Aelion"));
    let redacted_map = super::redact_settings_map(&map);
    assert_eq!(redacted_map["mail.password"], json!("********"));
    assert_eq!(redacted_map["branding.siteName"], json!("Aelion"));

    assert_eq!(
        format_setting_display("node.registrationTokenExpiry", &json!(3600)),
        "3600"
    );
    assert_eq!(
        format_setting_display("security.refreshTokenDays", &json!(7)),
        "7"
    );
    assert!(format_setting_display("opt.nullable", &Value::Null).contains("null"));
    assert_eq!(
        format_setting_display("features.beta", &json!(true)),
        "true"
    );
    assert_eq!(
        format_setting_display("list.items", &json!(["a", "b"])),
        "[\"a\",\"b\"]"
    );
}

#[test]
fn parse_setting_value_handles_bool_number_json_and_strings() {
    assert_eq!(parse_setting_value("true", false), json!(true));
    assert_eq!(parse_setting_value("false", false), json!(false));
    assert_eq!(parse_setting_value("null", false), Value::Null);
    assert_eq!(parse_setting_value("2048", false), json!(2048));
    assert_eq!(parse_setting_value("-42", false), json!(-42));
    assert_eq!(parse_setting_value("1.5", false), json!(1.5));
    assert_eq!(parse_setting_value("NaN", false), json!("NaN"));
    assert_eq!(parse_setting_value("inf", false), json!("inf"));
    assert_eq!(
        parse_setting_value("[\"a\",\"b\"]", false),
        json!(["a", "b"])
    );
    assert_eq!(
        parse_setting_value("{\"enabled\":true}", false),
        json!({"enabled": true})
    );
    assert_eq!(parse_setting_value("{broken}", false), json!("{broken}"));
    assert_eq!(parse_setting_value("hello", false), json!("hello"));
    assert_eq!(parse_setting_value("true", true), json!("true"));
    assert_eq!(parse_setting_value("2048", true), json!("2048"));
}

#[tokio::test]
async fn settings_list_get_and_set_work() {
    init_test_output();

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/settings"))
        .and(header("authorization", "Bearer stub-access-token"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "branding.siteName": "Aelion Cloud",
                "features.maintenanceMode": false,
                "servers.defaultMemory": 2048,
                "mail.password": "top-secret-mail-pass"
            }))),
        )
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/settings/category/features"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "maintenanceMode": false
            }))),
        )
        .mount(&server)
        .await;

    Mock::given(method("PUT"))
        .and(path("/api/settings/features.maintenanceMode"))
        .and(body_json(json!({ "value": true })))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(serde_json::Value::Null)),
        )
        .mount(&server)
        .await;

    Mock::given(method("PUT"))
        .and(path("/api/settings/mail.password"))
        .and(body_json(json!({ "value": "new-smtp-secret" })))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(serde_json::Value::Null)),
        )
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

    let dry_ctx = dry_run_test_context(server.uri(), config_path.clone());
    set(&dry_ctx, "features.maintenanceMode", "true", false)
        .await
        .unwrap();
    set(&dry_ctx, "mail.password", "new-smtp-secret", true)
        .await
        .unwrap();

    let ctx = test_context(server.uri(), config_path.clone());
    list(&ctx, None).await.unwrap();
    list(&ctx, Some("features".to_string())).await.unwrap();
    get(&ctx, "servers.defaultMemory").await.unwrap();
    assert!(get(&ctx, "missing.key").await.is_err());
    set(&ctx, "features.maintenanceMode", "true", false)
        .await
        .unwrap();
    set(&ctx, "mail.password", "new-smtp-secret", true)
        .await
        .unwrap();

    // Table mode parity for list, category list, get, and set
    let tbl_ctx = table_context(server.uri(), config_path.clone());
    list(&tbl_ctx, None).await.unwrap();
    list(&tbl_ctx, Some("features".to_string())).await.unwrap();
    get(&tbl_ctx, "mail.password").await.unwrap();
    set(&tbl_ctx, "features.maintenanceMode", "true", false)
        .await
        .unwrap();

    // Empty settings response in table mode
    let empty_server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/settings/category/empty"))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_envelope(json!({}))))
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
        &table_context(empty_server.uri(), config_path.clone()),
        Some("empty".to_string()),
    )
    .await
    .unwrap();
    list(
        &test_context(empty_server.uri(), config_path.clone()),
        Some("empty".to_string()),
    )
    .await
    .unwrap();

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn settings_rejects_path_traversal_and_handles_http_errors() {
    init_test_output();
    let server = MockServer::start().await;
    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");

    // Unauthenticated requests fail with Auth
    let unauth_ctx = test_context(server.uri(), config_path.clone());
    assert!(matches!(
        list(&unauth_ctx, None).await,
        Err(CliError::Auth(_))
    ));
    assert!(matches!(
        get(&unauth_ctx, "branding.siteName").await,
        Err(CliError::Auth(_))
    ));
    assert!(matches!(
        set(&unauth_ctx, "branding.siteName", "Test", true).await,
        Err(CliError::Auth(_))
    ));

    let secret_token = "settings-secret-jwt-token";
    save_authenticated_config(
        config_path.as_path(),
        &server.uri(),
        AuthKind::Jwt,
        secret_token,
    );
    let ctx = test_context(server.uri(), config_path.clone());

    // Traversal and invalid segments rejected before any network call
    for bad in [
        "",
        "   ",
        ".",
        "..",
        "../users",
        "a/b",
        "a\\b",
        "features..mode",
        "key\0x",
        "key\nx",
    ] {
        assert!(matches!(
            list(&ctx, Some(bad.to_string())).await,
            Err(CliError::Config(_))
        ));
        assert!(matches!(get(&ctx, bad).await, Err(CliError::Config(_))));
        assert!(matches!(
            set(&ctx, bad, "val", true).await,
            Err(CliError::Config(_))
        ));
    }

    for (status_code, msg, expect_auth) in [
        (401u16, "Token expired", true),
        (403, "Permission denied for settings.write", false),
        (404, "Category not found", false),
        (409, "Setting conflict", false),
        (500, "Server error", false),
    ] {
        let err_server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/settings"))
            .respond_with(ResponseTemplate::new(status_code).set_body_json(json!({
                "success": false,
                "error": { "code": "ERR", "message": msg }
            })))
            .mount(&err_server)
            .await;
        Mock::given(method("PUT"))
            .and(path("/api/settings/features.maintenanceMode"))
            .respond_with(ResponseTemplate::new(status_code).set_body_json(json!({
                "success": false,
                "error": { "code": "ERR", "message": msg }
            })))
            .mount(&err_server)
            .await;

        save_authenticated_config(
            config_path.as_path(),
            &err_server.uri(),
            AuthKind::Jwt,
            secret_token,
        );
        let err_ctx = test_context(err_server.uri(), config_path.clone());
        for err in [
            list(&err_ctx, None).await.unwrap_err(),
            get(&err_ctx, "features.maintenanceMode").await.unwrap_err(),
            set(&err_ctx, "features.maintenanceMode", "true", false)
                .await
                .unwrap_err(),
        ] {
            if expect_auth {
                assert!(matches!(err, CliError::Auth(_)));
            } else if status_code == 403 {
                assert!(matches!(err, CliError::Forbidden(_)));
            } else if status_code == 404 {
                assert!(matches!(err, CliError::NotFound(_)));
            } else {
                assert!(matches!(err, CliError::Api(_)));
            }
            assert!(err.to_string().contains(msg));
            assert!(!err.to_string().contains(secret_token));
        }
    }

    cleanup_config(config_path.as_path());
}
