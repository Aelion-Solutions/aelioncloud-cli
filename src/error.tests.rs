use super::CliError;

#[test]
fn reqwest_connect_error_maps_to_network() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let error = runtime.block_on(async {
        let client = reqwest::Client::new();
        client
            .get("http://127.0.0.1:9")
            .send()
            .await
            .unwrap_err()
    });

    let mapped = CliError::from(error);
    assert!(matches!(mapped, CliError::Network(_)));
}

#[test]
fn serde_json_error_maps_to_json_variant() {
    let error = serde_json::from_str::<serde_json::Value>("{").unwrap_err();
    let mapped = CliError::from(error);

    assert!(matches!(mapped, CliError::Json(_)));
}

#[test]
fn io_error_maps_to_config_variant() {
    let error = std::fs::read_to_string("Z:/definitely/missing/file.txt").unwrap_err();
    let mapped = CliError::from(error);

    assert!(matches!(mapped, CliError::Config(_)));
}
