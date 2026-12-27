use crate::config::{AuthKind, Config};
use crate::error::{redact_secrets, CliError, Result};
use crate::types::{ApiErrorEnvelope, PaginatedResponse, PaginationMeta};
use flate2::read::GzDecoder;
use reqwest::header::RETRY_AFTER;
use reqwest::multipart::Form;
use reqwest::redirect::Policy;
use reqwest::{Client, Method, Response, StatusCode, Url};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::VecDeque;
use std::fmt;
use std::io::Read;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tempfile::{NamedTempFile, TempPath};
use tokio::io::AsyncWriteExt;

const DEFAULT_CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const DEFAULT_REQUEST_TIMEOUT: Duration = Duration::from_secs(120);
const DEFAULT_TRANSFER_TIMEOUT: Duration = Duration::from_secs(300);
const DEFAULT_POOL_IDLE_TIMEOUT: Duration = Duration::from_secs(60);
const DEFAULT_TCP_KEEPALIVE: Duration = Duration::from_secs(30);
const DEFAULT_MAX_RETRIES: usize = 2;
const DEFAULT_RETRY_BASE_DELAY: Duration = Duration::from_millis(150);
const DEFAULT_RETRY_MAX_DELAY: Duration = Duration::from_secs(2);
const MAX_REDIRECTS: usize = 5;
const MAX_ERROR_SNIPPET_LEN: usize = 240;

pub const DEFAULT_MAX_DOWNLOAD_BYTES: u64 = 4 * 1024 * 1024 * 1024;
pub const MAX_PANEL_EXPORT_BYTES: u64 = 512 * 1024 * 1024;
pub const DEFAULT_MAX_API_JSON_BYTES: usize = 32 * 1024 * 1024;
pub const MAX_ERROR_BODY_BYTES: usize = 256 * 1024;

pub(crate) fn check_bounded_chunk_append(
    current_len: usize,
    chunk_len: usize,
    max_bytes: usize,
) -> Result<usize> {
    let next = current_len.saturating_add(chunk_len);
    if next > max_bytes {
        return Err(CliError::Api(format!(
            "HTTP response body exceeds maximum allowed size ({} bytes)",
            max_bytes
        )));
    }
    Ok(next)
}

pub(crate) async fn read_response_bytes_bounded(
    mut response: Response,
    max_bytes: usize,
) -> Result<Vec<u8>> {
    if let Some(content_length) = response.content_length() {
        if content_length > max_bytes as u64 {
            return Err(CliError::Api(format!(
                "HTTP response body exceeds maximum allowed size ({} bytes)",
                max_bytes
            )));
        }
    }

    let mut buf = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        check_bounded_chunk_append(buf.len(), chunk.len(), max_bytes)?;
        buf.extend_from_slice(&chunk);
    }
    Ok(buf)
}

pub(crate) async fn read_response_text_bounded(
    response: Response,
    max_bytes: usize,
) -> Result<String> {
    let bytes = read_response_bytes_bounded(response, max_bytes).await?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

#[cfg(test)]
pub(crate) async fn read_async_bytes_bounded<R: tokio::io::AsyncRead + Unpin>(
    mut reader: R,
    max_bytes: usize,
) -> Result<Vec<u8>> {
    use tokio::io::AsyncReadExt;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        let n = reader.read(&mut chunk).await?;
        if n == 0 {
            break;
        }
        check_bounded_chunk_append(buf.len(), n, max_bytes)?;
        buf.extend_from_slice(&chunk[..n]);
    }
    Ok(buf)
}

pub const CONNECT_FLAG_COMPRESSED: u8 = 0x01;
pub const CONNECT_FLAG_END_STREAM: u8 = 0x02;
pub const MAX_CONNECT_FRAME_BYTES: usize = 4 * 1024 * 1024;
const CONNECT_ENVELOPE_HEADER_LEN: usize = 5;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectFrame {
    Message(Vec<u8>),
    EndStream,
}

#[derive(Debug, Deserialize)]
struct ConnectEndStreamEnvelope {
    error: Option<ConnectWireError>,
}

#[derive(Debug, Deserialize)]
struct ConnectWireError {
    code: Option<String>,
    message: Option<String>,
}

pub fn encode_connect_frame<B: Serialize>(body: &B) -> Result<Vec<u8>> {
    let payload = serde_json::to_vec(body)?;
    if payload.len() > MAX_CONNECT_FRAME_BYTES {
        return Err(CliError::Config(format!(
            "Connect request frame exceeds maximum allowed size ({} bytes)",
            MAX_CONNECT_FRAME_BYTES
        )));
    }
    let len = u32::try_from(payload.len()).map_err(|_| {
        CliError::Config("Connect request frame exceeds 32-bit length prefix".to_string())
    })?;
    let mut out = Vec::with_capacity(CONNECT_ENVELOPE_HEADER_LEN + payload.len());
    out.push(0x00);
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(&payload);
    Ok(out)
}

pub struct ConnectFrameDecoder {
    buffer: Vec<u8>,
    max_frame_bytes: usize,
    gzip_allowed: bool,
    end_stream_seen: bool,
}

impl ConnectFrameDecoder {
    pub fn new(max_frame_bytes: usize, gzip_allowed: bool) -> Self {
        Self {
            buffer: Vec::new(),
            max_frame_bytes,
            gzip_allowed,
            end_stream_seen: false,
        }
    }

    pub fn push(&mut self, chunk: &[u8]) {
        self.buffer.extend_from_slice(chunk);
    }

    pub fn has_pending_bytes(&self) -> bool {
        !self.buffer.is_empty()
    }

    pub fn is_ended(&self) -> bool {
        self.end_stream_seen
    }

    pub fn next_frame(&mut self) -> Result<Option<ConnectFrame>> {
        if self.end_stream_seen || self.buffer.len() < CONNECT_ENVELOPE_HEADER_LEN {
            return Ok(None);
        }

        let flags = self.buffer[0];
        let payload_len = u32::from_be_bytes([
            self.buffer[1],
            self.buffer[2],
            self.buffer[3],
            self.buffer[4],
        ]) as usize;

        if payload_len > self.max_frame_bytes {
            return Err(CliError::Api(format!(
                "Connect stream frame exceeds maximum allowed size ({} bytes)",
                self.max_frame_bytes
            )));
        }

        let total_len = CONNECT_ENVELOPE_HEADER_LEN + payload_len;
        if self.buffer.len() < total_len {
            return Ok(None);
        }

        let raw_payload = self.buffer[CONNECT_ENVELOPE_HEADER_LEN..total_len].to_vec();
        self.buffer.drain(..total_len);

        let payload = if (flags & CONNECT_FLAG_COMPRESSED) != 0 {
            if !self.gzip_allowed {
                return Err(CliError::Api(
                    "Connect stream used unsupported compressed frame encoding".to_string(),
                ));
            }
            decompress_gzip_bounded(&raw_payload, self.max_frame_bytes)?
        } else {
            raw_payload
        };

        if (flags & CONNECT_FLAG_END_STREAM) != 0 {
            self.end_stream_seen = true;
            return parse_connect_end_stream(&payload).map(|()| Some(ConnectFrame::EndStream));
        }

        Ok(Some(ConnectFrame::Message(payload)))
    }
}

fn decompress_gzip_bounded(data: &[u8], max_bytes: usize) -> Result<Vec<u8>> {
    let decoder = GzDecoder::new(data);
    let mut out = Vec::new();
    let limit = (max_bytes as u64).saturating_add(1);
    decoder
        .take(limit)
        .read_to_end(&mut out)
        .map_err(|err| CliError::Api(format!("Failed to decompress Connect frame: {}", err)))?;
    if out.len() > max_bytes {
        return Err(CliError::Api(format!(
            "Decompressed Connect frame exceeds maximum allowed size ({} bytes)",
            max_bytes
        )));
    }
    Ok(out)
}

fn map_connect_code_error(code: &str, raw_message: &str) -> CliError {
    let message = redact_secrets(raw_message.trim());
    match code {
        "unauthenticated" => ApiClient::auth_error_with_hint(message),
        "permission_denied" => CliError::Forbidden(if message.is_empty() {
            "Permission denied".to_string()
        } else {
            format!("Permission denied: {}", message)
        }),
        "not_found" => CliError::NotFound(if message.is_empty() {
            "Not found".to_string()
        } else {
            format!("Not found: {}", message)
        }),
        "invalid_argument" => CliError::Config(if message.is_empty() {
            "Invalid RPC argument".to_string()
        } else {
            message
        }),
        "unavailable" | "deadline_exceeded" => CliError::Network(if message.is_empty() {
            format!("RPC stream {}", code)
        } else {
            message
        }),
        _ => {
            if message.is_empty() {
                CliError::Api(format!("RPC Error ({})", code))
            } else if code.is_empty() {
                CliError::Api(format!("RPC Error: {}", message))
            } else {
                CliError::Api(format!("RPC Error ({}): {}", code, message))
            }
        }
    }
}

fn parse_connect_end_stream(payload: &[u8]) -> Result<()> {
    if payload.is_empty() || payload.iter().all(u8::is_ascii_whitespace) {
        return Ok(());
    }
    let envelope: ConnectEndStreamEnvelope = serde_json::from_slice(payload).map_err(|err| {
        CliError::Api(format!(
            "Failed to decode Connect end-of-stream envelope: {}",
            err
        ))
    })?;
    if let Some(err) = envelope.error {
        let code = err.code.as_deref().unwrap_or_default();
        let message = err.message.as_deref().unwrap_or_default();
        return Err(map_connect_code_error(code, message));
    }
    Ok(())
}

pub struct ConnectStream {
    response: Response,
    decoder: ConnectFrameDecoder,
    queued: VecDeque<ConnectFrame>,
    eof: bool,
}

impl ConnectStream {
    fn new(response: Response, gzip_allowed: bool) -> Self {
        Self {
            response,
            decoder: ConnectFrameDecoder::new(MAX_CONNECT_FRAME_BYTES, gzip_allowed),
            queued: VecDeque::new(),
            eof: false,
        }
    }

    pub async fn next_message<T: DeserializeOwned>(&mut self) -> Result<Option<T>> {
        loop {
            if let Some(frame) = self.queued.pop_front() {
                return match frame {
                    ConnectFrame::EndStream => {
                        self.eof = true;
                        Ok(None)
                    }
                    ConnectFrame::Message(payload) => {
                        let decoded = serde_json::from_slice(&payload).map_err(|err| {
                            CliError::Api(format!(
                                "Failed to decode Connect stream message: {}",
                                err
                            ))
                        })?;
                        Ok(Some(decoded))
                    }
                };
            }

            if self.eof || self.decoder.is_ended() {
                return Ok(None);
            }

            match self.response.chunk().await? {
                Some(chunk) => {
                    self.decoder.push(&chunk);
                    while let Some(frame) = self.decoder.next_frame()? {
                        self.queued.push_back(frame);
                    }
                }
                None => {
                    self.eof = true;
                    if self.decoder.has_pending_bytes() {
                        return Err(CliError::Network(
                            "Connect stream closed unexpectedly with a truncated frame".to_string(),
                        ));
                    }
                    return Ok(None);
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct RetryPolicy {
    pub max_retries: usize,
    pub base_delay: Duration,
    pub max_delay: Duration,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            max_retries: DEFAULT_MAX_RETRIES,
            base_delay: DEFAULT_RETRY_BASE_DELAY,
            max_delay: DEFAULT_RETRY_MAX_DELAY,
        }
    }
}

pub struct ApiClient {
    client: std::result::Result<Client, String>,
    streaming_client: std::result::Result<Client, String>,
    config: Config,
    retry_policy: RetryPolicy,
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
        let _ = Config::normalize_host_url_with_policy(&config.host, config.allow_insecure_http)?;
        let client = Self::build_client(DEFAULT_CONNECT_TIMEOUT, DEFAULT_REQUEST_TIMEOUT)
            .map_err(CliError::Config)?;
        let streaming_client =
            Self::build_streaming_client(DEFAULT_CONNECT_TIMEOUT).map_err(CliError::Config)?;
        Ok(Self {
            client: Ok(client),
            streaming_client: Ok(streaming_client),
            config,
            retry_policy: RetryPolicy::default(),
        })
    }

    pub(crate) fn with_timeouts(
        config: Config,
        connect_timeout: Duration,
        request_timeout: Duration,
    ) -> Self {
        let client = Self::build_client(connect_timeout, request_timeout);
        let streaming_client = Self::build_streaming_client(connect_timeout);
        Self {
            client,
            streaming_client,
            config,
            retry_policy: RetryPolicy::default(),
        }
    }

    #[cfg(test)]
    pub(crate) fn with_retry_policy(mut self, retry_policy: RetryPolicy) -> Self {
        self.retry_policy = retry_policy;
        self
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

    fn build_streaming_client(connect_timeout: Duration) -> std::result::Result<Client, String> {
        Client::builder()
            .connect_timeout(connect_timeout)
            .pool_idle_timeout(DEFAULT_POOL_IDLE_TIMEOUT)
            .tcp_keepalive(DEFAULT_TCP_KEEPALIVE)
            .redirect(Self::safe_redirect_policy())
            .user_agent(format!("aelion-cli/{}", crate::VERSION))
            .build()
            .map_err(|err| format!("Failed to build streaming HTTP client: {}", err))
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
        let normalized_host = Config::normalize_host_url_with_policy(
            &self.config.host,
            self.config.allow_insecure_http,
        )?;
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

    fn request_with_client(
        &self,
        client: &Client,
        method: Method,
        path: &str,
    ) -> Result<reqwest::RequestBuilder> {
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

    fn request(&self, method: Method, path: &str) -> Result<reqwest::RequestBuilder> {
        let client = self
            .client
            .as_ref()
            .map_err(|err| CliError::Config(err.clone()))?;
        self.request_with_client(client, method, path)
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

    #[cfg(test)]
    fn decode_value<T: DeserializeOwned>(
        status: StatusCode,
        value: Value,
        fallback_body: &str,
    ) -> Result<T> {
        Self::decode_paginated_value(status, value, fallback_body).map(|resp| resp.data)
    }

    fn decode_paginated_value<T: DeserializeOwned>(
        status: StatusCode,
        value: Value,
        fallback_body: &str,
    ) -> Result<PaginatedResponse<T>> {
        if let Some(success) = value.get("success").and_then(|entry| entry.as_bool()) {
            if success {
                let data = value.get("data").cloned().unwrap_or(Value::Null);
                let parsed: T = serde_json::from_value(data).map_err(|err| {
                    CliError::Api(format!("Failed to decode API response data: {}", err))
                })?;
                let pagination = value
                    .get("pagination")
                    .filter(|entry| !entry.is_null())
                    .and_then(|entry| serde_json::from_value::<PaginationMeta>(entry.clone()).ok());
                return Ok(PaginatedResponse {
                    data: parsed,
                    pagination,
                });
            }

            return Err(Self::parse_error_value(status, &value, fallback_body));
        }

        if status.is_success() {
            let parsed: T = serde_json::from_value(value)
                .map_err(|err| CliError::Api(format!("Failed to decode API response: {}", err)))?;
            return Ok(PaginatedResponse {
                data: parsed,
                pagination: None,
            });
        }

        Err(Self::parse_error_value(status, &value, fallback_body))
    }

    async fn decode_json_response<T: DeserializeOwned>(response: Response) -> Result<T> {
        Self::decode_json_response_with_limit(response, DEFAULT_MAX_API_JSON_BYTES).await
    }

    async fn decode_json_response_with_limit<T: DeserializeOwned>(
        response: Response,
        max_bytes: usize,
    ) -> Result<T> {
        Self::decode_paginated_json_response_with_limit(response, max_bytes)
            .await
            .map(|resp| resp.data)
    }

    async fn decode_paginated_json_response<T: DeserializeOwned>(
        response: Response,
    ) -> Result<PaginatedResponse<T>> {
        Self::decode_paginated_json_response_with_limit(response, DEFAULT_MAX_API_JSON_BYTES).await
    }

    async fn decode_paginated_json_response_with_limit<T: DeserializeOwned>(
        response: Response,
        max_bytes: usize,
    ) -> Result<PaginatedResponse<T>> {
        let status = response.status();
        let retry_after = extract_retry_after(&response);
        let limit = if status.is_success() {
            max_bytes
        } else {
            MAX_ERROR_BODY_BYTES.min(max_bytes.max(MAX_ERROR_BODY_BYTES))
        };
        let text = read_response_text_bounded(response, limit).await?;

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
            Ok(value) => Self::decode_paginated_value(status, value, &text),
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
        let limit = if status.is_success() {
            DEFAULT_MAX_API_JSON_BYTES
        } else {
            MAX_ERROR_BODY_BYTES
        };
        let text = read_response_text_bounded(response, limit).await?;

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

    async fn send_request(
        &self,
        method: Method,
        path: &str,
        timeout_override: Option<Duration>,
    ) -> Result<Response> {
        let max_retries = if is_retryable_method(&method) {
            self.retry_policy.max_retries
        } else {
            0
        };

        let mut attempt = 0usize;
        loop {
            let mut req = self.request(method.clone(), path)?;
            if let Some(timeout) = timeout_override {
                req = req.timeout(timeout);
            }

            match req.send().await {
                Ok(response) => {
                    let status = response.status();
                    if attempt < max_retries && is_retryable_status(status) {
                        let retry_after = extract_retry_after(&response);
                        let delay =
                            compute_retry_delay(self.retry_policy, attempt, retry_after.as_deref());
                        tracing::warn!(
                            method = %method,
                            path = sanitize_path_for_log(path),
                            status = %status,
                            attempt = attempt + 1,
                            max_retries = max_retries,
                            delay_ms = delay.as_millis() as u64,
                            "transient upstream status; retrying idempotent request"
                        );
                        drop(response);
                        tokio::time::sleep(delay).await;
                        attempt += 1;
                        continue;
                    }
                    return Ok(response);
                }
                Err(err) => {
                    if attempt < max_retries && is_retryable_transport_error(&err) {
                        let delay = compute_retry_delay(self.retry_policy, attempt, None);
                        tracing::warn!(
                            method = %method,
                            path = sanitize_path_for_log(path),
                            attempt = attempt + 1,
                            max_retries = max_retries,
                            delay_ms = delay.as_millis() as u64,
                            error = %redact_secrets(&err.to_string()),
                            "transient transport error; retrying idempotent request"
                        );
                        tokio::time::sleep(delay).await;
                        attempt += 1;
                        continue;
                    }
                    return Err(CliError::from(err));
                }
            }
        }
    }

    pub async fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        self.get_with_limit(path, DEFAULT_MAX_API_JSON_BYTES).await
    }

    pub async fn get_with_limit<T: DeserializeOwned>(
        &self,
        path: &str,
        max_bytes: usize,
    ) -> Result<T> {
        let response = self.send_request(Method::GET, path, None).await?;
        tracing::debug!(
            path = sanitize_path_for_log(path),
            status = %response.status(),
            "received api response"
        );
        Self::decode_json_response_with_limit(response, max_bytes).await
    }

    pub async fn get_paginated<T: DeserializeOwned>(
        &self,
        path: &str,
    ) -> Result<PaginatedResponse<T>> {
        let response = self.send_request(Method::GET, path, None).await?;
        tracing::debug!(
            path = sanitize_path_for_log(path),
            status = %response.status(),
            "received paginated api response"
        );
        Self::decode_paginated_json_response(response).await
    }

    #[cfg(test)]
    pub(crate) async fn head(&self, path: &str) -> Result<StatusCode> {
        let response = self.send_request(Method::HEAD, path, None).await?;
        let status = response.status();
        let retry_after = extract_retry_after(&response);
        if status.is_success() {
            return Ok(status);
        }
        Err(Self::classify_status_error(
            status,
            "",
            retry_after.as_deref(),
        ))
    }

    pub async fn download_to_open_temp_file(
        &self,
        path: &str,
        dir: &Path,
        max_bytes: u64,
    ) -> Result<(NamedTempFile, u64)> {
        let mut response = self
            .send_request(Method::GET, path, Some(DEFAULT_TRANSFER_TIMEOUT))
            .await?;
        let status = response.status();
        let retry_after = extract_retry_after(&response);
        let safe_path = sanitize_path_for_log(path);
        tracing::debug!(
            path = safe_path,
            status = %status,
            "received streaming api response"
        );

        if !status.is_success() {
            let text = read_response_text_bounded(response, MAX_ERROR_BODY_BYTES).await?;
            if let Ok(value) = serde_json::from_str::<Value>(&text) {
                return Err(Self::parse_error_value(status, &value, &text));
            }
            return Err(Self::parse_non_json_error(
                status,
                &text,
                retry_after.as_deref(),
            ));
        }

        if let Some(content_length) = response.content_length() {
            checked_download_size(0, content_length, max_bytes, safe_path)?;
        }

        std::fs::create_dir_all(dir)?;
        let temp = NamedTempFile::new_in(dir)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(temp.path(), std::fs::Permissions::from_mode(0o600))?;
        }
        let (std_file, temp_path) = temp.into_parts();

        let (std_file, written) = {
            let mut file = tokio::fs::File::from_std(std_file);
            let mut total: u64 = 0;
            while let Some(chunk) = response.chunk().await? {
                total = checked_download_size(total, chunk.len() as u64, max_bytes, safe_path)?;
                file.write_all(&chunk).await?;
            }
            file.flush().await?;
            file.sync_all().await?;
            (file.into_std().await, total)
        };

        let mut named = NamedTempFile::from_parts(std_file, temp_path);
        std::io::Seek::seek(named.as_file_mut(), std::io::SeekFrom::Start(0))?;
        Ok((named, written))
    }

    pub async fn download_to_temp_file(
        &self,
        path: &str,
        dir: &Path,
        max_bytes: u64,
    ) -> Result<(TempPath, u64)> {
        let (named, written) = self
            .download_to_open_temp_file(path, dir, max_bytes)
            .await?;
        Ok((named.into_temp_path(), written))
    }

    pub async fn download_to_path(&self, path: &str, dest: &Path, max_bytes: u64) -> Result<u64> {
        let parent = match dest.parent() {
            Some(dir) if !dir.as_os_str().is_empty() => dir,
            _ => Path::new("."),
        };
        let (temp_path, written) = self.download_to_temp_file(path, parent, max_bytes).await?;
        temp_path.persist(dest).map_err(|err| {
            CliError::Config(format!(
                "Failed to finalize download to '{}': {}",
                dest.display(),
                err.error
            ))
        })?;
        Ok(written)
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
        let limit = if status.is_success() {
            DEFAULT_MAX_API_JSON_BYTES
        } else {
            MAX_ERROR_BODY_BYTES
        };
        let text = read_response_text_bounded(response, limit).await?;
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

    fn parse_connect_http_error(
        status: StatusCode,
        text: &str,
        retry_after: Option<&str>,
    ) -> CliError {
        if let Ok(value) = serde_json::from_str::<Value>(text) {
            let code = value
                .get("code")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            let message = value
                .get("message")
                .and_then(|v| v.as_str())
                .unwrap_or_else(|| text.trim());

            if status == StatusCode::UNAUTHORIZED || code == "unauthenticated" {
                return Self::auth_error_with_hint(redact_secrets(message));
            }
            if status == StatusCode::FORBIDDEN || code == "permission_denied" {
                return CliError::Forbidden(format!(
                    "Permission denied: {}",
                    redact_secrets(message)
                ));
            }
            if status == StatusCode::NOT_FOUND || code == "not_found" {
                return CliError::NotFound(format!("Not found: {}", redact_secrets(message)));
            }
            return CliError::Api(format!("RPC Error {}: {}", status, redact_secrets(message)));
        }

        let snippet = sanitize_error_body_snippet(text);
        if status == StatusCode::UNAUTHORIZED {
            return Self::auth_error_with_hint(if snippet.is_empty() {
                "RPC authentication failed (HTTP 401)".to_string()
            } else {
                format!("Authentication failed: {}", snippet)
            });
        }
        if status == StatusCode::FORBIDDEN {
            return CliError::Forbidden(if snippet.is_empty() {
                "RPC request forbidden (HTTP 403)".to_string()
            } else {
                format!("Permission denied: {}", snippet)
            });
        }
        if status == StatusCode::NOT_FOUND {
            return CliError::NotFound(if snippet.is_empty() {
                "RPC endpoint or resource not found (HTTP 404)".to_string()
            } else {
                format!("Not found: {}", snippet)
            });
        }
        if status == StatusCode::TOO_MANY_REQUESTS {
            return Self::parse_non_json_error(status, text, retry_after);
        }

        if snippet.is_empty() {
            CliError::Api(format!("RPC Error {}", status))
        } else {
            CliError::Api(format!("RPC Error {}: {}", status, snippet))
        }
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
        let limit = if status.is_success() {
            DEFAULT_MAX_API_JSON_BYTES
        } else {
            MAX_ERROR_BODY_BYTES
        };
        let text = read_response_text_bounded(response, limit).await?;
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

        Err(Self::parse_connect_http_error(
            status,
            &text,
            retry_after.as_deref(),
        ))
    }

    pub async fn open_connect_stream<B: Serialize>(
        &self,
        path: &str,
        body: &B,
    ) -> Result<ConnectStream> {
        let client = self
            .streaming_client
            .as_ref()
            .map_err(|err| CliError::Config(err.clone()))?;
        let framed_body = encode_connect_frame(body)?;
        let response = self
            .request_with_client(client, Method::POST, path)?
            .header("Content-Type", "application/connect+json")
            .header("Accept", "application/connect+json")
            .header("Connect-Protocol-Version", "1")
            .header("Connect-Accept-Encoding", "gzip")
            .body(framed_body)
            .send()
            .await?;
        let status = response.status();
        tracing::debug!(
            path = sanitize_path_for_log(path),
            status = %status,
            "opened connect-rpc stream"
        );

        if !status.is_success() {
            let retry_after = extract_retry_after(&response);
            let text = read_response_text_bounded(response, MAX_ERROR_BODY_BYTES).await?;
            return Err(Self::parse_connect_http_error(
                status,
                &text,
                retry_after.as_deref(),
            ));
        }

        let content_encoding = response
            .headers()
            .get("connect-content-encoding")
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
            .unwrap_or_default()
            .to_ascii_lowercase();
        let gzip_allowed = match content_encoding.as_str() {
            "" | "identity" | "gzip" => true,
            other => {
                return Err(CliError::Api(format!(
                    "Unsupported Connect stream encoding '{}'",
                    other
                )));
            }
        };

        Ok(ConnectStream::new(response, gzip_allowed))
    }

    pub async fn post_mcp_raw(&self, body: &str, session_id: Option<&str>) -> Result<Response> {
        let client = self
            .streaming_client
            .as_ref()
            .map_err(|err| CliError::Config(err.clone()))?;
        let mut req = self
            .request_with_client(client, Method::POST, "/mcp")?
            .header("Content-Type", "application/json")
            .header("Accept", "application/json, text/event-stream");
        if let Some(sid) = session_id.map(str::trim).filter(|s| !s.is_empty()) {
            if sid.contains('\r') || sid.contains('\n') {
                return Err(CliError::Config(
                    "Mcp-Session-Id header contains invalid control characters".to_string(),
                ));
            }
            req = req.header("Mcp-Session-Id", sid);
        }
        let response = req.body(body.to_string()).send().await?;
        tracing::debug!(
            path = "/mcp",
            status = %response.status(),
            "received remote mcp response"
        );
        Ok(response)
    }
}

pub(crate) fn is_retryable_method(method: &Method) -> bool {
    matches!(*method, Method::GET | Method::HEAD)
}

pub(crate) fn is_retryable_status(status: StatusCode) -> bool {
    matches!(
        status,
        StatusCode::BAD_GATEWAY | StatusCode::SERVICE_UNAVAILABLE | StatusCode::GATEWAY_TIMEOUT
    )
}

pub(crate) fn is_retryable_transport_error(err: &reqwest::Error) -> bool {
    if err.is_redirect() || err.is_builder() || err.is_decode() || err.is_status() {
        return false;
    }
    err.is_timeout() || err.is_connect() || err.is_request() || err.is_body()
}

pub(crate) fn parse_retry_after(raw: &str) -> Option<Duration> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(seconds) = trimmed.parse::<u64>() {
        return Some(Duration::from_secs(seconds));
    }
    let dt = chrono::DateTime::parse_from_rfc2822(trimmed).ok()?;
    let now = chrono::Utc::now();
    let delta = dt.signed_duration_since(now);
    Some(delta.to_std().unwrap_or(Duration::ZERO))
}

pub(crate) fn compute_retry_delay(
    policy: RetryPolicy,
    attempt: usize,
    retry_after_header: Option<&str>,
) -> Duration {
    if let Some(retry_after) = retry_after_header.and_then(parse_retry_after) {
        return retry_after.min(policy.max_delay);
    }

    let factor = 1u32.checked_shl(attempt.min(10) as u32).unwrap_or(u32::MAX);
    let capped_exp = policy
        .base_delay
        .saturating_mul(factor)
        .min(policy.max_delay);
    let jitter_span_ms = (capped_exp.as_millis() as u64) / 2;
    let jitter_ms = if jitter_span_ms == 0 {
        0
    } else {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .subsec_nanos() as u64;
        nanos.wrapping_add((attempt as u64).wrapping_mul(31)) % (jitter_span_ms + 1)
    };
    capped_exp
        .saturating_add(Duration::from_millis(jitter_ms))
        .min(policy.max_delay)
}

pub(crate) fn checked_download_size(
    total: u64,
    added: u64,
    max_bytes: u64,
    label: &str,
) -> Result<u64> {
    let next = total.saturating_add(added);
    if next > max_bytes {
        return Err(CliError::Api(format!(
            "Download rejected: '{}' exceeds safety limit of {} bytes",
            label, max_bytes
        )));
    }
    Ok(next)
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
