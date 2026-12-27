use super::{redact_secrets, CliError};
use std::process::ExitCode;
use std::time::Duration;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[test]
fn reqwest_connect_error_maps_to_network() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let error = runtime.block_on(async {
        let client = reqwest::Client::new();
        client.get("http://127.0.0.1:9").send().await.unwrap_err()
    });

    let mapped = CliError::from(error);
    assert!(matches!(mapped, CliError::Network(_)));
    assert!(mapped.to_string().contains("Unable to connect"));
    assert!(mapped.to_string().contains("aecli doctor"));
    assert_eq!(mapped.exit_code(), ExitCode::from(5));
}

#[tokio::test]
async fn reqwest_timeout_error_maps_to_timeout_network_message() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/slow"))
        .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_millis(250)))
        .mount(&server)
        .await;

    let client = reqwest::Client::builder()
        .timeout(Duration::from_millis(50))
        .build()
        .unwrap();
    let err = client
        .get(format!("{}/slow", server.uri()))
        .send()
        .await
        .unwrap_err();
    let mapped = CliError::from(err);
    assert!(matches!(mapped, CliError::Network(_)));
    assert!(mapped.to_string().contains("timed out"));
}

#[tokio::test]
async fn reqwest_status_errors_map_401_to_auth_and_others_to_api() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/unauth"))
        .respond_with(ResponseTemplate::new(401))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/forbidden"))
        .respond_with(ResponseTemplate::new(403))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/missing"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/boom"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&server)
        .await;

    let client = reqwest::Client::new();
    let err_401 = client
        .get(format!("{}/unauth", server.uri()))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap_err();
    let mapped_401 = CliError::from(err_401);
    assert!(matches!(mapped_401, CliError::Auth(_)));
    assert!(mapped_401.to_string().contains("aecli login"));
    assert_eq!(mapped_401.exit_code(), ExitCode::from(3));

    let err_403 = client
        .get(format!("{}/forbidden", server.uri()))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap_err();
    let mapped_403 = CliError::from(err_403);
    assert!(matches!(mapped_403, CliError::Forbidden(_)));
    assert_eq!(mapped_403.exit_code(), ExitCode::from(3));

    let err_404 = client
        .get(format!("{}/missing", server.uri()))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap_err();
    let mapped_404 = CliError::from(err_404);
    assert!(matches!(mapped_404, CliError::NotFound(_)));
    assert_eq!(mapped_404.exit_code(), ExitCode::from(4));

    let err_503 = client
        .get(format!("{}/boom", server.uri()))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap_err();
    let mapped_503 = CliError::from(err_503);
    assert!(matches!(mapped_503, CliError::Api(_)));
    assert!(mapped_503.to_string().contains("503"));
    assert_eq!(mapped_503.exit_code(), ExitCode::from(1));
}

#[tokio::test]
async fn reqwest_redirect_error_maps_to_network_with_redaction() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/loop"))
        .respond_with(
            ResponseTemplate::new(302).insert_header("Location", "/loop?token=secret-redirect-tok"),
        )
        .mount(&server)
        .await;

    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::limited(2))
        .build()
        .unwrap();
    let err = client
        .get(format!("{}/loop?token=secret-redirect-tok", server.uri()))
        .send()
        .await
        .unwrap_err();
    let mapped = CliError::from(err);
    assert!(matches!(mapped, CliError::Network(_)));
    let rendered = mapped.to_string();
    assert!(rendered.contains("redirect"));
    assert!(!rendered.contains("secret-redirect-tok"));
}

#[test]
fn serde_json_error_maps_to_json_variant() {
    let error = serde_json::from_str::<serde_json::Value>("{").unwrap_err();
    let mapped = CliError::from(error);

    assert!(matches!(mapped, CliError::Json(_)));
    assert_eq!(mapped.exit_code(), ExitCode::FAILURE);
}

#[test]
fn io_error_maps_to_config_variant() {
    let error = std::io::Error::new(std::io::ErrorKind::NotFound, "missing file");
    let mapped = CliError::from(error);

    assert!(matches!(mapped, CliError::Config(_)));
    assert!(mapped.to_string().contains("missing file"));
}

#[test]
fn redact_secrets_scrubs_bearer_basic_headers_urls_queries_and_jwts() {
    let sample_jwt = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiJ1c2VyXzEifQ.signature_segment_12345";
    let raw = format!(
        "Failed with Bearer my-secret-token, basic dXNlcjpwYXNz, url https://alice:hunter2@panel.example.com/api?token=tok123&page=2&api_key=k456#frag and jwt {}",
        sample_jwt
    );
    let cleaned = redact_secrets(&raw);

    assert!(!cleaned.contains("my-secret-token"));
    assert!(!cleaned.contains("dXNlcjpwYXNz"));
    assert!(!cleaned.contains("alice:hunter2"));
    assert!(!cleaned.contains("tok123"));
    assert!(!cleaned.contains("k456"));
    assert!(!cleaned.contains(sample_jwt));
    assert!(cleaned.contains("page=2"));
    assert!(cleaned.contains("panel.example.com"));
    assert!(cleaned.contains("[REDACTED]"));

    let headers =
        "Authorization: Bearer abc123\nX-API-Key: secret-key-val\nCookie: sid=xyz\nSafe: ok";
    let cleaned_headers = redact_secrets(headers);
    assert!(!cleaned_headers.contains("abc123"));
    assert!(!cleaned_headers.contains("secret-key-val"));
    assert!(!cleaned_headers.contains("sid=xyz"));
    assert!(cleaned_headers.contains("Safe: ok"));

    let webhooks = "Discord https://discord.com/api/webhooks/123456/secret_tok_xyz and Slack https://hooks.slack.com/services/T111/B222/secret_slack_tok failed";
    let cleaned_webhooks = redact_secrets(webhooks);
    assert!(!cleaned_webhooks.contains("secret_tok_xyz"));
    assert!(!cleaned_webhooks.contains("secret_slack_tok"));
    assert!(cleaned_webhooks.contains("/api/webhooks/[REDACTED]"));
    assert!(cleaned_webhooks.contains("hooks.slack.com/services/[REDACTED]"));

    let masked = super::redact_webhook_url(
        "https://discord.com/api/webhooks/987654/my_secret_token?wait=true",
    );
    assert!(!masked.contains("my_secret_token"));
    assert_eq!(masked, "https://discord.com/[REDACTED]");
}

#[test]
fn cli_error_display_never_echoes_bearer_or_api_key_headers() {
    let err = CliError::Api(
        "upstream echoed Authorization: Bearer tok_secret_999 and ?api_key=secret_key_123"
            .to_string(),
    );
    let rendered = err.to_string();
    assert!(!rendered.contains("tok_secret_999"));
    assert!(!rendered.contains("secret_key_123"));
    assert!(rendered.contains("[REDACTED]"));

    let warn = CliError::NotImplemented("demo".to_string());
    assert!(warn.to_string().contains("demo"));
    assert_eq!(warn.exit_code(), ExitCode::from(1));
}

#[test]
fn semantic_exit_codes_and_json_error_envelopes_are_consistent_and_redacted() {
    let cases = [
        (
            CliError::Api("server failed".to_string()),
            1u8,
            "api",
            false,
        ),
        (CliError::Json("parse error".to_string()), 1, "json", false),
        (
            CliError::NotImplemented("scaffold".to_string()),
            1,
            "not_implemented",
            false,
        ),
        (
            CliError::Config("invalid flag".to_string()),
            2,
            "config",
            false,
        ),
        (
            CliError::Auth("Bearer secret_tok_1 rejected".to_string()),
            3,
            "auth",
            true,
        ),
        (
            CliError::Forbidden("missing perm".to_string()),
            3,
            "forbidden",
            true,
        ),
        (
            CliError::NotFound("server not found".to_string()),
            4,
            "not_found",
            false,
        ),
        (
            CliError::Network("connection refused".to_string()),
            5,
            "network",
            true,
        ),
        (
            CliError::Interrupted("Operation interrupted by user (Ctrl+C)".to_string()),
            130,
            "interrupted",
            false,
        ),
    ];

    for (err, expected_code, expected_kind, expect_hint) in cases {
        assert_eq!(err.exit_code_u8(), expected_code);
        assert_eq!(err.exit_code(), ExitCode::from(expected_code));
        assert_eq!(err.kind(), expected_kind);

        let payload = err.to_json_value();
        assert_eq!(payload["success"], false);
        assert_eq!(payload["error"]["kind"], expected_kind);
        assert_eq!(payload["error"]["code"], expected_code);
        let msg = payload["error"]["message"].as_str().unwrap();
        assert!(!msg.contains("secret_tok_1"));
        assert!(!msg.contains('\x1b'));
        assert_eq!(payload["error"].get("hint").is_some(), expect_hint);
    }
}
