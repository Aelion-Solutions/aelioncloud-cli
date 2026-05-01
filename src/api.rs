use crate::config::{AuthKind, Config};
use crate::error::{CliError, Result};
use crate::types::ApiErrorEnvelope;
use reqwest::{Client, Method, Response, StatusCode};
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::Value;

pub struct ApiClient {
    client: Client,
    config: Config,
}

impl ApiClient {
    pub fn new(config: Config) -> Self {
        let client = Client::builder()
            .timeout(std::time::Duration::from_secs(30))
            .user_agent(format!("aelion-cli/{}", crate::VERSION))
            .build()
            .unwrap();

        Self { client, config }
    }

    fn url(&self, path: &str) -> String {
        format!("{}{}", self.config.host, path)
    }

    fn request(&self, method: Method, path: &str) -> reqwest::RequestBuilder {
        tracing::debug!(method = %method, path, "sending api request");
        let mut req = self.client.request(method, self.url(path));

        if let Some(token) = &self.config.token {
            req = match self.config.auth_kind() {
                AuthKind::Jwt => req.header("Authorization", format!("Bearer {}", token)),
                AuthKind::ApiKey => req.header("X-API-Key", token),
            };
        }

        req
    }

    fn parse_error_value(status: StatusCode, value: &Value, fallback_body: &str) -> CliError {
        if let Ok(envelope) = serde_json::from_value::<ApiErrorEnvelope>(value.clone()) {
            let message = envelope.error.message;
            return if status == StatusCode::UNAUTHORIZED {
                CliError::Auth(message)
            } else if status == StatusCode::FORBIDDEN {
                let lowered = message.to_ascii_lowercase();
                if lowered.contains("permission") || lowered.contains("access denied") {
                    CliError::Api(format!(
                        "Permission denied: {}. The current account or API key is missing required permissions.",
                        message
                    ))
                } else {
                    CliError::Api(format!("Request forbidden: {}", message))
                }
            } else {
                CliError::Api(format!("API Error {}: {}", status, message))
            };
        }

        let body = fallback_body.trim();
        if status == StatusCode::UNAUTHORIZED {
            CliError::Auth(format!("Authentication failed: {}", body))
        } else if status == StatusCode::FORBIDDEN {
            let lowered = body.to_ascii_lowercase();
            if lowered.contains("permission") || lowered.contains("access denied") {
                CliError::Api(format!(
                    "Permission denied: {}. The current account or API key is missing required permissions.",
                    body
                ))
            } else {
                CliError::Api(format!("Request forbidden: {}", body))
            }
        } else {
            CliError::Api(format!("API Error {}: {}", status, body))
        }
    }

    fn decode_value<T: DeserializeOwned>(
        status: StatusCode,
        value: Value,
        fallback_body: &str,
    ) -> Result<T> {
        if let Some(success) = value.get("success").and_then(|entry| entry.as_bool()) {
            if success {
                let data = value.get("data").cloned().unwrap_or(Value::Null);
                return serde_json::from_value(data).map_err(|err| {
                    CliError::Api(format!("Failed to decode API response data: {}", err))
                });
            }

            return Err(Self::parse_error_value(status, &value, fallback_body));
        }

        if status.is_success() {
            return serde_json::from_value(value)
                .map_err(|err| CliError::Api(format!("Failed to decode API response: {}", err)));
        }

        Err(Self::parse_error_value(status, &value, fallback_body))
    }

    async fn decode_json_response<T: DeserializeOwned>(response: Response) -> Result<T> {
        let status = response.status();
        let text = response.text().await?;

        if text.trim().is_empty() {
            return Err(CliError::Api(format!(
                "API returned an empty response body with status {}",
                status
            )));
        }

        let value: Value = serde_json::from_str(&text)
            .map_err(|err| CliError::Api(format!("Failed to parse API response JSON: {}", err)))?;
        Self::decode_value(status, value, &text)
    }

    async fn decode_empty_response(response: Response) -> Result<()> {
        let status = response.status();
        let text = response.text().await?;

        if text.trim().is_empty() {
            return if status.is_success() {
                Ok(())
            } else {
                Err(CliError::Api(format!("API Error {}", status)))
            };
        }

        let value: Value = serde_json::from_str(&text)
            .map_err(|err| CliError::Api(format!("Failed to parse API response JSON: {}", err)))?;

        if let Some(success) = value.get("success").and_then(|entry| entry.as_bool()) {
            return if success {
                Ok(())
            } else {
                Err(Self::parse_error_value(status, &value, &text))
            };
        }

        if status.is_success() {
            Ok(())
        } else {
            Err(Self::parse_error_value(status, &value, &text))
        }
    }

    pub async fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        let response = self.request(Method::GET, path).send().await?;
        tracing::debug!(path, status = %response.status(), "received api response");
        Self::decode_json_response(response).await
    }

    pub async fn post<T: DeserializeOwned, B: Serialize>(&self, path: &str, body: &B) -> Result<T> {
        let response = self.request(Method::POST, path).json(body).send().await?;
        tracing::debug!(path, status = %response.status(), "received api response");
        Self::decode_json_response(response).await
    }

    pub async fn delete(&self, path: &str) -> Result<()> {
        let response = self.request(Method::DELETE, path).send().await?;
        tracing::debug!(path, status = %response.status(), "received api response");
        Self::decode_empty_response(response).await
    }
}

#[cfg(test)]
mod tests {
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
            ApiClient::decode_value::<Example>(StatusCode::OK, json!({ "value": "ok" }), "")
                .unwrap();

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
}
