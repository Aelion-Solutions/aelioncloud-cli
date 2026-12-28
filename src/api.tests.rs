use super::{
    checked_download_size, compute_retry_delay, encode_connect_frame, is_retryable_method,
    is_retryable_status, parse_retry_after, validate_redirect_target, ApiClient, ConnectFrame,
    ConnectFrameDecoder, RetryPolicy, CONNECT_FLAG_COMPRESSED, CONNECT_FLAG_END_STREAM,
    DEFAULT_MAX_DOWNLOAD_BYTES, MAX_CONNECT_FRAME_BYTES, MAX_ERROR_SNIPPET_LEN, MAX_REDIRECTS,
};
use crate::config::{AuthKind, Config};
use crate::error::CliError;
use crate::types::PaginationMeta;
use flate2::write::GzEncoder;
use flate2::Compression;
use reqwest::multipart::Form;
use reqwest::{Method, StatusCode, Url};
use serde::Deserialize;
use serde_json::json;
use std::io::Write;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tempfile::tempdir;
use wiremock::matchers::{header, method, path, query_param};
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

#[derive(Debug, Deserialize, PartialEq)]
struct Example {
    value: String,
}

fn config_for(host: &str, auth_kind: AuthKind, token: Option<&str>) -> Config {
    Config {
        host: host.to_string(),
        auth_kind,
        token: token.map(str::to_string),
        ..Default::default()
    }
}

#[test]
fn decode_value_unwraps_success_envelope() {
    let parsed = ApiClient::decode_value::<Example>(
        StatusCode::OK,
        json!({
            "success": true,
            "data": { "value": "ok" }
        }),
        "",
    )
    .unwrap();

    assert_eq!(
        parsed,
        Example {
            value: "ok".to_string()
        }
    );
}

#[test]
fn decode_value_accepts_raw_payloads() {
    let parsed =
        ApiClient::decode_value::<Example>(StatusCode::OK, json!({ "value": "ok" }), "").unwrap();

    assert_eq!(
        parsed,
        Example {
            value: "ok".to_string()
        }
    );
}

#[test]
fn decode_value_surfaces_error_envelope() {
    let error = ApiClient::decode_value::<Example>(
        StatusCode::BAD_REQUEST,
        json!({
            "success": false,
            "error": {
                "code": "BAD_REQUEST",
                "message": "Nope"
            }
        }),
        "",
    )
    .unwrap_err();

    assert!(error.to_string().contains("Nope"));
}

#[test]
fn parse_error_value_marks_forbidden_permission_errors() {
    let error = ApiClient::parse_error_value(
        StatusCode::FORBIDDEN,
        &json!({
            "success": false,
            "error": {
                "code": "FORBIDDEN",
                "message": "Access denied for this permission"
            }
        }),
        "",
    );

    assert!(matches!(error, CliError::Forbidden(_)));
    assert!(error.to_string().contains("Permission denied"));
}

#[test]
fn parse_error_value_distinguishes_non_permission_forbidden() {
    let error = ApiClient::parse_error_value(
        StatusCode::FORBIDDEN,
        &json!({
            "success": false,
            "error": {
                "code": "FORBIDDEN",
                "message": "Credential login requires HTTPS"
            }
        }),
        "",
    );

    assert!(matches!(error, CliError::Forbidden(_)));
    assert!(error.to_string().contains("Request forbidden"));
}

#[test]
fn parse_error_value_appends_login_hint_on_401_and_classifies_404() {
    let unauth = ApiClient::parse_error_value(
        StatusCode::UNAUTHORIZED,
        &json!({
            "success": false,
            "error": {
                "code": "UNAUTHORIZED",
                "message": "Token expired"
            }
        }),
        "",
    );
    assert!(matches!(unauth, CliError::Auth(_)));
    assert!(unauth.to_string().contains("Token expired"));
    assert!(unauth.to_string().contains("aecli login"));

    let not_found = ApiClient::parse_error_value(
        StatusCode::NOT_FOUND,
        &json!({
            "success": false,
            "error": {
                "code": "NOT_FOUND",
                "message": "Server not found"
            }
        }),
        "",
    );
    assert!(matches!(not_found, CliError::NotFound(_)));
    assert_eq!(not_found.exit_code_u8(), 4);
}

#[test]
fn decode_value_reports_decode_failures_from_envelope_data() {
    let error = ApiClient::decode_value::<Example>(
        StatusCode::OK,
        json!({
            "success": true,
            "data": { "unexpected": true }
        }),
        "",
    )
    .unwrap_err();

    assert!(error
        .to_string()
        .contains("Failed to decode API response data"));
}

#[test]
fn build_query_path_encodes_query_values_and_rejects_bad_paths() {
    let path = ApiClient::build_query_path(
        "/api/servers/srv_1/files",
        &[("path", "plugins/my config.yml".to_string())],
    )
    .unwrap();

    assert_eq!(
        path,
        "/api/servers/srv_1/files?path=plugins%2Fmy+config.yml"
    );

    assert!(ApiClient::build_query_path("relative/path", &[]).is_err());
    assert!(ApiClient::build_query_path("//evil.example.com/api", &[]).is_err());
    assert!(ApiClient::build_query_path("/api/bad\r\nheader", &[]).is_err());
}

#[test]
fn encode_path_segments_preserves_slashes_and_encodes_specials_and_dots() {
    assert_eq!(
        ApiClient::encode_path_segments("plugins/My Plugin/config.yml"),
        "plugins/My%20Plugin/config.yml"
    );
    assert_eq!(
        ApiClient::encode_path_segments("/a/../b/./c#1?x=2%20"),
        "a/%2E%2E/b/%2E/c%231%3Fx%3D2%2520"
    );
}

#[test]
fn encode_path_segment_enforces_rfc3986_and_blocks_traversal_and_controls() {
    // Unreserved RFC 3986 characters remain untouched, including single dots in setting keys
    assert_eq!(ApiClient::encode_path_segment("srv_1").unwrap(), "srv_1");
    assert_eq!(
        ApiClient::encode_path_segment("features.maintenanceMode").unwrap(),
        "features.maintenanceMode"
    );
    assert_eq!(
        ApiClient::encode_path_segment("a-Z_0.9~").unwrap(),
        "a-Z_0.9~"
    );
    assert_eq!(
        ApiClient::encode_path_segment("  srv_1  ").unwrap(),
        "srv_1"
    );

    // Reserved, query, fragment, percent, space, and multi-byte UTF-8 are percent-encoded
    assert_eq!(
        ApiClient::encode_path_segment("id 1?a=1&b=2#frag%20+:@").unwrap(),
        "id%201%3Fa%3D1%26b%3D2%23frag%2520%2B%3A%40"
    );
    assert_eq!(ApiClient::encode_path_segment("café").unwrap(), "caf%C3%A9");

    // Empty, whitespace, separators, dot traversal, and control chars (ASCII + Unicode C1) are rejected
    for bad in [
        "",
        "   ",
        "\t",
        ".",
        " . ",
        "..",
        " .. ",
        "../admin",
        "..\\admin",
        "a/b",
        "a\\b",
        "a..b",
        "features..mode",
        "id\0null",
        "id\nnewline",
        "id\rcr",
        "id\n",
        "id\x1fctrl",
        "id\x7fdel",
        "id\u{0085}nel",
    ] {
        assert!(
            matches!(
                ApiClient::encode_path_segment(bad),
                Err(CliError::Config(_))
            ),
            "expected Config error for segment {bad:?}"
        );
    }
}

#[test]
fn validate_redirect_target_blocks_downgrades_cross_origin_and_loops() {
    let https_origin = Url::parse("https://panel.example.com/api/auth/me").unwrap();
    let https_same = Url::parse("https://PANEL.example.com:443/api/v2/auth/me").unwrap();
    let http_downgrade = Url::parse("http://panel.example.com/api/auth/me").unwrap();
    let https_other_host = Url::parse("https://evil.example.com/steal").unwrap();
    let https_other_port = Url::parse("https://panel.example.com:8443/api/auth/me").unwrap();

    assert!(validate_redirect_target(&https_origin, &https_same, 1).is_ok());

    let downgrade_err = validate_redirect_target(&https_origin, &http_downgrade, 1).unwrap_err();
    assert!(downgrade_err.contains("https to http"));

    let host_err = validate_redirect_target(&https_origin, &https_other_host, 1).unwrap_err();
    assert!(host_err.contains("cross-origin"));

    let port_err = validate_redirect_target(&https_origin, &https_other_port, 1).unwrap_err();
    assert!(port_err.contains("cross-origin"));

    let loop_err = validate_redirect_target(&https_origin, &https_same, MAX_REDIRECTS).unwrap_err();
    assert!(loop_err.contains("too many redirects"));

    // Scheme upgrade http -> https is also cross-origin
    let http_origin = Url::parse("http://127.0.0.1:3001/api/health").unwrap();
    let https_upgrade = Url::parse("https://127.0.0.1:3001/api/health").unwrap();
    let upgrade_err = validate_redirect_target(&http_origin, &https_upgrade, 1).unwrap_err();
    assert!(upgrade_err.contains("cross-origin"));
}

#[test]
fn api_client_debug_never_exposes_tokens_and_try_new_validates_host() {
    let client = ApiClient::try_new(config_for(
        "https://panel.example.com",
        AuthKind::ApiKey,
        Some("super-secret-api-key"),
    ))
    .unwrap();
    let dbg = format!("{:?}", client);
    assert!(!dbg.contains("super-secret-api-key"));
    assert!(dbg.contains("panel.example.com"));
    assert!(dbg.contains("authenticated: true"));

    let bad = ApiClient::try_new(config_for("http://203.0.113.10", AuthKind::Jwt, None));
    assert!(matches!(bad, Err(CliError::Config(_))));
}

#[tokio::test]
async fn api_client_rejects_url_smuggling_invalid_host_and_control_char_tokens() {
    let bad_scheme = ApiClient::new(config_for("ftp://localhost:3001", AuthKind::Jwt, None));
    assert!(matches!(
        bad_scheme.get::<Example>("/api/test").await,
        Err(CliError::Config(_))
    ));

    let local = ApiClient::new(config_for("http://localhost:3001", AuthKind::Jwt, None));
    assert!(matches!(
        local.get::<Example>("@evil.example.com/steal").await,
        Err(CliError::Config(_))
    ));
    assert!(matches!(
        local.get::<Example>("//evil.example.com/steal").await,
        Err(CliError::Config(_))
    ));

    let crlf_token = ApiClient::new(config_for(
        "http://localhost:3001",
        AuthKind::Jwt,
        Some("valid\r\nX-Injected: yes"),
    ));
    assert!(matches!(
        crlf_token.get::<Example>("/api/test").await,
        Err(CliError::Auth(_))
    ));
}

#[tokio::test]
async fn api_client_sends_bearer_api_key_and_session_cookie_auth_headers() {
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/api/jwt"))
        .and(header("authorization", "Bearer jwt-token-123"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "success": true, "data": { "value": "jwt-ok" } })),
        )
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/key"))
        .and(header("x-api-key", "api-key-456"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "success": true, "data": { "value": "key-ok" } })),
        )
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/cookie"))
        .and(header("cookie", "aelion_session=sess_789"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "value": "cookie-ok" })))
        .mount(&server)
        .await;

    let jwt_client = ApiClient::new(config_for(
        &server.uri(),
        AuthKind::Jwt,
        Some("jwt-token-123"),
    ));
    let res: Example = jwt_client.get("/api/jwt").await.unwrap();
    assert_eq!(res.value, "jwt-ok");

    let key_client = ApiClient::new(config_for(
        &server.uri(),
        AuthKind::ApiKey,
        Some("api-key-456"),
    ));
    let res: Example = key_client.get("/api/key").await.unwrap();
    assert_eq!(res.value, "key-ok");

    let cookie_client = ApiClient::new(config_for(&server.uri(), AuthKind::Jwt, Some("   ")));
    let res: Example = cookie_client
        .post_with_headers(
            "/api/cookie",
            &json!({ "ping": true }),
            &[("Cookie", "aelion_session=sess_789")],
        )
        .await
        .unwrap();
    assert_eq!(res.value, "cookie-ok");

    let bad_hdr = cookie_client
        .post_with_headers::<Example, _>(
            "/api/cookie",
            &json!({}),
            &[("X-Bad", "val\r\nInjected: 1")],
        )
        .await
        .unwrap_err();
    assert!(matches!(bad_hdr, CliError::Config(_)));
}

#[tokio::test]
async fn api_client_blocks_cross_origin_redirects_and_allows_same_origin() {
    let origin = MockServer::start().await;
    let third_party = MockServer::start().await;

    // Cross-origin redirect target must NEVER be hit.
    Mock::given(method("GET"))
        .and(path("/steal"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "value": "leaked" })))
        .expect(0)
        .mount(&third_party)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/redirect-out"))
        .respond_with(
            ResponseTemplate::new(302)
                .insert_header("Location", format!("{}/steal", third_party.uri())),
        )
        .mount(&origin)
        .await;

    // Same-origin redirect succeeds cleanly.
    Mock::given(method("GET"))
        .and(path("/api/redirect-local"))
        .respond_with(ResponseTemplate::new(302).insert_header("Location", "/api/final"))
        .mount(&origin)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/final"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "value": "same-origin" })))
        .mount(&origin)
        .await;

    // Redirect loop exceeding MAX_REDIRECTS is rejected.
    Mock::given(method("GET"))
        .and(path("/api/loop"))
        .respond_with(ResponseTemplate::new(302).insert_header("Location", "/api/loop"))
        .mount(&origin)
        .await;

    let jwt_client = ApiClient::new(config_for(
        &origin.uri(),
        AuthKind::Jwt,
        Some("super-secret-jwt"),
    ));
    let err = jwt_client
        .get::<Example>("/api/redirect-out")
        .await
        .unwrap_err();
    assert!(matches!(err, CliError::Network(_)));
    assert!(err.to_string().contains("redirect"));

    let key_client = ApiClient::new(config_for(
        &origin.uri(),
        AuthKind::ApiKey,
        Some("super-secret-api-key"),
    ));
    assert!(key_client
        .get::<Example>("/api/redirect-out")
        .await
        .is_err());

    let ok: Example = jwt_client.get("/api/redirect-local").await.unwrap();
    assert_eq!(ok.value, "same-origin");

    let loop_err = jwt_client.get::<Example>("/api/loop").await.unwrap_err();
    assert!(matches!(loop_err, CliError::Network(_)));
}

#[tokio::test]
async fn api_client_enforces_request_timeout() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/slow"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_delay(Duration::from_millis(250))
                .set_body_json(json!({ "value": "late" })),
        )
        .mount(&server)
        .await;

    let client = ApiClient::with_timeouts(
        config_for(&server.uri(), AuthKind::Jwt, None),
        Duration::from_secs(2),
        Duration::from_millis(50),
    );
    let err = client.get::<Example>("/api/slow").await.unwrap_err();
    assert!(matches!(err, CliError::Network(_)));
    assert!(err.to_string().contains("timed out"));
}

#[tokio::test]
async fn api_client_handles_non_json_and_empty_error_responses_robustly() {
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/api/401-empty"))
        .respond_with(ResponseTemplate::new(401))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/401-text"))
        .respond_with(ResponseTemplate::new(401).set_body_string("Invalid Bearer secret_tok_99"))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/403-empty"))
        .respond_with(ResponseTemplate::new(403))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/404-json"))
        .respond_with(
            ResponseTemplate::new(404).set_body_json(json!({ "message": "Server not found" })),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/429-text"))
        .respond_with(
            ResponseTemplate::new(429)
                .insert_header("Retry-After", "45")
                .set_body_string("Too many requests"),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/502-html"))
        .respond_with(
            ResponseTemplate::new(502)
                .set_body_string("<html><head><title>502 Bad Gateway</title></head><body><h1>502 Bad Gateway</h1></body></html>"),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/503-empty"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/200-empty"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/200-bad-json"))
        .respond_with(ResponseTemplate::new(200).set_body_string("not-json"))
        .mount(&server)
        .await;

    let client = ApiClient::new(config_for(&server.uri(), AuthKind::Jwt, Some("tok")));

    let e401 = client.get::<Example>("/api/401-empty").await.unwrap_err();
    assert!(matches!(e401, CliError::Auth(_)));
    assert!(e401.to_string().contains("aecli login"));

    let e401_txt = client.get::<Example>("/api/401-text").await.unwrap_err();
    assert!(matches!(e401_txt, CliError::Auth(_)));
    assert!(!e401_txt.to_string().contains("secret_tok_99"));
    assert!(e401_txt.to_string().contains("aecli login"));

    let e403 = client.get::<Example>("/api/403-empty").await.unwrap_err();
    assert!(matches!(e403, CliError::Forbidden(_)));
    assert!(e403.to_string().contains("403"));

    let e404 = client.get::<Example>("/api/404-json").await.unwrap_err();
    assert!(matches!(e404, CliError::NotFound(_)));
    assert!(e404.to_string().contains("Server not found"));

    let e429 = client.get::<Example>("/api/429-text").await.unwrap_err();
    assert!(e429.to_string().contains("429"));
    assert!(e429.to_string().contains("45s"));

    let e502 = client.get::<Example>("/api/502-html").await.unwrap_err();
    let e502_msg = e502.to_string();
    assert!(e502_msg.contains("502"));
    assert!(!e502_msg.contains("<html>"));

    let e503 = client.get::<Example>("/api/503-empty").await.unwrap_err();
    assert!(e503.to_string().contains("503"));

    let e200_empty = client.get::<Example>("/api/200-empty").await.unwrap_err();
    assert!(e200_empty.to_string().contains("empty response body"));

    let e200_bad = client
        .get::<Example>("/api/200-bad-json")
        .await
        .unwrap_err();
    assert!(e200_bad
        .to_string()
        .contains("Failed to parse API response JSON"));

    let long_body = "x".repeat(MAX_ERROR_SNIPPET_LEN + 100);
    let snippet = super::sanitize_error_body_snippet(&long_body);
    assert_eq!(snippet.chars().count(), MAX_ERROR_SNIPPET_LEN);
    assert!(snippet.ends_with("..."));
}

#[tokio::test]
async fn api_client_covers_crud_binary_multipart_raw_and_connect_rpc_methods() {
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/api/file"))
        .and(query_param("name", "a.bin"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(vec![1, 2, 3, 4]))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/file-missing"))
        .respond_with(ResponseTemplate::new(404).set_body_string("Not found"))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/create"))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({ "value": "created" })))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/raw-conflict"))
        .respond_with(ResponseTemplate::new(409).set_body_json(json!({ "conflict": true })))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/raw-502"))
        .respond_with(ResponseTemplate::new(502).set_body_string("<html>Bad Gateway</html>"))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/upload"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "success": true, "data": { "value": "uploaded" } })),
        )
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path("/api/update"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "value": "updated" })))
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path("/api/delete-empty"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path("/api/delete-env-ok"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "success": true })))
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path("/api/delete-env-fail"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "success": false,
            "error": { "code": "BAD", "message": "cannot delete" }
        })))
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path("/api/delete-503"))
        .respond_with(ResponseTemplate::new(503).set_body_string("down"))
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path("/api/delete-json"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "value": "deleted" })))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/rpc/ok"))
        .and(header("connect-protocol-version", "1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "value": "rpc-ok" })))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/rpc/unauth"))
        .respond_with(
            ResponseTemplate::new(401)
                .set_body_json(json!({ "code": "unauthenticated", "message": "expired" })),
        )
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/rpc/denied"))
        .respond_with(
            ResponseTemplate::new(403)
                .set_body_json(json!({ "code": "permission_denied", "message": "no access" })),
        )
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/rpc/502"))
        .respond_with(ResponseTemplate::new(502).set_body_string("<html>502</html>"))
        .mount(&server)
        .await;

    let client = ApiClient::new(config_for(&server.uri(), AuthKind::Jwt, Some("tok")));

    let dir = tempdir().unwrap();
    let dl_path = dir.path().join("a.bin");
    let written = client
        .download_to_path("/api/file?name=a.bin", &dl_path, DEFAULT_MAX_DOWNLOAD_BYTES)
        .await
        .unwrap();
    assert_eq!(written, 4);
    assert_eq!(std::fs::read(&dl_path).unwrap(), vec![1, 2, 3, 4]);
    let missing_path = dir.path().join("missing.bin");
    assert!(client
        .download_to_path(
            "/api/file-missing",
            &missing_path,
            DEFAULT_MAX_DOWNLOAD_BYTES
        )
        .await
        .is_err());
    assert!(!missing_path.exists());

    let created: Example = client
        .post("/api/create", &json!({ "x": 1 }))
        .await
        .unwrap();
    assert_eq!(created.value, "created");

    let (status, val) = client
        .post_raw("/api/raw-conflict", &json!({}))
        .await
        .unwrap();
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(val["conflict"], true);
    assert!(client.post_raw("/api/raw-502", &json!({})).await.is_err());

    let err_from_val = ApiClient::into_error_from_value(
        StatusCode::CONFLICT,
        &json!({ "error": "already exists" }),
    );
    assert!(err_from_val.to_string().contains("already exists"));

    let form = Form::new().text("field", "value");
    let uploaded: Example = client.post_multipart("/api/upload", form).await.unwrap();
    assert_eq!(uploaded.value, "uploaded");

    let updated: Example = client.put("/api/update", &json!({ "x": 2 })).await.unwrap();
    assert_eq!(updated.value, "updated");

    client.delete("/api/delete-empty").await.unwrap();
    client.delete("/api/delete-env-ok").await.unwrap();
    assert!(client.delete("/api/delete-env-fail").await.is_err());
    assert!(client.delete("/api/delete-503").await.is_err());

    let deleted: Example = client.delete_json("/api/delete-json").await.unwrap();
    assert_eq!(deleted.value, "deleted");

    let rpc_ok: Example = client
        .post_connect_json("/rpc/ok", &json!({}))
        .await
        .unwrap();
    assert_eq!(rpc_ok.value, "rpc-ok");
    assert!(matches!(
        client
            .post_connect_json::<Example, _>("/rpc/unauth", &json!({}))
            .await,
        Err(CliError::Auth(_))
    ));
    let denied = client
        .post_connect_json::<Example, _>("/rpc/denied", &json!({}))
        .await
        .unwrap_err();
    assert!(denied.to_string().contains("Permission denied"));
    let rpc_502 = client
        .post_connect_json::<Example, _>("/rpc/502", &json!({}))
        .await
        .unwrap_err();
    assert!(rpc_502.to_string().contains("502"));
}

#[tokio::test]
async fn api_client_covers_remaining_empty_raw_and_connect_error_paths() {
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/api/429-empty"))
        .respond_with(ResponseTemplate::new(429).insert_header("Retry-After", "30"))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/400-unknown-json"))
        .respond_with(
            ResponseTemplate::new(400).set_body_json(json!({ "detail": "unrecognized shape" })),
        )
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path("/api/delete-500-empty"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path("/api/delete-200-bad-json"))
        .respond_with(ResponseTemplate::new(200).set_body_string("not-json"))
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path("/api/delete-200-raw-json"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "deleted": true })))
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path("/api/delete-400-raw-json"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({ "message": "bad delete" })))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/raw-500-empty"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/raw-200-empty"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/raw-200-bad-json"))
        .respond_with(ResponseTemplate::new(200).set_body_string("not-json"))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/rpc/500-json"))
        .respond_with(
            ResponseTemplate::new(500)
                .set_body_json(json!({ "code": "internal", "message": "boom" })),
        )
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/rpc/401-empty"))
        .respond_with(ResponseTemplate::new(401))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/rpc/401-text"))
        .respond_with(ResponseTemplate::new(401).set_body_string("bad credentials"))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/rpc/429-text"))
        .respond_with(
            ResponseTemplate::new(429)
                .insert_header("Retry-After", "12")
                .set_body_string("slow down"),
        )
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/rpc/500-empty"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&server)
        .await;

    let client = ApiClient::new(config_for(&server.uri(), AuthKind::Jwt, Some("tok")));

    let e429 = client.get::<Example>("/api/429-empty").await.unwrap_err();
    assert!(e429.to_string().contains("retry after 30s"));

    let e400 = client
        .get::<Example>("/api/400-unknown-json")
        .await
        .unwrap_err();
    assert!(e400.to_string().contains("unrecognized shape"));

    assert!(client.delete("/api/delete-500-empty").await.is_err());
    assert!(client
        .delete("/api/delete-200-bad-json")
        .await
        .unwrap_err()
        .to_string()
        .contains("Failed to parse API response JSON"));
    client.delete("/api/delete-200-raw-json").await.unwrap();
    assert!(client
        .delete("/api/delete-400-raw-json")
        .await
        .unwrap_err()
        .to_string()
        .contains("bad delete"));

    assert!(client
        .post_raw("/api/raw-500-empty", &json!({}))
        .await
        .is_err());
    assert!(client
        .post_raw("/api/raw-200-empty", &json!({}))
        .await
        .unwrap_err()
        .to_string()
        .contains("empty response body"));
    assert!(client
        .post_raw("/api/raw-200-bad-json", &json!({}))
        .await
        .unwrap_err()
        .to_string()
        .contains("Failed to parse API response JSON"));

    assert!(client
        .post_connect_json::<Example, _>("/rpc/500-json", &json!({}))
        .await
        .unwrap_err()
        .to_string()
        .contains("boom"));
    assert!(matches!(
        client
            .post_connect_json::<Example, _>("/rpc/401-empty", &json!({}))
            .await,
        Err(CliError::Auth(_))
    ));
    assert!(matches!(
        client
            .post_connect_json::<Example, _>("/rpc/401-text", &json!({}))
            .await,
        Err(CliError::Auth(_))
    ));
    let rpc_429 = client
        .post_connect_json::<Example, _>("/rpc/429-text", &json!({}))
        .await
        .unwrap_err();
    assert!(rpc_429.to_string().contains("12s"));
    let rpc_500 = client
        .post_connect_json::<Example, _>("/rpc/500-empty", &json!({}))
        .await
        .unwrap_err();
    assert!(rpc_500.to_string().contains("500"));
}

#[test]
fn retry_helpers_classify_methods_statuses_retry_after_and_size_caps() {
    assert!(is_retryable_method(&Method::GET));
    assert!(is_retryable_method(&Method::HEAD));
    assert!(!is_retryable_method(&Method::POST));
    assert!(!is_retryable_method(&Method::PUT));
    assert!(!is_retryable_method(&Method::PATCH));
    assert!(!is_retryable_method(&Method::DELETE));

    assert!(is_retryable_status(StatusCode::BAD_GATEWAY));
    assert!(is_retryable_status(StatusCode::SERVICE_UNAVAILABLE));
    assert!(is_retryable_status(StatusCode::GATEWAY_TIMEOUT));
    for status in [
        StatusCode::OK,
        StatusCode::BAD_REQUEST,
        StatusCode::UNAUTHORIZED,
        StatusCode::FORBIDDEN,
        StatusCode::NOT_FOUND,
        StatusCode::TOO_MANY_REQUESTS,
        StatusCode::INTERNAL_SERVER_ERROR,
    ] {
        assert!(!is_retryable_status(status), "should not retry {status}");
    }

    assert_eq!(parse_retry_after("0"), Some(Duration::from_secs(0)));
    assert_eq!(parse_retry_after(" 5 "), Some(Duration::from_secs(5)));
    assert_eq!(parse_retry_after(""), None);
    assert_eq!(parse_retry_after("invalid-date"), None);

    let past_http_date = "Wed, 21 Oct 2015 07:28:00 GMT";
    assert_eq!(parse_retry_after(past_http_date), Some(Duration::ZERO));

    let future_http_date = (chrono::Utc::now() + chrono::Duration::seconds(60)).to_rfc2822();
    let parsed_future = parse_retry_after(&future_http_date).unwrap();
    assert!(parsed_future >= Duration::from_secs(30));

    let policy = RetryPolicy {
        max_retries: 2,
        base_delay: Duration::from_millis(50),
        max_delay: Duration::from_millis(200),
    };
    // Retry-After is honored and capped cleanly to policy.max_delay
    assert_eq!(
        compute_retry_delay(policy, 0, Some("3600")),
        Duration::from_millis(200)
    );
    assert_eq!(
        compute_retry_delay(policy, 0, Some("0")),
        Duration::from_millis(0)
    );

    let d0 = compute_retry_delay(policy, 0, None);
    assert!(d0 >= Duration::from_millis(50) && d0 <= Duration::from_millis(75));
    let d1 = compute_retry_delay(policy, 1, None);
    assert!(d1 >= Duration::from_millis(100) && d1 <= Duration::from_millis(150));
    let d_capped = compute_retry_delay(policy, 5, None);
    assert_eq!(d_capped, Duration::from_millis(200));

    let zero_policy = RetryPolicy {
        max_retries: 1,
        base_delay: Duration::ZERO,
        max_delay: Duration::from_millis(100),
    };
    assert_eq!(compute_retry_delay(zero_policy, 0, None), Duration::ZERO);

    assert_eq!(checked_download_size(10, 5, 15, "/api/dl").unwrap(), 15);
    assert!(matches!(
        checked_download_size(10, 6, 15, "/api/dl"),
        Err(CliError::Api(_))
    ));
}

struct SequenceResponder {
    counter: Arc<AtomicUsize>,
    responses: Vec<ResponseTemplate>,
}

impl Respond for SequenceResponder {
    fn respond(&self, _request: &Request) -> ResponseTemplate {
        let idx = self.counter.fetch_add(1, Ordering::SeqCst);
        let clamped = idx.min(self.responses.len().saturating_sub(1));
        self.responses[clamped].clone()
    }
}

#[tokio::test]
async fn api_client_retries_transient_get_and_head_and_never_retries_mutations_or_4xx() {
    let server = MockServer::start().await;

    // 1. GET recovers after transient 502 then 503 (with huge Retry-After capped cleanly).
    let get_calls = Arc::new(AtomicUsize::new(0));
    Mock::given(method("GET"))
        .and(path("/api/flaky-get"))
        .respond_with(SequenceResponder {
            counter: Arc::clone(&get_calls),
            responses: vec![
                ResponseTemplate::new(502).set_body_string("bad gateway"),
                ResponseTemplate::new(503)
                    .insert_header("Retry-After", "3600")
                    .set_body_string("unavailable"),
                ResponseTemplate::new(200)
                    .set_body_json(json!({ "success": true, "data": { "value": "recovered" } })),
            ],
        })
        .expect(3)
        .mount(&server)
        .await;

    // 2. GET recovers after transient 504 on first attempt.
    let get_504_calls = Arc::new(AtomicUsize::new(0));
    Mock::given(method("GET"))
        .and(path("/api/flaky-504"))
        .respond_with(SequenceResponder {
            counter: Arc::clone(&get_504_calls),
            responses: vec![
                ResponseTemplate::new(504),
                ResponseTemplate::new(200).set_body_json(json!({ "value": "after-504" })),
            ],
        })
        .expect(2)
        .mount(&server)
        .await;

    // 3. GET stops after max_retries (3 total attempts) on persistent 503.
    Mock::given(method("GET"))
        .and(path("/api/always-503"))
        .respond_with(ResponseTemplate::new(503).set_body_string("still down"))
        .expect(3)
        .mount(&server)
        .await;

    // 4. HEAD retries on transient 503 and recovers.
    let head_calls = Arc::new(AtomicUsize::new(0));
    Mock::given(method("HEAD"))
        .and(path("/api/flaky-head"))
        .respond_with(SequenceResponder {
            counter: Arc::clone(&head_calls),
            responses: vec![ResponseTemplate::new(503), ResponseTemplate::new(200)],
        })
        .expect(2)
        .mount(&server)
        .await;

    Mock::given(method("HEAD"))
        .and(path("/api/head-404"))
        .respond_with(ResponseTemplate::new(404))
        .expect(1)
        .mount(&server)
        .await;

    // 5. GET 4xx (400, 401, 403, 404, 429) must NEVER be retried.
    for (p, code) in [
        ("/api/no-retry-400", 400u16),
        ("/api/no-retry-401", 401),
        ("/api/no-retry-403", 403),
        ("/api/no-retry-404", 404),
        ("/api/no-retry-429", 429),
    ] {
        Mock::given(method("GET"))
            .and(path(p))
            .respond_with(ResponseTemplate::new(code).insert_header("Retry-After", "1"))
            .expect(1)
            .mount(&server)
            .await;
    }

    // 6. POST / PUT / DELETE / multipart / connect-rpc MUST NEVER be retried on 502/503/504!
    Mock::given(method("POST"))
        .and(path("/api/no-retry-post"))
        .respond_with(ResponseTemplate::new(503).set_body_string("unavailable"))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path("/api/no-retry-put"))
        .respond_with(ResponseTemplate::new(502).set_body_string("bad gateway"))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path("/api/no-retry-delete"))
        .respond_with(ResponseTemplate::new(504).set_body_string("gateway timeout"))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/no-retry-multipart"))
        .respond_with(ResponseTemplate::new(503))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/no-retry-rpc"))
        .respond_with(ResponseTemplate::new(503))
        .expect(1)
        .mount(&server)
        .await;

    let fast_policy = RetryPolicy {
        max_retries: 2,
        base_delay: Duration::from_millis(5),
        max_delay: Duration::from_millis(20),
    };
    let client = ApiClient::new(config_for(&server.uri(), AuthKind::Jwt, Some("tok")))
        .with_retry_policy(fast_policy);

    let ok: Example = client.get("/api/flaky-get").await.unwrap();
    assert_eq!(ok.value, "recovered");
    assert_eq!(get_calls.load(Ordering::SeqCst), 3);

    let ok_504: Example = client.get("/api/flaky-504").await.unwrap();
    assert_eq!(ok_504.value, "after-504");
    assert_eq!(get_504_calls.load(Ordering::SeqCst), 2);

    let err_503 = client.get::<Example>("/api/always-503").await.unwrap_err();
    assert!(err_503.to_string().contains("503"));

    assert_eq!(
        client.head("/api/flaky-head").await.unwrap(),
        StatusCode::OK
    );
    assert!(matches!(
        client.head("/api/head-404").await,
        Err(CliError::NotFound(_))
    ));

    for p in [
        "/api/no-retry-400",
        "/api/no-retry-401",
        "/api/no-retry-403",
        "/api/no-retry-404",
        "/api/no-retry-429",
    ] {
        assert!(client.get::<Example>(p).await.is_err());
    }

    assert!(client
        .post::<Example, _>("/api/no-retry-post", &json!({ "create": true }))
        .await
        .is_err());
    assert!(client
        .put::<Example, _>("/api/no-retry-put", &json!({ "update": true }))
        .await
        .is_err());
    assert!(client.delete("/api/no-retry-delete").await.is_err());
    assert!(client
        .post_multipart::<Example>("/api/no-retry-multipart", Form::new().text("a", "b"))
        .await
        .is_err());
    assert!(client
        .post_connect_json::<Example, _>("/api/no-retry-rpc", &json!({}))
        .await
        .is_err());
}

#[tokio::test]
async fn api_client_retries_transient_get_timeout_and_streams_download_with_size_cap() {
    let server = MockServer::start().await;

    // 1. Transient timeout on first GET recovers on retry.
    let timeout_calls = Arc::new(AtomicUsize::new(0));
    Mock::given(method("GET"))
        .and(path("/api/transient-timeout"))
        .respond_with(SequenceResponder {
            counter: Arc::clone(&timeout_calls),
            responses: vec![
                ResponseTemplate::new(200)
                    .set_delay(Duration::from_millis(200))
                    .set_body_json(json!({ "value": "too-slow" })),
                ResponseTemplate::new(200).set_body_json(json!({ "value": "fast-retry" })),
            ],
        })
        .expect(2)
        .mount(&server)
        .await;

    let fast_policy = RetryPolicy {
        max_retries: 2,
        base_delay: Duration::from_millis(5),
        max_delay: Duration::from_millis(20),
    };
    let timeout_client = ApiClient::with_timeouts(
        config_for(&server.uri(), AuthKind::Jwt, Some("tok")),
        Duration::from_secs(2),
        Duration::from_millis(60),
    )
    .with_retry_policy(fast_policy);

    let recovered: Example = timeout_client.get("/api/transient-timeout").await.unwrap();
    assert_eq!(recovered.value, "fast-retry");

    // 2. Streamed download retries transient 503, writes atomically, and enforces size cap cleanly.
    let payload: Vec<u8> = (0..131_072usize).map(|i| ((i * 17) % 251) as u8).collect();
    let dl_calls = Arc::new(AtomicUsize::new(0));
    Mock::given(method("GET"))
        .and(path("/api/stream-blob"))
        .respond_with(SequenceResponder {
            counter: Arc::clone(&dl_calls),
            responses: vec![
                ResponseTemplate::new(503),
                ResponseTemplate::new(200).set_body_bytes(payload.clone()),
            ],
        })
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/too-big"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(vec![0xAB; 4096]))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/json-err"))
        .respond_with(ResponseTemplate::new(403).set_body_json(json!({
            "success": false,
            "error": { "code": "FORBIDDEN", "message": "Access denied" }
        })))
        .mount(&server)
        .await;

    let client = ApiClient::new(config_for(&server.uri(), AuthKind::Jwt, Some("tok")))
        .with_retry_policy(fast_policy);

    let dir = tempdir().unwrap();
    let out_file = dir.path().join("nested").join("blob.bin");
    let written = client
        .download_to_path("/api/stream-blob", &out_file, 1024 * 1024)
        .await
        .unwrap();
    assert_eq!(written, payload.len() as u64);
    assert_eq!(std::fs::read(&out_file).unwrap(), payload);

    // Oversized download rejected cleanly without creating target or leaking temp files.
    let capped_dir = dir.path().join("capped");
    let capped_file = capped_dir.join("oversized.bin");
    let err = client
        .download_to_path("/api/too-big", &capped_file, 1024)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("safety limit"));
    assert!(!capped_file.exists());
    assert!(!capped_dir.exists());

    // JSON error response on download endpoint propagates cleanly.
    let err_403 = client
        .download_to_path("/api/json-err", &capped_file, 1024)
        .await
        .unwrap_err();
    assert!(matches!(err_403, CliError::Forbidden(_)));
    assert!(!capped_file.exists());
}

#[test]
fn connect_frame_encoder_and_decoder_handle_split_chunks_gzip_and_errors() {
    let f1 = encode_connect_frame(&json!({"value": "first"})).unwrap();
    let f2 = encode_connect_frame(&json!({"value": "second"})).unwrap();

    // EndStream clean empty object
    let end_payload = b"{}";
    let mut end_frame = vec![CONNECT_FLAG_END_STREAM];
    end_frame.extend_from_slice(&(end_payload.len() as u32).to_be_bytes());
    end_frame.extend_from_slice(end_payload);

    let mut wire = Vec::new();
    wire.extend_from_slice(&f1);
    wire.extend_from_slice(&f2);
    wire.extend_from_slice(&end_frame);

    // Feed 1 byte at a time across frame header and payload boundaries
    let mut decoder = ConnectFrameDecoder::new(MAX_CONNECT_FRAME_BYTES, true);
    let mut frames = Vec::new();
    for byte in &wire {
        decoder.push(&[*byte]);
        while let Some(frame) = decoder.next_frame().unwrap() {
            frames.push(frame);
        }
    }
    assert_eq!(frames.len(), 3);
    assert_eq!(
        frames[0],
        ConnectFrame::Message(br#"{"value":"first"}"#.to_vec())
    );
    assert_eq!(
        frames[1],
        ConnectFrame::Message(br#"{"value":"second"}"#.to_vec())
    );
    assert_eq!(frames[2], ConnectFrame::EndStream);
    assert!(decoder.is_ended());
    assert!(!decoder.has_pending_bytes());

    // Gzip compressed frame
    let mut gz = GzEncoder::new(Vec::new(), Compression::default());
    gz.write_all(br#"{"value":"compressed"}"#).unwrap();
    let compressed = gz.finish().unwrap();
    let mut gz_frame = vec![CONNECT_FLAG_COMPRESSED];
    gz_frame.extend_from_slice(&(compressed.len() as u32).to_be_bytes());
    gz_frame.extend_from_slice(&compressed);

    let mut gz_decoder = ConnectFrameDecoder::new(1024, true);
    gz_decoder.push(&gz_frame);
    assert_eq!(
        gz_decoder.next_frame().unwrap(),
        Some(ConnectFrame::Message(br#"{"value":"compressed"}"#.to_vec()))
    );

    // Gzip rejected when disabled
    let mut no_gz = ConnectFrameDecoder::new(1024, false);
    no_gz.push(&gz_frame);
    assert!(matches!(no_gz.next_frame(), Err(CliError::Api(_))));

    // Gzip bomb exceeding max_frame_bytes rejected
    let mut tiny_gz_decoder = ConnectFrameDecoder::new(8, true);
    tiny_gz_decoder.push(&gz_frame);
    assert!(matches!(
        tiny_gz_decoder.next_frame(),
        Err(CliError::Api(_))
    ));

    // Corrupt gzip frame rejected
    let mut bad_gz = vec![CONNECT_FLAG_COMPRESSED];
    bad_gz.extend_from_slice(&4u32.to_be_bytes());
    bad_gz.extend_from_slice(b"nope");
    let mut bad_gz_dec = ConnectFrameDecoder::new(1024, true);
    bad_gz_dec.push(&bad_gz);
    assert!(matches!(bad_gz_dec.next_frame(), Err(CliError::Api(_))));

    // Oversized frame header rejected
    let mut huge = vec![0x00];
    huge.extend_from_slice(&2048u32.to_be_bytes());
    let mut small_dec = ConnectFrameDecoder::new(64, true);
    small_dec.push(&huge);
    assert!(matches!(small_dec.next_frame(), Err(CliError::Api(_))));

    // EndStream typed error envelopes
    let error_cases = [
        ("unauthenticated", "Token expired", "auth"),
        ("permission_denied", "No console access", "forbidden"),
        ("not_found", "Missing server", "not_found"),
        ("invalid_argument", "Bad serverId", "config"),
        ("unavailable", "Node disconnected", "network"),
        ("internal", "Boom", "api"),
        ("", "Unnamed", "api"),
        ("unknown", "", "api"),
    ];
    for (code, message, expected_kind) in error_cases {
        let payload = serde_json::to_vec(&json!({
            "error": {"code": code, "message": message}
        }))
        .unwrap();
        let mut frame = vec![CONNECT_FLAG_END_STREAM];
        frame.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        frame.extend_from_slice(&payload);
        let mut dec = ConnectFrameDecoder::new(1024, true);
        dec.push(&frame);
        let err = dec.next_frame().unwrap_err();
        assert_eq!(err.kind(), expected_kind, "for code={code}");
    }

    // Empty EndStream payload succeeds cleanly
    let mut empty_end = vec![CONNECT_FLAG_END_STREAM];
    empty_end.extend_from_slice(&0u32.to_be_bytes());
    let mut empty_dec = ConnectFrameDecoder::new(1024, true);
    empty_dec.push(&empty_end);
    assert_eq!(
        empty_dec.next_frame().unwrap(),
        Some(ConnectFrame::EndStream)
    );

    // Malformed JSON in EndStream fails cleanly
    let mut malformed_end = vec![CONNECT_FLAG_END_STREAM];
    malformed_end.extend_from_slice(&3u32.to_be_bytes());
    malformed_end.extend_from_slice(b"{x}");
    let mut mal_dec = ConnectFrameDecoder::new(1024, true);
    mal_dec.push(&malformed_end);
    assert!(matches!(mal_dec.next_frame(), Err(CliError::Api(_))));

    // Oversized request rejected by encode_connect_frame
    let huge_req = "a".repeat(MAX_CONNECT_FRAME_BYTES + 16);
    assert!(matches!(
        encode_connect_frame(&huge_req),
        Err(CliError::Config(_))
    ));
}

#[tokio::test]
async fn open_connect_stream_and_get_paginated_cover_success_and_error_paths() {
    let server = MockServer::start().await;

    // 1. Paginated envelope with sibling pagination
    Mock::given(method("GET"))
        .and(path("/api/paginated"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "success": true,
            "data": [{ "value": "a" }, { "value": "b" }],
            "pagination": { "total": 10, "limit": 2, "offset": 4, "hasMore": true }
        })))
        .mount(&server)
        .await;

    // 2. Legacy response without pagination
    Mock::given(method("GET"))
        .and(path("/api/legacy"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "success": true,
            "data": [{ "value": "only" }]
        })))
        .mount(&server)
        .await;

    // 3. Connect stream success
    let mut ok_stream = encode_connect_frame(&json!({"value": "live-1"})).unwrap();
    let end_payload = b"{}";
    ok_stream.push(CONNECT_FLAG_END_STREAM);
    ok_stream.extend_from_slice(&(end_payload.len() as u32).to_be_bytes());
    ok_stream.extend_from_slice(end_payload);

    Mock::given(method("POST"))
        .and(path("/rpc/test.Service/Stream"))
        .and(header("content-type", "application/connect+json"))
        .and(header("connect-protocol-version", "1"))
        .and(header("x-api-key", "ael_stream_key"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "application/connect+json")
                .set_body_bytes(ok_stream),
        )
        .mount(&server)
        .await;

    // 4. Connect stream truncated frame on EOF
    Mock::given(method("POST"))
        .and(path("/rpc/test.Service/Truncated"))
        .respond_with(
            ResponseTemplate::new(200).set_body_bytes(vec![0x00, 0x00, 0x00, 0x00, 0x20, b'{']),
        )
        .mount(&server)
        .await;

    // 5. Connect stream unsupported encoding
    Mock::given(method("POST"))
        .and(path("/rpc/test.Service/BadEncoding"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("connect-content-encoding", "br")
                .set_body_bytes(Vec::new()),
        )
        .mount(&server)
        .await;

    // 6. Connect stream HTTP 403 error
    Mock::given(method("POST"))
        .and(path("/rpc/test.Service/Denied"))
        .respond_with(ResponseTemplate::new(403).set_body_json(json!({
            "code": "permission_denied",
            "message": "Missing logs.read"
        })))
        .mount(&server)
        .await;

    let client = ApiClient::new(config_for(
        &server.uri(),
        AuthKind::ApiKey,
        Some("ael_stream_key"),
    ));

    let paged = client
        .get_paginated::<Vec<Example>>("/api/paginated")
        .await
        .unwrap();
    assert_eq!(paged.data.len(), 2);
    assert_eq!(
        paged.pagination,
        Some(PaginationMeta {
            total: 10,
            limit: 2,
            offset: 4,
            has_more: true,
        })
    );

    let legacy = client
        .get_paginated::<Vec<Example>>("/api/legacy")
        .await
        .unwrap();
    assert_eq!(legacy.data.len(), 1);
    assert_eq!(legacy.pagination, None);

    let mut stream = client
        .open_connect_stream("/rpc/test.Service/Stream", &json!({"id": "1"}))
        .await
        .unwrap();
    assert_eq!(
        stream.next_message::<Example>().await.unwrap(),
        Some(Example {
            value: "live-1".to_string()
        })
    );
    assert_eq!(stream.next_message::<Example>().await.unwrap(), None);
    assert_eq!(stream.next_message::<Example>().await.unwrap(), None);

    let mut truncated = client
        .open_connect_stream("/rpc/test.Service/Truncated", &json!({}))
        .await
        .unwrap();
    assert!(matches!(
        truncated.next_message::<Example>().await,
        Err(CliError::Network(_))
    ));

    assert!(matches!(
        client
            .open_connect_stream("/rpc/test.Service/BadEncoding", &json!({}))
            .await,
        Err(CliError::Api(_))
    ));

    assert!(matches!(
        client
            .open_connect_stream("/rpc/test.Service/Denied", &json!({}))
            .await,
        Err(CliError::Forbidden(_))
    ));
}

#[tokio::test]
async fn bounded_http_reader_rejects_oversized_body_without_buffering() {
    use super::{check_bounded_chunk_append, read_async_bytes_bounded};

    assert_eq!(check_bounded_chunk_append(10, 5, 15).unwrap(), 15);
    assert!(matches!(
        check_bounded_chunk_append(10, 6, 15),
        Err(CliError::Api(_))
    ));

    // Fits within limit
    let ok_data = vec![b'a'; 128];
    let read_ok = read_async_bytes_bounded(std::io::Cursor::new(ok_data.clone()), 128)
        .await
        .unwrap();
    assert_eq!(read_ok, ok_data);

    // Oversized stream rejected immediately on the chunk that exceeds the cap
    let oversized = vec![b'z'; 32 * 1024];
    let err = read_async_bytes_bounded(std::io::Cursor::new(oversized), 1024)
        .await
        .unwrap_err();
    assert!(matches!(err, CliError::Api(_)));
    assert!(err.to_string().contains("maximum allowed size"));
}
