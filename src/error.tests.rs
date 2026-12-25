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
    assert_eq!(warn.exit_code(), ExitCode::FAILURE);
}
