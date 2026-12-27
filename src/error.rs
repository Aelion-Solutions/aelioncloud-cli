use colored::Colorize;
use std::process::ExitCode;
use thiserror::Error;

const REDACTED: &str = "[REDACTED]";
const SENSITIVE_QUERY_KEYS: &[&str] = &[
    "token",
    "access_token",
    "refresh_token",
    "api_key",
    "apikey",
    "password",
    "pass",
    "secret",
    "key",
    "auth",
];
const SENSITIVE_HEADERS: &[&str] = &[
    "authorization:",
    "x-api-key:",
    "x-setup-token:",
    "cookie:",
    "set-cookie:",
    "proxy-authorization:",
];

#[derive(Error, Debug)]
pub enum CliError {
    #[error("{} {}", "error".red().bold(), redact_secrets(.0))]
    Api(String),

    #[error("{} {}", "error".red().bold(), redact_secrets(.0))]
    Auth(String),

    #[error("{} {}", "error".red().bold(), redact_secrets(.0))]
    Forbidden(String),

    #[error("{} {}", "error".red().bold(), redact_secrets(.0))]
    NotFound(String),

    #[error("{} {}", "error".red().bold(), redact_secrets(.0))]
    Config(String),

    #[error("{} {}", "error".red().bold(), redact_secrets(.0))]
    Network(String),

    #[error("{} {}", "error".red().bold(), redact_secrets(.0))]
    Json(String),

    #[cfg_attr(not(test), allow(dead_code))]
    #[error("{} {}", "warn".yellow().bold(), redact_secrets(.0))]
    NotImplemented(String),

    #[error("{} {}", "error".red().bold(), redact_secrets(.0))]
    Interrupted(String),
}

pub const EXIT_CODE_GENERAL: u8 = 1;
pub const EXIT_CODE_USAGE: u8 = 2;
pub const EXIT_CODE_AUTH: u8 = 3;
pub const EXIT_CODE_NOT_FOUND: u8 = 4;
pub const EXIT_CODE_NETWORK: u8 = 5;
pub const EXIT_CODE_INTERRUPTED: u8 = 130;

impl CliError {
    pub fn exit_code_u8(&self) -> u8 {
        match self {
            CliError::Api(_) | CliError::Json(_) | CliError::NotImplemented(_) => EXIT_CODE_GENERAL,
            CliError::Config(_) => EXIT_CODE_USAGE,
            CliError::Auth(_) | CliError::Forbidden(_) => EXIT_CODE_AUTH,
            CliError::NotFound(_) => EXIT_CODE_NOT_FOUND,
            CliError::Network(_) => EXIT_CODE_NETWORK,
            CliError::Interrupted(_) => EXIT_CODE_INTERRUPTED,
        }
    }

    pub fn exit_code(&self) -> ExitCode {
        ExitCode::from(self.exit_code_u8())
    }

    pub fn kind(&self) -> &'static str {
        match self {
            CliError::Api(_) => "api",
            CliError::Auth(_) => "auth",
            CliError::Forbidden(_) => "forbidden",
            CliError::NotFound(_) => "not_found",
            CliError::Config(_) => "config",
            CliError::Network(_) => "network",
            CliError::Json(_) => "json",
            CliError::NotImplemented(_) => "not_implemented",
            CliError::Interrupted(_) => "interrupted",
        }
    }

    pub fn raw_message(&self) -> String {
        let msg = match self {
            CliError::Api(m)
            | CliError::Auth(m)
            | CliError::Forbidden(m)
            | CliError::NotFound(m)
            | CliError::Config(m)
            | CliError::Network(m)
            | CliError::Json(m)
            | CliError::NotImplemented(m)
            | CliError::Interrupted(m) => m,
        };
        redact_secrets(msg)
    }

    pub fn hint(&self) -> Option<&'static str> {
        match self {
            CliError::Auth(_) => Some("Run 'aecli login' to authenticate or refresh your session."),
            CliError::Forbidden(_) => {
                Some("Verify your account role or API key permissions in the Aelion Cloud panel.")
            }
            CliError::Network(_) => {
                Some("Check your host URL with 'aecli context show', override with '--host', or run 'aecli doctor'.")
            }
            _ => None,
        }
    }

    pub fn to_json_value(&self) -> serde_json::Value {
        let mut error_obj = serde_json::json!({
            "kind": self.kind(),
            "code": self.exit_code_u8(),
            "message": self.raw_message(),
        });
        if let Some(hint) = self.hint() {
            error_obj["hint"] = serde_json::json!(hint);
        }
        serde_json::json!({
            "success": false,
            "error": error_obj,
        })
    }
}

/// Redacts bearer/basic tokens, JWTs, sensitive HTTP headers, embedded URL credentials,
/// sensitive URL query parameter values, and webhook URL secrets so secrets are never leaked
/// into stderr, JSON output, or logs.
pub fn redact_secrets(input: &str) -> String {
    let step1 = redact_sensitive_headers(input);
    let step2 = redact_auth_schemes(&step1);
    let step3 = redact_url_userinfo(&step2);
    let step4 = redact_sensitive_query_params(&step3);
    let step5 = redact_webhook_urls(&step4);
    redact_jwt_tokens(&step5)
}

/// Redacts a webhook URL (Discord, Slack, or generic webhook endpoint) so secret path tokens,
/// embedded credentials, and query parameters are never exposed.
pub fn redact_webhook_url(url: &str) -> String {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let scrubbed = redact_secrets(trimmed);
    if let Ok(parsed) = reqwest::Url::parse(&scrubbed) {
        let host = parsed.host_str().unwrap_or("");
        let scheme = parsed.scheme();
        if !host.is_empty() {
            return match parsed.port() {
                Some(port) => format!("{}://{}:{}/[REDACTED]", scheme, host, port),
                None => format!("{}://{}/[REDACTED]", scheme, host),
            };
        }
    }
    REDACTED.to_string()
}

fn redact_webhook_urls(input: &str) -> String {
    let lower = input.to_ascii_lowercase();
    let markers = [
        "/api/webhooks/",
        "hooks.slack.com/services/",
        "/webhooks/",
        "/webhook/",
    ];
    let mut out = String::with_capacity(input.len());
    let mut pos = 0usize;

    while pos < input.len() {
        let mut earliest: Option<(usize, usize)> = None;
        for marker in markers {
            if let Some(rel) = lower[pos..].find(marker) {
                let abs = pos + rel;
                if earliest.is_none_or(|(best, _)| abs < best) {
                    earliest = Some((abs, marker.len()));
                }
            }
        }
        let Some((match_start, marker_len)) = earliest else {
            break;
        };
        let secret_start = match_start + marker_len;
        let secret_end = input[secret_start..]
            .find(|ch: char| {
                ch.is_whitespace()
                    || matches!(
                        ch,
                        '"' | '\'' | ',' | ';' | ')' | ']' | '}' | '>' | '\r' | '\n'
                    )
            })
            .map(|offset| secret_start + offset)
            .unwrap_or(input.len());

        out.push_str(&input[pos..secret_start]);
        if secret_end > secret_start {
            out.push_str(REDACTED);
        }
        pos = secret_end;
    }

    out.push_str(&input[pos..]);
    out
}

fn redact_sensitive_headers(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for (idx, line) in input.split('\n').enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        let mut cursor = 0usize;
        let lower = line.to_ascii_lowercase();
        let mut matched = false;
        for header in SENSITIVE_HEADERS {
            if let Some(pos) = lower.find(header) {
                let header_end = pos + header.len();
                out.push_str(&line[cursor..header_end]);
                out.push(' ');
                out.push_str(REDACTED);
                if line.ends_with('\r') {
                    out.push('\r');
                }
                cursor = line.len();
                matched = true;
                break;
            }
        }
        if !matched {
            out.push_str(&line[cursor..]);
        }
    }
    out
}

fn redact_auth_schemes(input: &str) -> String {
    let mut current = input.to_string();
    for scheme in ["Bearer ", "Basic "] {
        current = redact_scheme_prefix(&current, scheme);
    }
    current
}

fn redact_scheme_prefix(input: &str, scheme: &str) -> String {
    let lower = input.to_ascii_lowercase();
    let scheme_lower = scheme.to_ascii_lowercase();
    let mut out = String::with_capacity(input.len());
    let mut pos = 0usize;

    while let Some(rel_idx) = lower[pos..].find(&scheme_lower) {
        let abs_idx = pos + rel_idx;
        let prefix_ok = abs_idx == 0
            || !input[..abs_idx]
                .chars()
                .next_back()
                .is_some_and(|ch| ch.is_ascii_alphanumeric() || ch == '_');
        if !prefix_ok {
            out.push_str(&input[pos..abs_idx + scheme.len()]);
            pos = abs_idx + scheme.len();
            continue;
        }

        let value_start = abs_idx + scheme.len();
        let value_end = input[value_start..]
            .find(|ch: char| {
                ch.is_whitespace()
                    || matches!(
                        ch,
                        '"' | '\'' | ',' | ';' | ')' | ']' | '}' | '>' | '\r' | '\n'
                    )
            })
            .map(|offset| value_start + offset)
            .unwrap_or(input.len());

        out.push_str(&input[pos..value_start]);
        if value_end > value_start {
            out.push_str(REDACTED);
        }
        pos = value_end;
    }

    out.push_str(&input[pos..]);
    out
}

fn redact_url_userinfo(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut pos = 0usize;

    while let Some(rel_idx) = input[pos..].find("://") {
        let scheme_end = pos + rel_idx + 3;
        let authority_end = input[scheme_end..]
            .find(|ch: char| ch.is_whitespace() || matches!(ch, '/' | '?' | '#' | '"' | '\'' | ')'))
            .map(|offset| scheme_end + offset)
            .unwrap_or(input.len());

        let authority = &input[scheme_end..authority_end];
        if let Some(at_idx) = authority.rfind('@') {
            out.push_str(&input[pos..scheme_end]);
            out.push_str(REDACTED);
            out.push_str(&authority[at_idx..]);
            pos = authority_end;
        } else {
            out.push_str(&input[pos..authority_end]);
            pos = authority_end;
        }
    }

    out.push_str(&input[pos..]);
    out
}

fn redact_sensitive_query_params(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut pos = 0usize;

    while pos < bytes.len() {
        let ch = bytes[pos] as char;
        if ch == '?' || ch == '&' {
            out.push(ch);
            pos += 1;

            let param_start = pos;
            let rest = &input[param_start..];
            let eq_offset = rest.find('=');
            let sep_offset = rest.find(|c: char| {
                c.is_whitespace()
                    || matches!(
                        c,
                        '&' | '#' | '"' | '\'' | ')' | ']' | '}' | '>' | '\r' | '\n'
                    )
            });

            if let Some(eq_idx) = eq_offset {
                let is_same_param = sep_offset.is_none_or(|sep| eq_idx < sep);
                if is_same_param {
                    let key = &rest[..eq_idx];
                    if SENSITIVE_QUERY_KEYS
                        .iter()
                        .any(|candidate| key.eq_ignore_ascii_case(candidate))
                    {
                        let value_end = sep_offset.unwrap_or(rest.len());
                        out.push_str(key);
                        out.push('=');
                        out.push_str(REDACTED);
                        pos = param_start + value_end;
                        continue;
                    }
                }
            }
            continue;
        }

        let Some(next_ch) = input[pos..].chars().next() else {
            break;
        };
        out.push(next_ch);
        pos += next_ch.len_utf8();
    }

    out
}

fn is_jwt_segment_char(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_'
}

fn redact_jwt_tokens(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut pos = 0usize;

    while let Some(rel_idx) = input[pos..].find("eyJ") {
        let start = pos + rel_idx;
        let boundary_ok = start == 0 || !is_jwt_segment_char(bytes[start - 1]);
        if !boundary_ok {
            out.push_str(&input[pos..start + 3]);
            pos = start + 3;
            continue;
        }

        let mut idx = start;
        let mut seg1_len = 0usize;
        while idx < bytes.len() && is_jwt_segment_char(bytes[idx]) {
            idx += 1;
            seg1_len += 1;
        }
        if seg1_len >= 8 && idx < bytes.len() && bytes[idx] == b'.' {
            idx += 1;
            let mut seg2_len = 0usize;
            while idx < bytes.len() && is_jwt_segment_char(bytes[idx]) {
                idx += 1;
                seg2_len += 1;
            }
            if seg2_len >= 8 && idx < bytes.len() && bytes[idx] == b'.' {
                idx += 1;
                let mut seg3_len = 0usize;
                while idx < bytes.len() && is_jwt_segment_char(bytes[idx]) {
                    idx += 1;
                    seg3_len += 1;
                }
                if seg3_len >= 8 {
                    out.push_str(&input[pos..start]);
                    out.push_str(REDACTED);
                    pos = idx;
                    continue;
                }
            }
        }

        out.push_str(&input[pos..start + 3]);
        pos = start + 3;
    }

    out.push_str(&input[pos..]);
    out
}

impl From<reqwest::Error> for CliError {
    fn from(err: reqwest::Error) -> Self {
        if err.is_timeout() {
            CliError::Network(
                "Request timed out while waiting for the server. Check connectivity and host configuration ('aecli doctor'), then try again."
                    .to_string(),
            )
        } else if err.is_connect() {
            CliError::Network(
                "Unable to connect to the server. Check your host URL with 'aecli context show', override with '--host <url>' or 'AELION_HOST', or run 'aecli doctor'."
                    .to_string(),
            )
        } else if err.is_redirect() {
            CliError::Network(format!(
                "Request redirect blocked or exceeded limit: {}",
                redact_secrets(&err.to_string())
            ))
        } else if err.is_status() {
            if let Some(status) = err.status() {
                if status == reqwest::StatusCode::UNAUTHORIZED {
                    CliError::Auth(
                        "Authentication failed (HTTP 401). Run 'aecli login' to re-authenticate."
                            .to_string(),
                    )
                } else if status == reqwest::StatusCode::FORBIDDEN {
                    CliError::Forbidden("Request forbidden (HTTP 403).".to_string())
                } else if status == reqwest::StatusCode::NOT_FOUND {
                    CliError::NotFound("Resource not found (HTTP 404).".to_string())
                } else {
                    CliError::Api(format!("API Error: {}", status))
                }
            } else {
                CliError::Api(format!("API Error: {}", redact_secrets(&err.to_string())))
            }
        } else {
            CliError::Network(format!(
                "Network Error: {}",
                redact_secrets(&err.to_string())
            ))
        }
    }
}

impl From<serde_json::Error> for CliError {
    fn from(err: serde_json::Error) -> Self {
        CliError::Json(format!("JSON Error: {}", err))
    }
}

impl From<std::io::Error> for CliError {
    fn from(err: std::io::Error) -> Self {
        CliError::Config(format!("IO Error: {}", err))
    }
}

pub type Result<T> = std::result::Result<T, CliError>;

#[cfg(test)]
#[path = "error.tests.rs"]
mod tests;
