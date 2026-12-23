use crate::config::{AuthKind, Config};
use crate::error::{CliError, Result};
use crate::types::ApiErrorEnvelope;
use reqwest::multipart::Form;
use reqwest::{Client, Method, Response, StatusCode, Url};
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::Value;
use std::time::Duration;

pub struct ApiClient {
    client: Client,
    config: Config,
}

impl ApiClient {
    pub fn new(config: Config) -> Self {
        let client = Client::builder()
            .timeout(Duration::from_secs(120))
            .user_agent(format!("aelion-cli/{}", crate::VERSION))
            .build()
            .unwrap();

        Self { client, config }
    }

    pub fn build_query_path(path: &str, params: &[(&str, String)]) -> Result<String> {
        let mut url = Url::parse(&format!("http://aelion.local{}", path))
            .map_err(|err| CliError::Config(format!("Invalid request path '{}': {}", path, err)))?;
        {
            let mut pairs = url.query_pairs_mut();
            for (key, value) in params {
                pairs.append_pair(key, value);
            }
        }
        let mut result = url.path().to_string();
        if let Some(query) = url.query() {
            result.push('?');
            result.push_str(query);
        }
        Ok(result)
    }

    pub fn encode_path_segments(relative_path: &str) -> String {
        let mut url = Url::parse("http://aelion.local/").unwrap();
        {
            let mut segments = url.path_segments_mut().unwrap();
            for segment in relative_path.split('/').filter(|part| !part.is_empty()) {
                segments.push(segment);
            }
        }
        url.path().trim_start_matches('/').to_string()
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

    pub async fn get_bytes(&self, path: &str) -> Result<Vec<u8>> {
        let response = self
            .request(Method::GET, path)
            .timeout(Duration::from_secs(300))
            .send()
            .await?;
        let status = response.status();
        tracing::debug!(path, status = %status, "received binary api response");
        if status.is_success() {
            return Ok(response.bytes().await?.to_vec());
        }

        let text = response.text().await?;
        if let Ok(value) = serde_json::from_str::<Value>(&text) {
            return Err(Self::parse_error_value(status, &value, &text));
        }
        Err(CliError::Api(format!(
            "API Error {}: {}",
            status,
            text.trim()
        )))
    }

    pub async fn post<T: DeserializeOwned, B: Serialize>(&self, path: &str, body: &B) -> Result<T> {
        let response = self.request(Method::POST, path).json(body).send().await?;
        tracing::debug!(path, status = %response.status(), "received api response");
        Self::decode_json_response(response).await
    }

    pub async fn post_raw<B: Serialize>(
        &self,
        path: &str,
        body: &B,
    ) -> Result<(StatusCode, Value)> {
        let response = self.request(Method::POST, path).json(body).send().await?;
        let status = response.status();
        let text = response.text().await?;
        tracing::debug!(path, status = %status, "received raw api response");

        if text.trim().is_empty() {
            return Err(CliError::Api(format!(
                "API returned an empty response body with status {}",
                status
            )));
        }

        let value: Value = serde_json::from_str(&text)
            .map_err(|err| CliError::Api(format!("Failed to parse API response JSON: {}", err)))?;
        Ok((status, value))
    }

    pub fn into_error_from_value(status: StatusCode, value: &Value) -> CliError {
        Self::parse_error_value(status, value, &value.to_string())
    }

    pub async fn post_with_headers<T: DeserializeOwned, B: Serialize>(
        &self,
        path: &str,
        body: &B,
        headers: &[(&str, &str)],
    ) -> Result<T> {
        let mut req = self.request(Method::POST, path).json(body);
        for (name, value) in headers {
            req = req.header(*name, *value);
        }
        let response = req.send().await?;
        tracing::debug!(path, status = %response.status(), "received api response");
        Self::decode_json_response(response).await
    }

    pub async fn post_multipart<T: DeserializeOwned>(&self, path: &str, form: Form) -> Result<T> {
        let response = self
            .request(Method::POST, path)
            .timeout(Duration::from_secs(300))
            .multipart(form)
            .send()
            .await?;
        tracing::debug!(path, status = %response.status(), "received multipart api response");
        Self::decode_json_response(response).await
    }

    pub async fn put<T: DeserializeOwned, B: Serialize>(&self, path: &str, body: &B) -> Result<T> {
        let response = self.request(Method::PUT, path).json(body).send().await?;
        tracing::debug!(path, status = %response.status(), "received api response");
        Self::decode_json_response(response).await
    }

    pub async fn delete(&self, path: &str) -> Result<()> {
        let response = self.request(Method::DELETE, path).send().await?;
        tracing::debug!(path, status = %response.status(), "received api response");
        Self::decode_empty_response(response).await
    }

    pub async fn delete_json<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        let response = self.request(Method::DELETE, path).send().await?;
        tracing::debug!(path, status = %response.status(), "received api response");
        Self::decode_json_response(response).await
    }

    pub async fn post_connect_json<T: DeserializeOwned, B: Serialize>(
        &self,
        path: &str,
        body: &B,
    ) -> Result<T> {
        let response = self
            .request(Method::POST, path)
            .header("Content-Type", "application/json")
            .header("Connect-Protocol-Version", "1")
            .json(body)
            .send()
            .await?;
        let status = response.status();
        let text = response.text().await?;
        tracing::debug!(path, status = %status, "received connect-rpc response");

        if status.is_success() {
            let trimmed = text.trim();
            let json_text = if trimmed.is_empty() { "{}" } else { trimmed };
            return serde_json::from_str(json_text)
                .map_err(|err| CliError::Api(format!("Failed to decode RPC response: {}", err)));
        }

        if let Ok(value) = serde_json::from_str::<Value>(&text) {
            let code = value
                .get("code")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            let message = value
                .get("message")
                .and_then(|v| v.as_str())
                .unwrap_or_else(|| text.trim());

            if status == StatusCode::UNAUTHORIZED || code == "unauthenticated" {
                return Err(CliError::Auth(message.to_string()));
            }
            if status == StatusCode::FORBIDDEN || code == "permission_denied" {
                return Err(CliError::Api(format!("Permission denied: {}", message)));
            }
            return Err(CliError::Api(format!("RPC Error {}: {}", status, message)));
        }

        Err(CliError::Api(format!(
            "RPC Error {}: {}",
            status,
            text.trim()
        )))
    }
}

#[cfg(test)]
#[path = "api.tests.rs"]
mod tests;
