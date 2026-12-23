use super::{format_setting_display, get, list, parse_setting_value, set};
use crate::commands::test_support::{
    cleanup_config, dry_run_test_context, init_test_output, save_authenticated_config,
    success_envelope, test_context,
};
use crate::config::AuthKind;
use serde_json::json;
use tempfile::tempdir;
use wiremock::matchers::{body_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[test]
fn format_setting_display_redacts_secrets_but_keeps_numeric_durations() {
    assert!(format_setting_display("mail.password", &json!("s3cr3t")).contains("********"));
    assert_eq!(
        format_setting_display("node.registrationTokenExpiry", &json!(3600)),
        "3600"
    );
    assert_eq!(
        format_setting_display("security.refreshTokenDays", &json!(7)),
        "7"
    );
}

#[test]
fn parse_setting_value_handles_bool_number_json_and_strings() {
    assert_eq!(parse_setting_value("true", false), json!(true));
    assert_eq!(parse_setting_value("false", false), json!(false));
    assert_eq!(parse_setting_value("2048", false), json!(2048));
    assert_eq!(parse_setting_value("1.5", false), json!(1.5));
    assert_eq!(
        parse_setting_value("[\"a\",\"b\"]", false),
        json!(["a", "b"])
    );
    assert_eq!(parse_setting_value("hello", false), json!("hello"));
    assert_eq!(parse_setting_value("true", true), json!("true"));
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
                "servers.defaultMemory": 2048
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

    let ctx = test_context(server.uri(), config_path.clone());
    list(&ctx, None).await.unwrap();
    list(&ctx, Some("features".to_string())).await.unwrap();
    get(&ctx, "servers.defaultMemory").await.unwrap();
    assert!(get(&ctx, "missing.key").await.is_err());
    set(&ctx, "features.maintenanceMode", "true", false)
        .await
        .unwrap();

    cleanup_config(config_path.as_path());
}
