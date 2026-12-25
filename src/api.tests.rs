use super::{validate_redirect_target, ApiClient, MAX_ERROR_SNIPPET_LEN, MAX_REDIRECTS};
use crate::config::{AuthKind, Config};
use crate::error::CliError;
use reqwest::multipart::Form;
use reqwest::{StatusCode, Url};
use serde::Deserialize;
use serde_json::json;
use std::time::Duration;
use wiremock::matchers::{header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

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

    let bytes = client.get_bytes("/api/file?name=a.bin").await.unwrap();
    assert_eq!(bytes, vec![1, 2, 3, 4]);
    assert!(client.get_bytes("/api/file-missing").await.is_err());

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
