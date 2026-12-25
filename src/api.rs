use crate::config::{AuthKind, Config};
use crate::error::{redact_secrets, CliError, Result};
use crate::types::ApiErrorEnvelope;
use reqwest::header::RETRY_AFTER;
use reqwest::multipart::Form;
use reqwest::redirect::Policy;
use reqwest::{Client, Method, Response, StatusCode, Url};
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::Value;
use std::fmt;
use std::time::Duration;

const DEFAULT_CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const DEFAULT_REQUEST_TIMEOUT: Duration = Duration::from_secs(120);
const DEFAULT_TRANSFER_TIMEOUT: Duration = Duration::from_secs(300);
const DEFAULT_POOL_IDLE_TIMEOUT: Duration = Duration::from_secs(60);
const DEFAULT_TCP_KEEPALIVE: Duration = Duration::from_secs(30);
const MAX_REDIRECTS: usize = 5;
const MAX_ERROR_SNIPPET_LEN: usize = 240;

pub struct ApiClient {
    client: std::result::Result<Client, String>,
    config: Config,
}

impl fmt::Debug for ApiClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ApiClient")
            .field("host", &self.config.host)
            .field("auth_kind", &self.config.auth_kind())
            .field("authenticated", &self.config.is_authenticated())
            .field("client_ready", &self.client.is_ok())
            .finish()
    }
}

impl ApiClient {
    pub fn new(config: Config) -> Self {
        Self::with_timeouts(config, DEFAULT_CONNECT_TIMEOUT, DEFAULT_REQUEST_TIMEOUT)
    }

    #[cfg(test)]
    pub(crate) fn try_new(config: Config) -> Result<Self> {
        let _ = Config::normalize_host_url(&config.host)?;
        let client = Self::build_client(DEFAULT_CONNECT_TIMEOUT, DEFAULT_REQUEST_TIMEOUT)
            .map_err(CliError::Config)?;
        Ok(Self {
            client: Ok(client),
            config,
        })
    }

    pub(crate) fn with_timeouts(
        config: Config,
        connect_timeout: Duration,
        request_timeout: Duration,
    ) -> Self {
        let client = Self::build_client(connect_timeout, request_timeout);
        Self { client, config }
    }

    fn build_client(
        connect_timeout: Duration,
        request_timeout: Duration,
    ) -> std::result::Result<Client, String> {
        Client::builder()
            .connect_timeout(connect_timeout)
            .timeout(request_timeout)
            .pool_idle_timeout(DEFAULT_POOL_IDLE_TIMEOUT)
            .tcp_keepalive(DEFAULT_TCP_KEEPALIVE)
            .redirect(Self::safe_redirect_policy())
            .user_agent(format!("aelion-cli/{}", crate::VERSION))
            .build()
            .map_err(|err| format!("Failed to build HTTP client: {}", err))
    }

    pub fn safe_redirect_policy() -> Policy {
        Policy::custom(|attempt| {
            let Some(initial) = attempt.previous().first() else {
                return attempt.follow();
            };

            match validate_redirect_target(initial, attempt.url(), attempt.previous().len()) {
                Ok(()) => attempt.follow(),
                Err(reason) => attempt.error(reason),
            }
        })
    }

    /// Validates and strictly RFC 3986 percent-encodes a single URL path segment.
    ///
    /// Rejects empty/whitespace-only values, control characters, path separators
    /// (`/` and `\`), and dot traversal segments (`.` or `..`, including embedded
    /// `..`), then percent-encodes every byte outside RFC 3986 unreserved
    /// (`A-Za-z0-9-._~`).
    pub fn encode_path_segment(segment: &str) -> Result<String> {
        if segment.chars().any(char::is_control) {
            return Err(CliError::Config(
                "Invalid path segment: contains control characters".to_string(),
            ));
        }

        let trimmed = segment.trim();
        if trimmed.is_empty() {
            return Err(CliError::Config("Path segment cannot be empty".to_string()));
        }

        if trimmed.contains('/')
            || trimmed.contains('\\')
            || trimmed == "."
            || trimmed == ".."
            || trimmed.contains("..")
        {
            return Err(CliError::Config(
                "Invalid path segment: must not contain path separators or traversal segments"
                    .to_string(),
            ));
        }

        Ok(percent_encode_path_segment(trimmed))
    }

    pub fn build_query_path(path: &str, params: &[(&str, String)]) -> Result<String> {
        validate_relative_path(path)?;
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
        relative_path
            .split('/')
            .filter(|part| !part.is_empty())
            .map(percent_encode_path_segment)
            .collect::<Vec<_>>()
            .join("/")
    }

    fn resolve_url(&self, path: &str) -> Result<Url> {
        validate_relative_path(path)?;
        let normalized_host = Config::normalize_host_url(&self.config.host)?;
        let base = Url::parse(&normalized_host)
            .map_err(|err| CliError::Config(format!("Invalid API host: {}", err)))?;
        let full = Url::parse(&format!("{}{}", normalized_host, path))
            .map_err(|err| CliError::Config(format!("Invalid request URL: {}", err)))?;

        if !same_origin(&base, &full) {
            return Err(CliError::Config(
                "Request path resolved to a different origin than the configured host".to_string(),
            ));
        }

        Ok(full)
    }

    fn request(&self, method: Method, path: &str) -> Result<reqwest::RequestBuilder> {
        let client = self
            .client
            .as_ref()
            .map_err(|err| CliError::Config(err.clone()))?;
        let url = self.resolve_url(path)?;
        let safe_path = sanitize_path_for_log(path);
        tracing::debug!(method = %method, path = safe_path, "sending api request");

        let mut req = client.request(method, url);

        if let Some(token) = self
            .config
            .token
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            if token.contains('\r') || token.contains('\n') {
                return Err(CliError::Auth(
                    "Stored authentication credential contains invalid control characters"
                        .to_string(),
                ));
            }
            req = match self.config.auth_kind() {
                AuthKind::Jwt => req.header("Authorization", format!("Bearer {}", token)),
                AuthKind::ApiKey => req.header("X-API-Key", token),
            };
        }

        Ok(req)
    }

    fn parse_error_value(status: StatusCode, value: &Value, fallback_body: &str) -> CliError {
        if let Ok(envelope) = serde_json::from_value::<ApiErrorEnvelope>(value.clone()) {
            let message = envelope.error.message;
            return Self::classify_status_error(status, &message, None);
        }

        if let Some(message) = value
            .get("message")
            .and_then(|v| v.as_str())
            .or_else(|| value.get("error").and_then(|v| v.as_str()))
            .filter(|msg| !msg.trim().is_empty())
        {
            return Self::classify_status_error(status, message, None);
        }

        Self::parse_non_json_error(status, fallback_body, None)
    }

    fn auth_error_with_hint(message: String) -> CliError {
        if message.is_empty() {
            CliError::Auth(
                "Authentication failed (HTTP 401). Run 'aecli login' to re-authenticate."
                    .to_string(),
            )
        } else if message.contains("aecli login") {
            CliError::Auth(message)
        } else {
            CliError::Auth(format!(
                "{}. Run 'aecli login' to re-authenticate.",
                message.trim_end_matches('.')
            ))
        }
    }

    fn classify_status_error(
        status: StatusCode,
        raw_message: &str,
        retry_after: Option<&str>,
    ) -> CliError {
        let message = redact_secrets(raw_message.trim());

        if status == StatusCode::UNAUTHORIZED {
            return Self::auth_error_with_hint(message);
        }

        if status == StatusCode::FORBIDDEN {
            let lowered = message.to_ascii_lowercase();
            return if lowered.contains("permission") || lowered.contains("access denied") {
                CliError::Forbidden(format!(
                    "Permission denied: {}. The current account or API key is missing required permissions.",
                    message
                ))
            } else if message.is_empty() {
                CliError::Forbidden("Request forbidden (HTTP 403)".to_string())
            } else {
                CliError::Forbidden(format!("Request forbidden: {}", message))
            };
        }

        if status == StatusCode::NOT_FOUND {
            return if message.is_empty() {
                CliError::NotFound("Resource not found (HTTP 404)".to_string())
            } else {
                CliError::NotFound(format!("Not found (HTTP 404): {}", message))
            };
        }

        if status == StatusCode::TOO_MANY_REQUESTS {
            let retry_note = retry_after
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .map(|v| format!(" (retry after {}s)", v))
                .unwrap_or_default();
            return if message.is_empty() {
                CliError::Api(format!("Rate limited (HTTP 429){}", retry_note))
            } else {
                CliError::Api(format!(
                    "Rate limited (HTTP 429){}: {}",
                    retry_note, message
                ))
            };
        }

        if matches!(
            status,
            StatusCode::BAD_GATEWAY | StatusCode::SERVICE_UNAVAILABLE | StatusCode::GATEWAY_TIMEOUT
        ) {
            return if message.is_empty() {
                CliError::Api(format!(
                    "Upstream service unavailable ({}). Please try again shortly.",
                    status
                ))
            } else {
                CliError::Api(format!(
                    "Upstream service unavailable ({}): {}",
                    status, message
                ))
            };
        }

        if message.is_empty() {
            CliError::Api(format!("API Error {}", status))
        } else {
            CliError::Api(format!("API Error {}: {}", status, message))
        }
    }

    fn parse_non_json_error(status: StatusCode, body: &str, retry_after: Option<&str>) -> CliError {
        let snippet = sanitize_error_body_snippet(body);
        if status == StatusCode::UNAUTHORIZED && !snippet.is_empty() {
            return Self::auth_error_with_hint(format!("Authentication failed: {}", snippet));
        }
        Self::classify_status_error(status, &snippet, retry_after)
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
        let retry_after = extract_retry_after(&response);
        let text = response.text().await?;

        if text.trim().is_empty() {
            if !status.is_success() {
                return Err(Self::parse_non_json_error(
                    status,
                    "",
                    retry_after.as_deref(),
                ));
            }
            return Err(CliError::Api(format!(
                "API returned an empty response body with status {}",
                status
            )));
        }

        match serde_json::from_str::<Value>(&text) {
            Ok(value) => Self::decode_value(status, value, &text),
            Err(_) if !status.is_success() => Err(Self::parse_non_json_error(
                status,
                &text,
                retry_after.as_deref(),
            )),
            Err(err) => Err(CliError::Api(format!(
                "Failed to parse API response JSON: {}",
                err
            ))),
        }
    }

    async fn decode_empty_response(response: Response) -> Result<()> {
        let status = response.status();
        let retry_after = extract_retry_after(&response);
        let text = response.text().await?;

        if text.trim().is_empty() {
            return if status.is_success() {
                Ok(())
            } else {
                Err(Self::parse_non_json_error(
                    status,
                    "",
                    retry_after.as_deref(),
                ))
            };
        }

        let value: Value = match serde_json::from_str(&text) {
            Ok(val) => val,
            Err(_) if !status.is_success() => {
                return Err(Self::parse_non_json_error(
                    status,
                    &text,
                    retry_after.as_deref(),
                ));
            }
            Err(err) => {
                return Err(CliError::Api(format!(
                    "Failed to parse API response JSON: {}",
                    err
                )));
            }
        };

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
        let response = self.request(Method::GET, path)?.send().await?;
        tracing::debug!(
            path = sanitize_path_for_log(path),
            status = %response.status(),
            "received api response"
        );
        Self::decode_json_response(response).await
    }

    pub async fn get_bytes(&self, path: &str) -> Result<Vec<u8>> {
        let response = self
            .request(Method::GET, path)?
            .timeout(DEFAULT_TRANSFER_TIMEOUT)
            .send()
            .await?;
        let status = response.status();
        let retry_after = extract_retry_after(&response);
        tracing::debug!(
            path = sanitize_path_for_log(path),
            status = %status,
            "received binary api response"
        );
        if status.is_success() {
            return Ok(response.bytes().await?.to_vec());
        }

        let text = response.text().await?;
        if let Ok(value) = serde_json::from_str::<Value>(&text) {
            return Err(Self::parse_error_value(status, &value, &text));
        }
        Err(Self::parse_non_json_error(
            status,
            &text,
            retry_after.as_deref(),
        ))
    }

    pub async fn post<T: DeserializeOwned, B: Serialize>(&self, path: &str, body: &B) -> Result<T> {
        let response = self.request(Method::POST, path)?.json(body).send().await?;
        tracing::debug!(
            path = sanitize_path_for_log(path),
            status = %response.status(),
            "received api response"
        );
        Self::decode_json_response(response).await
    }

    pub async fn post_raw<B: Serialize>(
        &self,
        path: &str,
        body: &B,
    ) -> Result<(StatusCode, Value)> {
        let response = self.request(Method::POST, path)?.json(body).send().await?;
        let status = response.status();
        let retry_after = extract_retry_after(&response);
        let text = response.text().await?;
        tracing::debug!(
            path = sanitize_path_for_log(path),
            status = %status,
            "received raw api response"
        );

        if text.trim().is_empty() {
            if !status.is_success() {
                return Err(Self::parse_non_json_error(
                    status,
                    "",
                    retry_after.as_deref(),
                ));
            }
            return Err(CliError::Api(format!(
                "API returned an empty response body with status {}",
                status
            )));
        }

        match serde_json::from_str::<Value>(&text) {
            Ok(value) => Ok((status, value)),
            Err(_) if !status.is_success() => Err(Self::parse_non_json_error(
                status,
                &text,
                retry_after.as_deref(),
            )),
            Err(err) => Err(CliError::Api(format!(
                "Failed to parse API response JSON: {}",
                err
            ))),
        }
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
        let mut req = self.request(Method::POST, path)?.json(body);
        for (name, value) in headers {
            if name.trim().is_empty()
                || name.contains('\r')
                || name.contains('\n')
                || value.contains('\r')
                || value.contains('\n')
            {
                return Err(CliError::Config(
                    "Request header name or value contains invalid characters".to_string(),
                ));
            }
            req = req.header(*name, *value);
        }
        let response = req.send().await?;
        tracing::debug!(
            path = sanitize_path_for_log(path),
            status = %response.status(),
            "received api response"
        );
        Self::decode_json_response(response).await
    }

    pub async fn post_multipart<T: DeserializeOwned>(&self, path: &str, form: Form) -> Result<T> {
        let response = self
            .request(Method::POST, path)?
            .timeout(DEFAULT_TRANSFER_TIMEOUT)
            .multipart(form)
            .send()
            .await?;
        tracing::debug!(
            path = sanitize_path_for_log(path),
            status = %response.status(),
            "received multipart api response"
        );
        Self::decode_json_response(response).await
    }

    pub async fn put<T: DeserializeOwned, B: Serialize>(&self, path: &str, body: &B) -> Result<T> {
        let response = self.request(Method::PUT, path)?.json(body).send().await?;
        tracing::debug!(
            path = sanitize_path_for_log(path),
            status = %response.status(),
            "received api response"
        );
        Self::decode_json_response(response).await
    }

    pub async fn delete(&self, path: &str) -> Result<()> {
        let response = self.request(Method::DELETE, path)?.send().await?;
        tracing::debug!(
            path = sanitize_path_for_log(path),
            status = %response.status(),
            "received api response"
        );
        Self::decode_empty_response(response).await
    }

    pub async fn delete_json<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        let response = self.request(Method::DELETE, path)?.send().await?;
        tracing::debug!(
            path = sanitize_path_for_log(path),
            status = %response.status(),
            "received api response"
        );
        Self::decode_json_response(response).await
    }

    pub async fn post_connect_json<T: DeserializeOwned, B: Serialize>(
        &self,
        path: &str,
        body: &B,
    ) -> Result<T> {
        let response = self
            .request(Method::POST, path)?
            .header("Content-Type", "application/json")
            .header("Connect-Protocol-Version", "1")
            .json(body)
            .send()
            .await?;
        let status = response.status();
        let retry_after = extract_retry_after(&response);
        let text = response.text().await?;
        tracing::debug!(
            path = sanitize_path_for_log(path),
            status = %status,
            "received connect-rpc response"
        );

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
                return Err(Self::auth_error_with_hint(redact_secrets(message)));
            }
            if status == StatusCode::FORBIDDEN || code == "permission_denied" {
                return Err(CliError::Forbidden(format!(
                    "Permission denied: {}",
                    redact_secrets(message)
                )));
            }
            if status == StatusCode::NOT_FOUND || code == "not_found" {
                return Err(CliError::NotFound(format!(
                    "Not found: {}",
                    redact_secrets(message)
                )));
            }
            return Err(CliError::Api(format!(
                "RPC Error {}: {}",
                status,
                redact_secrets(message)
            )));
        }

        let snippet = sanitize_error_body_snippet(&text);
        if status == StatusCode::UNAUTHORIZED {
            return Err(Self::auth_error_with_hint(if snippet.is_empty() {
                "RPC authentication failed (HTTP 401)".to_string()
            } else {
                format!("Authentication failed: {}", snippet)
            }));
        }
        if status == StatusCode::FORBIDDEN {
            return Err(CliError::Forbidden(if snippet.is_empty() {
                "RPC request forbidden (HTTP 403)".to_string()
            } else {
                format!("Permission denied: {}", snippet)
            }));
        }
        if status == StatusCode::NOT_FOUND {
            return Err(CliError::NotFound(if snippet.is_empty() {
                "RPC endpoint or resource not found (HTTP 404)".to_string()
            } else {
                format!("Not found: {}", snippet)
            }));
        }
        if status == StatusCode::TOO_MANY_REQUESTS {
            return Err(Self::parse_non_json_error(
                status,
                &text,
                retry_after.as_deref(),
            ));
        }

        if snippet.is_empty() {
            Err(CliError::Api(format!("RPC Error {}", status)))
        } else {
            Err(CliError::Api(format!("RPC Error {}: {}", status, snippet)))
        }
    }
}

pub(crate) fn validate_redirect_target(
    initial: &Url,
    target: &Url,
    previous_count: usize,
) -> std::result::Result<(), &'static str> {
    if previous_count >= MAX_REDIRECTS {
        return Err("too many redirects");
    }

    if initial.scheme().eq_ignore_ascii_case("https")
        && !target.scheme().eq_ignore_ascii_case("https")
    {
        return Err("refusing insecure redirect downgrade from https to http");
    }

    if !same_origin(initial, target) {
        return Err("refusing cross-origin redirect to prevent credential leakage");
    }

    Ok(())
}

fn same_origin(left: &Url, right: &Url) -> bool {
    left.scheme().eq_ignore_ascii_case(right.scheme())
        && left
            .host_str()
            .zip(right.host_str())
            .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b))
        && left.port_or_known_default() == right.port_or_known_default()
}

fn validate_relative_path(path: &str) -> Result<()> {
    if !path.starts_with('/') || path.starts_with("//") {
        return Err(CliError::Config(format!(
            "Invalid request path '{}': path must start with a single '/'",
            sanitize_path_for_log(path)
        )));
    }
    if path.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return Err(CliError::Config(
            "Invalid request path: contains control characters".to_string(),
        ));
    }
    Ok(())
}

fn sanitize_path_for_log(path: &str) -> &str {
    path.split('?').next().unwrap_or(path)
}

fn extract_retry_after(response: &Response) -> Option<String> {
    response
        .headers()
        .get(RETRY_AFTER)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

fn sanitize_error_body_snippet(body: &str) -> String {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return String::new();
    }

    let cleaned = if trimmed.starts_with('<') {
        strip_html_tags(trimmed)
    } else {
        trimmed.to_string()
    };

    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let redacted = redact_secrets(&collapsed);
    if redacted.chars().count() > MAX_ERROR_SNIPPET_LEN {
        let prefix: String = redacted.chars().take(MAX_ERROR_SNIPPET_LEN - 3).collect();
        format!("{}...", prefix)
    } else {
        redacted
    }
}

fn strip_html_tags(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_tag = false;
    for ch in input.chars() {
        match ch {
            '<' => {
                in_tag = true;
                out.push(' ');
            }
            '>' => {
                in_tag = false;
            }
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out
}

fn percent_encode_path_segment(segment: &str) -> String {
    if segment == "." {
        return "%2E".to_string();
    }
    if segment == ".." {
        return "%2E%2E".to_string();
    }

    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut encoded = String::with_capacity(segment.len());
    for &byte in segment.as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            encoded.push(byte as char);
        } else {
            encoded.push('%');
            encoded.push(HEX[(byte >> 4) as usize] as char);
            encoded.push(HEX[(byte & 0x0f) as usize] as char);
        }
    }
    encoded
}

#[cfg(test)]
#[path = "api.tests.rs"]
mod tests;
