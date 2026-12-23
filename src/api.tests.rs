use super::ApiClient;
use reqwest::StatusCode;
use serde::Deserialize;
use serde_json::json;

#[derive(Debug, Deserialize, PartialEq)]
struct Example {
    value: String,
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

    assert!(error.to_string().contains("Request forbidden"));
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
fn build_query_path_encodes_query_values() {
    let path = ApiClient::build_query_path(
        "/api/servers/srv_1/files",
        &[("path", "plugins/my config.yml".to_string())],
    )
    .unwrap();

    assert_eq!(
        path,
        "/api/servers/srv_1/files?path=plugins%2Fmy+config.yml"
    );
}

#[test]
fn encode_path_segments_preserves_slashes_and_encodes_spaces() {
    let encoded = ApiClient::encode_path_segments("plugins/My Plugin/config.yml");
    assert_eq!(encoded, "plugins/My%20Plugin/config.yml");
}
