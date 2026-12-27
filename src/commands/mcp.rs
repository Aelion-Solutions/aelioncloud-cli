use crate::api::ApiClient;
use crate::cli::{
    CommandContext, McpArgs, McpCommands, McpConfigArgs, McpConfigClient, McpServeArgs,
};
use crate::config::{AuthKind, Config};
use crate::error::{redact_secrets, CliError, Result};
use crate::signal::global_shield;
use crate::types::{
    AelionPluginsResponse, AuditLogList, ConsoleCommandRequest, ConsoleCommandResult,
    DetailedHealth, FileContentResponse, JobInfo, NetworkPlayersResponse, Node,
    NotificationChannel, PlayerTransferRequest, ProxyChildrenResponse, ProxyRelationEdge,
    PublicHealth, RestConsoleCommandRequest, RestConsoleCommandResponse, ScheduledTask, Server,
    ServerBackup, ServerFileEntry, ServerGroup, SystemLogList, Template, TemplateFilesResult, User,
};
use serde_json::{json, Map, Value};
use std::future::Future;
use std::io::Write;
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt, BufReader};

pub const DEFAULT_MAX_LOG_LINES: usize = 200;
pub const MAX_LOG_LINES_CAP: usize = 1_000;
pub const DEFAULT_MAX_FILE_BYTES: usize = 262_144;
pub const MAX_FILE_BYTES_CAP: usize = 1_048_576;
pub const MAX_RPC_LINE_BYTES: usize = 2 * 1024 * 1024;
pub const DEFAULT_PROXY_SSE_IDLE_TIMEOUT: Duration = Duration::from_secs(60);
pub const DEFAULT_PROXY_SSE_TOTAL_TIMEOUT: Duration = Duration::from_secs(300);
pub const DEFAULT_PROXY_SSE_MAX_TOTAL_BYTES: usize = 16 * 1024 * 1024;
pub const DEFAULT_AUDIT_LOG_LIMIT: usize = 25;
pub const MAX_AUDIT_LOG_LIMIT: usize = 100;
pub const MAX_CONSOLE_COMMAND_LEN: usize = 512;
pub const MAX_BACKUP_NAME_LEN: usize = 128;
pub const MAX_AUDIT_ACTION_LEN: usize = 64;

const ALLOWED_PROXY_REMOTE_METHODS: &[&str] = &[
    "initialize",
    "ping",
    "notifications/initialized",
    "notifications/cancelled",
    "notifications/progress",
    "tools/list",
    "tools/call",
    "resources/list",
    "resources/templates/list",
    "resources/read",
    "prompts/list",
    "prompts/get",
];

const PATH_LIKE_ARG_KEYS: &[&str] = &[
    "path",
    "file",
    "filepath",
    "file_path",
    "target",
    "source",
    "destination",
    "paths",
];

pub const PROTOCOL_VERSION_LATEST: &str = "2025-03-26";
pub const PROTOCOL_VERSION_LEGACY: &str = "2024-11-05";

pub const JSONRPC_PARSE_ERROR: i64 = -32700;
pub const JSONRPC_INVALID_REQUEST: i64 = -32600;
pub const JSONRPC_METHOD_NOT_FOUND: i64 = -32601;
pub const JSONRPC_INVALID_PARAMS: i64 = -32602;
pub const JSONRPC_INTERNAL_ERROR: i64 = -32603;
pub const JSONRPC_RESOURCE_NOT_FOUND: i64 = -32002;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct McpServerOptions {
    pub allow_mutations: bool,
    pub proxy_remote: bool,
    pub max_log_lines: usize,
    pub max_file_bytes: usize,
}

impl Default for McpServerOptions {
    fn default() -> Self {
        Self {
            allow_mutations: false,
            proxy_remote: false,
            max_log_lines: DEFAULT_MAX_LOG_LINES,
            max_file_bytes: DEFAULT_MAX_FILE_BYTES,
        }
    }
}

impl McpServerOptions {
    pub fn from_serve_args(parent: &McpServeArgs, sub: Option<&McpServeArgs>) -> Result<Self> {
        let allow_mutations = parent.allow_mutations || sub.is_some_and(|s| s.allow_mutations);
        let read_only = parent.read_only || sub.is_some_and(|s| s.read_only);
        let proxy_remote = parent.proxy_remote || sub.is_some_and(|s| s.proxy_remote);
        if allow_mutations && read_only {
            return Err(CliError::Config(
                "Cannot combine --allow-mutations with --read-only".to_string(),
            ));
        }

        let raw_log_lines = sub
            .and_then(|s| s.max_log_lines)
            .or(parent.max_log_lines)
            .unwrap_or(DEFAULT_MAX_LOG_LINES);
        if raw_log_lines == 0 {
            return Err(CliError::Config(
                "--max-log-lines must be between 1 and 1000".to_string(),
            ));
        }

        let raw_file_bytes = sub
            .and_then(|s| s.max_file_bytes)
            .or(parent.max_file_bytes)
            .unwrap_or(DEFAULT_MAX_FILE_BYTES);
        if raw_file_bytes == 0 {
            return Err(CliError::Config(
                "--max-file-bytes must be between 1 and 1048576".to_string(),
            ));
        }

        Ok(Self {
            allow_mutations,
            proxy_remote,
            max_log_lines: raw_log_lines.min(MAX_LOG_LINES_CAP),
            max_file_bytes: raw_file_bytes.min(MAX_FILE_BYTES_CAP),
        })
    }
}

pub async fn run(context: &CommandContext, args: &McpArgs) -> Result<()> {
    match &args.command {
        None => {
            let options = McpServerOptions::from_serve_args(&args.serve, None)?;
            serve_stdio(context, options).await
        }
        Some(McpCommands::Serve(sub)) => {
            let options = McpServerOptions::from_serve_args(&args.serve, Some(sub))?;
            serve_stdio(context, options).await
        }
        Some(McpCommands::Config(cfg)) => print_config(
            context,
            cfg,
            args.serve.allow_mutations,
            args.serve.proxy_remote,
        ),
    }
}

async fn serve_stdio(context: &CommandContext, options: McpServerOptions) -> Result<()> {
    let stdin = BufReader::new(tokio::io::stdin());
    let stdout = tokio::io::stdout();
    let ctrl_c = async {
        if let Err(err) = tokio::signal::ctrl_c().await {
            tracing::warn!(error = %err, "failed to listen for ctrl+c signal in mcp server");
            std::future::pending::<()>().await;
        }
    };
    if options.proxy_remote {
        serve_proxy_remote_with_io_and_shutdown(
            stdin,
            stdout,
            context,
            options,
            MAX_RPC_LINE_BYTES,
            ctrl_c,
        )
        .await
    } else {
        serve_with_io_and_shutdown(stdin, stdout, context, options, MAX_RPC_LINE_BYTES, ctrl_c)
            .await
    }
}

pub fn print_config(
    context: &CommandContext,
    args: &McpConfigArgs,
    parent_allow_mutations: bool,
    parent_proxy_remote: bool,
) -> Result<()> {
    let allow_mutations = args.allow_mutations || parent_allow_mutations;
    let proxy_remote = args.proxy_remote || parent_proxy_remote;
    let command = resolve_client_command(args.client);
    let snippet = build_client_config(
        args.client,
        &command,
        allow_mutations,
        proxy_remote,
        context.global().profile.as_deref(),
        context.global().host.as_deref(),
    );
    let mut stdout = std::io::stdout().lock();
    write_pretty_json(&mut stdout, &snippet)
}

fn resolve_client_command(client: McpConfigClient) -> String {
    match client {
        McpConfigClient::Claude => std::env::current_exe()
            .ok()
            .and_then(|path| path.to_str().map(str::to_string))
            .filter(|path| !path.trim().is_empty())
            .unwrap_or_else(|| "aecli".to_string()),
        McpConfigClient::Generic | McpConfigClient::Cursor => "aecli".to_string(),
    }
}

pub(crate) fn build_client_config(
    client: McpConfigClient,
    command: &str,
    allow_mutations: bool,
    proxy_remote: bool,
    profile: Option<&str>,
    host: Option<&str>,
) -> Value {
    let mut args = Vec::new();
    if let Some(name) = profile.map(str::trim).filter(|v| !v.is_empty()) {
        args.push("--profile".to_string());
        args.push(name.to_string());
    }
    if let Some(url) = host.map(str::trim).filter(|v| !v.is_empty()) {
        args.push("--host".to_string());
        args.push(url.to_string());
    }
    args.push("mcp".to_string());
    args.push("serve".to_string());
    if proxy_remote {
        args.push("--proxy-remote".to_string());
    }
    if allow_mutations {
        args.push("--allow-mutations".to_string());
    }

    let mut entry = Map::new();
    if client == McpConfigClient::Cursor {
        entry.insert("type".to_string(), json!("stdio"));
    }
    entry.insert("command".to_string(), json!(command));
    entry.insert("args".to_string(), json!(args));

    json!({
        "mcpServers": {
            "aelion-cloud": Value::Object(entry),
        }
    })
}

pub(crate) fn write_pretty_json<W: Write>(writer: &mut W, value: &Value) -> Result<()> {
    let rendered = serde_json::to_string_pretty(value)?;
    writeln!(writer, "{}", rendered)?;
    writer.flush()?;
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
enum BoundedLine {
    Eof,
    Line(String),
    TooLarge,
    InvalidUtf8,
}

async fn read_bounded_line<R: AsyncBufRead + Unpin>(
    reader: &mut R,
    max_bytes: usize,
) -> std::io::Result<BoundedLine> {
    let mut acc = Vec::new();
    let mut oversized = false;

    loop {
        let buf = reader.fill_buf().await?;
        if buf.is_empty() {
            if oversized {
                return Ok(BoundedLine::TooLarge);
            }
            if acc.is_empty() {
                return Ok(BoundedLine::Eof);
            }
            return Ok(decode_line_bytes(acc));
        }

        if let Some(newline_idx) = buf.iter().position(|&byte| byte == b'\n') {
            if !oversized && acc.len().saturating_add(newline_idx) <= max_bytes {
                acc.extend_from_slice(&buf[..newline_idx]);
                reader.consume(newline_idx + 1);
                return Ok(decode_line_bytes(acc));
            }
            reader.consume(newline_idx + 1);
            return Ok(BoundedLine::TooLarge);
        }

        let chunk_len = buf.len();
        if !oversized {
            if acc.len().saturating_add(chunk_len) <= max_bytes {
                acc.extend_from_slice(buf);
            } else {
                oversized = true;
                acc.clear();
            }
        }
        reader.consume(chunk_len);
    }
}

fn decode_line_bytes(mut bytes: Vec<u8>) -> BoundedLine {
    if bytes.last() == Some(&b'\r') {
        bytes.pop();
    }
    match String::from_utf8(bytes) {
        Ok(text) => BoundedLine::Line(text),
        Err(_) => BoundedLine::InvalidUtf8,
    }
}

async fn write_rpc_frame<W: AsyncWrite + Unpin>(writer: &mut W, frame: &Value) -> Result<()> {
    let serialized = serde_json::to_string(frame)?;
    let _guard = global_shield().enter();
    writer.write_all(serialized.as_bytes()).await?;
    writer.write_all(b"\n").await?;
    writer.flush().await?;
    Ok(())
}

pub(crate) async fn serve_with_io_and_shutdown<R, W, S>(
    mut reader: R,
    mut writer: W,
    context: &CommandContext,
    options: McpServerOptions,
    max_line_bytes: usize,
    shutdown: S,
) -> Result<()>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
    S: Future<Output = ()>,
{
    let server = McpServer::new(context, options);
    tracing::info!(
        allow_mutations = options.allow_mutations,
        max_log_lines = options.max_log_lines,
        max_file_bytes = options.max_file_bytes,
        "mcp stdio server started"
    );

    tokio::pin!(shutdown);

    loop {
        let next_line = tokio::select! {
            biased;
            () = &mut shutdown => {
                tracing::info!("mcp stdio server shutting down cleanly on signal");
                break;
            }
            line = read_bounded_line(&mut reader, max_line_bytes) => line?,
        };

        let response = match next_line {
            BoundedLine::Eof => {
                tracing::info!("mcp stdio server shutting down cleanly on stdin eof");
                break;
            }
            BoundedLine::TooLarge => Some(jsonrpc_error(
                Value::Null,
                JSONRPC_INVALID_REQUEST,
                &format!(
                    "JSON-RPC request line exceeds maximum allowed size of {} bytes",
                    max_line_bytes
                ),
            )),
            BoundedLine::InvalidUtf8 => Some(jsonrpc_error(
                Value::Null,
                JSONRPC_PARSE_ERROR,
                "Invalid UTF-8 in JSON-RPC request frame",
            )),
            BoundedLine::Line(raw) => {
                let trimmed = raw.trim();
                if trimmed.is_empty() {
                    continue;
                }
                server.handle_raw_message(trimmed).await
            }
        };

        if let Some(frame) = response {
            write_rpc_frame(&mut writer, &frame).await?;
        }
    }

    writer.flush().await?;
    Ok(())
}

/// Incremental Server-Sent Events (SSE) parser for MCP Streamable HTTP (`text/event-stream`).
#[derive(Debug, Default)]
pub(crate) struct SseEventParser {
    line_buf: Vec<u8>,
    data_lines: Vec<String>,
    buffered_data_bytes: usize,
    max_event_bytes: usize,
}

impl SseEventParser {
    pub(crate) fn new(max_event_bytes: usize) -> Self {
        Self {
            line_buf: Vec::new(),
            data_lines: Vec::new(),
            buffered_data_bytes: 0,
            max_event_bytes,
        }
    }

    pub(crate) fn push_bytes(&mut self, chunk: &[u8]) -> Result<Vec<String>> {
        let mut events = Vec::new();
        for &byte in chunk {
            if byte == b'\n' {
                if self.line_buf.last() == Some(&b'\r') {
                    self.line_buf.pop();
                }
                let line = String::from_utf8(std::mem::take(&mut self.line_buf)).map_err(|_| {
                    CliError::Api("Remote MCP SSE stream contained invalid UTF-8".to_string())
                })?;
                if let Some(event) = self.process_line(&line)? {
                    events.push(event);
                }
            } else {
                if self.line_buf.len() >= self.max_event_bytes {
                    return Err(CliError::Api(format!(
                        "Remote MCP SSE line exceeds maximum allowed size ({} bytes)",
                        self.max_event_bytes
                    )));
                }
                self.line_buf.push(byte);
            }
        }
        Ok(events)
    }

    pub(crate) fn finish(&mut self) -> Result<Vec<String>> {
        let mut events = Vec::new();
        if !self.line_buf.is_empty() {
            if self.line_buf.last() == Some(&b'\r') {
                self.line_buf.pop();
            }
            let line = String::from_utf8(std::mem::take(&mut self.line_buf)).map_err(|_| {
                CliError::Api("Remote MCP SSE stream contained invalid UTF-8".to_string())
            })?;
            if let Some(event) = self.process_line(&line)? {
                events.push(event);
            }
        }
        if let Some(event) = self.flush_event() {
            events.push(event);
        }
        Ok(events)
    }

    fn process_line(&mut self, line: &str) -> Result<Option<String>> {
        if line.is_empty() {
            return Ok(self.flush_event());
        }
        if line.starts_with(':') {
            return Ok(None);
        }
        if let Some(rest) = line.strip_prefix("data:") {
            let value = rest.strip_prefix(' ').unwrap_or(rest);
            let next_bytes = self
                .buffered_data_bytes
                .saturating_add(value.len())
                .saturating_add(1);
            if next_bytes > self.max_event_bytes {
                return Err(CliError::Api(format!(
                    "Remote MCP SSE event exceeds maximum allowed size ({} bytes)",
                    self.max_event_bytes
                )));
            }
            self.buffered_data_bytes = next_bytes;
            self.data_lines.push(value.to_string());
        }
        Ok(None)
    }

    fn flush_event(&mut self) -> Option<String> {
        self.buffered_data_bytes = 0;
        if self.data_lines.is_empty() {
            return None;
        }
        let joined = std::mem::take(&mut self.data_lines).join("\n");
        let trimmed = joined.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    }
}

fn sanitize_proxy_error(raw: &str, config: &Config) -> String {
    let mut text = redact_secrets(raw);
    for secret in [config.token.as_deref(), config.refresh_token.as_deref()]
        .into_iter()
        .flatten()
    {
        let trimmed = secret.trim();
        if !trimmed.is_empty() && text.contains(trimmed) {
            text = text.replace(trimmed, "[REDACTED]");
        }
    }
    text
}

#[derive(Debug, PartialEq)]
pub(crate) enum ProxyRequestPolicy {
    Forward,
    DropNotification,
    Reject(Value),
}

fn is_allowed_proxy_remote_method(method: &str) -> bool {
    ALLOWED_PROXY_REMOTE_METHODS.contains(&method)
}

fn is_path_like_arg_key(key: &str) -> bool {
    let lower = key.trim().to_ascii_lowercase();
    PATH_LIKE_ARG_KEYS.contains(&lower.as_str())
}

fn validate_audit_action(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_AUDIT_ACTION_LEN {
        return Err(CliError::Config(format!(
            "Audit action filter must be 1 to {} characters long",
            MAX_AUDIT_ACTION_LEN
        )));
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | ':'))
    {
        return Err(CliError::Config(
            "Audit action filter may only contain letters, digits, '.', '_', '-', and ':'"
                .to_string(),
        ));
    }
    Ok(trimmed.to_string())
}

fn validate_proxy_resource_uri(raw_uri: &str) -> Result<()> {
    let trimmed = raw_uri.trim();
    if trimmed.is_empty() || trimmed.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return Err(CliError::Config(
            "Resource URI is empty or contains invalid control characters".to_string(),
        ));
    }
    let Some(rest) = trimmed.strip_prefix("aelion://") else {
        return Err(CliError::Forbidden(format!(
            "Resource URI '{}' is blocked by MCP proxy policy (only aelion:// resources are permitted)",
            trimmed
        )));
    };
    if rest.is_empty() {
        return Err(CliError::Config(
            "Resource URI path cannot be empty".to_string(),
        ));
    }
    let normalized = validate_server_file_path(rest, false)?;
    if is_blocked_secret_file(&normalized) {
        return Err(CliError::Forbidden(format!(
            "Access to resource '{}' is blocked by MCP secret-file policy",
            trimmed
        )));
    }
    Ok(())
}

fn find_blocked_path_in_value(
    value: &Value,
    allow_empty: bool,
    in_path_field: bool,
) -> Option<String> {
    match value {
        Value::String(raw) if in_path_field => {
            let blocked = match validate_server_file_path(raw, allow_empty) {
                Ok(norm) => !norm.is_empty() && is_blocked_secret_file(&norm),
                Err(_) => true,
            };
            if blocked {
                Some(raw.clone())
            } else {
                None
            }
        }
        Value::Array(items) => {
            for item in items {
                if let Some(bad) = find_blocked_path_in_value(item, allow_empty, in_path_field) {
                    return Some(bad);
                }
            }
            None
        }
        Value::Object(map) => {
            for (k, v) in map {
                let child_is_path = in_path_field || is_path_like_arg_key(k);
                let child_allow_empty = allow_empty && k.eq_ignore_ascii_case("path");
                if let Some(bad) = find_blocked_path_in_value(v, child_allow_empty, child_is_path) {
                    return Some(bad);
                }
            }
            None
        }
        _ => None,
    }
}

fn check_single_proxy_request_policy(
    obj: &Map<String, Value>,
    allow_mutations: bool,
) -> ProxyRequestPolicy {
    let request_id = obj.get("id").cloned();
    let method = obj
        .get("method")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or_default();

    if method.is_empty() || !is_allowed_proxy_remote_method(method) {
        return match request_id {
            Some(id) => ProxyRequestPolicy::Reject(jsonrpc_error(
                id,
                JSONRPC_METHOD_NOT_FOUND,
                &format!(
                    "Method '{}' is not permitted by MCP remote proxy policy",
                    method
                ),
            )),
            None => ProxyRequestPolicy::DropNotification,
        };
    }

    if method == "resources/read" {
        let uri = obj
            .get("params")
            .and_then(Value::as_object)
            .and_then(|p| p.get("uri"))
            .and_then(Value::as_str)
            .unwrap_or_default();
        if let Err(err) = validate_proxy_resource_uri(uri) {
            return match request_id {
                Some(id) => ProxyRequestPolicy::Reject(jsonrpc_error(
                    id,
                    JSONRPC_INVALID_PARAMS,
                    &err.raw_message(),
                )),
                None => ProxyRequestPolicy::DropNotification,
            };
        }
        return ProxyRequestPolicy::Forward;
    }

    if method == "prompts/get" {
        if let Some(params) = obj.get("params").and_then(Value::as_object) {
            let prompt_name = params
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or_default();
            if prompt_name == "audit-review" {
                if let Some(raw_action) = params
                    .get("arguments")
                    .and_then(Value::as_object)
                    .and_then(|a| a.get("action"))
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                {
                    if let Err(err) = validate_audit_action(raw_action) {
                        return match request_id {
                            Some(id) => ProxyRequestPolicy::Reject(jsonrpc_error(
                                id,
                                JSONRPC_INVALID_PARAMS,
                                &err.raw_message(),
                            )),
                            None => ProxyRequestPolicy::DropNotification,
                        };
                    }
                }
            }
        }
        return ProxyRequestPolicy::Forward;
    }

    if method != "tools/call" {
        return ProxyRequestPolicy::Forward;
    }

    let params = obj.get("params").and_then(Value::as_object);
    let tool_name = params
        .and_then(|p| p.get("name"))
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or_default();

    if !allow_mutations
        && (tool_name.is_empty() || is_mutating_tool(tool_name) || !is_read_only_tool(tool_name))
    {
        return match request_id {
            Some(id) => ProxyRequestPolicy::Reject(json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": tool_error_result(&format!(
                    "Tool '{}' is disabled in read-only mode. Restart 'aecli mcp serve --proxy-remote' with --allow-mutations to enable guarded operational tools.",
                    tool_name
                )),
            })),
            None => ProxyRequestPolicy::DropNotification,
        };
    }

    let allow_empty_path = matches!(tool_name, "list_server_files" | "list_template_files");
    if let Some(arguments) = params.and_then(|p| p.get("arguments")) {
        if let Some(bad_path) = find_blocked_path_in_value(arguments, allow_empty_path, false) {
            return match request_id {
                Some(id) => ProxyRequestPolicy::Reject(json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": tool_error_result(&format!(
                        "Access to '{}' is blocked by MCP path and secret-file policy",
                        bad_path
                    )),
                })),
                None => ProxyRequestPolicy::DropNotification,
            };
        }
    }

    ProxyRequestPolicy::Forward
}

pub(crate) fn evaluate_proxy_remote_request_policy(
    parsed: &Value,
    allow_mutations: bool,
) -> ProxyRequestPolicy {
    match parsed {
        Value::Object(obj) => check_single_proxy_request_policy(obj, allow_mutations),
        Value::Array(items) => {
            if items.is_empty() {
                return ProxyRequestPolicy::Reject(jsonrpc_error(
                    Value::Null,
                    JSONRPC_INVALID_REQUEST,
                    "JSON-RPC batch must not be empty",
                ));
            }
            let mut rejected = Vec::new();
            let mut blocked_any = false;
            for item in items {
                if let Some(obj) = item.as_object() {
                    match check_single_proxy_request_policy(obj, allow_mutations) {
                        ProxyRequestPolicy::Forward => {}
                        ProxyRequestPolicy::DropNotification => {
                            blocked_any = true;
                        }
                        ProxyRequestPolicy::Reject(frame) => {
                            blocked_any = true;
                            rejected.push(frame);
                        }
                    }
                } else {
                    blocked_any = true;
                    rejected.push(jsonrpc_error(
                        Value::Null,
                        JSONRPC_INVALID_REQUEST,
                        "JSON-RPC batch entry must be an object",
                    ));
                }
            }
            if !blocked_any {
                ProxyRequestPolicy::Forward
            } else if rejected.is_empty() {
                ProxyRequestPolicy::DropNotification
            } else {
                ProxyRequestPolicy::Reject(Value::Array(rejected))
            }
        }
        _ => ProxyRequestPolicy::Reject(jsonrpc_error(
            Value::Null,
            JSONRPC_INVALID_REQUEST,
            "JSON-RPC request must be a JSON object or non-empty batch array",
        )),
    }
}

fn clamp_single_proxy_request_limits(obj: &mut Map<String, Value>, options: McpServerOptions) {
    let is_tools_call = obj
        .get("method")
        .and_then(Value::as_str)
        .is_some_and(|m| m.trim() == "tools/call");
    if !is_tools_call {
        return;
    }
    let Some(params) = obj.get_mut("params").and_then(Value::as_object_mut) else {
        return;
    };
    let tool_name = params
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or_default()
        .to_string();
    let Some(args) = params.get_mut("arguments").and_then(Value::as_object_mut) else {
        return;
    };

    if tool_name == "get_server_logs" {
        let clamped = clamp_i64_to_usize(
            args.get("lines").and_then(Value::as_i64),
            options.max_log_lines,
            1,
            options.max_log_lines,
        );
        args.insert("lines".to_string(), json!(clamped));
    } else if matches!(
        tool_name.as_str(),
        "read_server_file" | "read_template_file"
    ) {
        for key in ["max_bytes", "maxBytes", "max_file_bytes", "maxFileBytes"] {
            if let Some(raw) = args.get(key).and_then(Value::as_i64) {
                let clamped = clamp_i64_to_usize(
                    Some(raw),
                    options.max_file_bytes,
                    1,
                    options.max_file_bytes,
                );
                args.insert(key.to_string(), json!(clamped));
            }
        }
    }
}

pub(crate) fn apply_proxy_remote_request_limits(parsed: &mut Value, options: McpServerOptions) {
    match parsed {
        Value::Object(obj) => clamp_single_proxy_request_limits(obj, options),
        Value::Array(items) => {
            for item in items {
                if let Some(obj) = item.as_object_mut() {
                    clamp_single_proxy_request_limits(obj, options);
                }
            }
        }
        _ => {}
    }
}

fn request_is_file_read_tool(parsed: &Value) -> bool {
    let check_obj = |obj: &Map<String, Value>| {
        obj.get("method")
            .and_then(Value::as_str)
            .is_some_and(|m| m.trim() == "tools/call")
            && obj
                .get("params")
                .and_then(Value::as_object)
                .and_then(|p| p.get("name"))
                .and_then(Value::as_str)
                .map(str::trim)
                .is_some_and(|n| matches!(n, "read_server_file" | "read_template_file"))
    };
    match parsed {
        Value::Object(obj) => check_obj(obj),
        Value::Array(items) => items
            .iter()
            .any(|item| item.as_object().is_some_and(check_obj)),
        _ => false,
    }
}

fn enforce_single_file_read_response_cap(frame: &mut Value, max_file_bytes: usize) {
    let Some(result) = frame.get_mut("result").and_then(Value::as_object_mut) else {
        return;
    };
    let Some(content) = result.get("content").and_then(Value::as_array) else {
        return;
    };
    let mut total_bytes = 0usize;
    for item in content {
        if let Some(text) = item.get("text").and_then(Value::as_str) {
            total_bytes = total_bytes.saturating_add(text.len());
            if let Ok(parsed_payload) = serde_json::from_str::<Value>(text) {
                let reported = parsed_payload
                    .get("size")
                    .and_then(Value::as_u64)
                    .and_then(|s| usize::try_from(s).ok())
                    .unwrap_or(0);
                let inner_len = parsed_payload
                    .get("content")
                    .and_then(Value::as_str)
                    .map(str::len)
                    .unwrap_or(0);
                if reported > max_file_bytes || inner_len > max_file_bytes {
                    *result = match tool_error_result(&format!(
                        "Remote file response exceeds max_file_bytes limit ({} bytes)",
                        max_file_bytes
                    )) {
                        Value::Object(map) => map,
                        _ => return,
                    };
                    return;
                }
            }
        }
    }
    if total_bytes > max_file_bytes.saturating_mul(2).saturating_add(4096) {
        if let Value::Object(map) = tool_error_result(&format!(
            "Remote file response exceeds max_file_bytes limit ({} bytes)",
            max_file_bytes
        )) {
            *result = map;
        }
    }
}

pub(crate) fn enforce_proxy_remote_file_cap(frame: &mut Value, max_file_bytes: usize) {
    match frame {
        Value::Object(_) => enforce_single_file_read_response_cap(frame, max_file_bytes),
        Value::Array(items) => {
            for item in items {
                enforce_single_file_read_response_cap(item, max_file_bytes);
            }
        }
        _ => {}
    }
}

fn file_read_http_body_limit(max_file_bytes: usize) -> usize {
    max_file_bytes
        .saturating_mul(2)
        .saturating_add(64 * 1024)
        .min(4 * 1024 * 1024)
}

fn filter_single_tools_list_frame(frame: &mut Value, allow_mutations: bool) {
    if allow_mutations {
        return;
    }
    let Some(tools) = frame
        .get_mut("result")
        .and_then(Value::as_object_mut)
        .and_then(|r| r.get_mut("tools"))
        .and_then(Value::as_array_mut)
    else {
        return;
    };

    tools.retain(|tool| {
        let Some(name) = tool.get("name").and_then(Value::as_str).map(str::trim) else {
            return false;
        };
        if is_mutating_tool(name) {
            return false;
        }
        let read_only_hint = tool
            .get("annotations")
            .and_then(Value::as_object)
            .and_then(|ann| ann.get("readOnlyHint"))
            .and_then(Value::as_bool);
        if read_only_hint == Some(false) {
            return false;
        }
        read_only_hint == Some(true) || is_read_only_tool(name)
    });
}

pub(crate) fn filter_proxy_remote_response_frame(frame: &mut Value, allow_mutations: bool) {
    if allow_mutations {
        return;
    }
    match frame {
        Value::Object(_) => filter_single_tools_list_frame(frame, allow_mutations),
        Value::Array(items) => {
            for item in items {
                filter_single_tools_list_frame(item, allow_mutations);
            }
        }
        _ => {}
    }
}

async fn read_bounded_response_bytes(
    mut response: reqwest::Response,
    max_bytes: usize,
    idle_timeout: Duration,
) -> std::result::Result<Vec<u8>, String> {
    if let Some(len) = response.content_length() {
        if len > max_bytes as u64 {
            return Err(format!(
                "Remote MCP response exceeds maximum allowed size ({} bytes)",
                max_bytes
            ));
        }
    }

    let mut buf = Vec::new();
    loop {
        let chunk_res = tokio::time::timeout(idle_timeout, response.chunk())
            .await
            .map_err(|_| {
                format!(
                    "Remote MCP response timed out after {}s of inactivity",
                    idle_timeout.as_secs()
                )
            })?
            .map_err(|err| err.to_string())?;
        let Some(chunk) = chunk_res else {
            break;
        };
        if buf.len().saturating_add(chunk.len()) > max_bytes {
            return Err(format!(
                "Remote MCP response exceeds maximum allowed size ({} bytes)",
                max_bytes
            ));
        }
        buf.extend_from_slice(&chunk);
    }
    Ok(buf)
}

pub(crate) async fn serve_proxy_remote_with_io_and_shutdown<R, W, S>(
    reader: R,
    writer: W,
    context: &CommandContext,
    options: McpServerOptions,
    max_line_bytes: usize,
    shutdown: S,
) -> Result<()>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
    S: Future<Output = ()>,
{
    serve_proxy_remote_with_io_and_timeouts(
        reader,
        writer,
        context,
        options,
        max_line_bytes,
        DEFAULT_PROXY_SSE_IDLE_TIMEOUT,
        shutdown,
    )
    .await
}

pub(crate) async fn serve_proxy_remote_with_io_and_timeouts<R, W, S>(
    reader: R,
    writer: W,
    context: &CommandContext,
    options: McpServerOptions,
    max_line_bytes: usize,
    sse_idle_timeout: Duration,
    shutdown: S,
) -> Result<()>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
    S: Future<Output = ()>,
{
    serve_proxy_remote_with_io_and_limits(
        reader,
        writer,
        context,
        options,
        max_line_bytes,
        sse_idle_timeout,
        DEFAULT_PROXY_SSE_TOTAL_TIMEOUT,
        DEFAULT_PROXY_SSE_MAX_TOTAL_BYTES,
        shutdown,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn serve_proxy_remote_with_io_and_limits<R, W, S>(
    mut reader: R,
    mut writer: W,
    context: &CommandContext,
    options: McpServerOptions,
    max_line_bytes: usize,
    sse_idle_timeout: Duration,
    sse_total_timeout: Duration,
    sse_max_total_bytes: usize,
    shutdown: S,
) -> Result<()>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
    S: Future<Output = ()>,
{
    let config = context.require_auth()?;
    let client = ApiClient::new(config.clone());
    let mut session_id: Option<String> = None;

    tracing::info!(
        host = %config.host,
        allow_mutations = options.allow_mutations,
        "mcp remote proxy stdio bridge started"
    );
    tokio::pin!(shutdown);

    'outer: loop {
        let next_line = tokio::select! {
            biased;
            () = &mut shutdown => {
                tracing::info!("mcp remote proxy shutting down cleanly on signal");
                break;
            }
            line = read_bounded_line(&mut reader, max_line_bytes) => line?,
        };

        let raw = match next_line {
            BoundedLine::Eof => {
                tracing::info!("mcp remote proxy shutting down cleanly on stdin eof");
                break;
            }
            BoundedLine::TooLarge => {
                let err_frame = jsonrpc_error(
                    Value::Null,
                    JSONRPC_INVALID_REQUEST,
                    &format!(
                        "JSON-RPC request line exceeds maximum allowed size of {} bytes",
                        max_line_bytes
                    ),
                );
                write_rpc_frame(&mut writer, &err_frame).await?;
                continue;
            }
            BoundedLine::InvalidUtf8 => {
                let err_frame = jsonrpc_error(
                    Value::Null,
                    JSONRPC_PARSE_ERROR,
                    "Invalid UTF-8 in JSON-RPC request frame",
                );
                write_rpc_frame(&mut writer, &err_frame).await?;
                continue;
            }
            BoundedLine::Line(line) => {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                trimmed.to_string()
            }
        };

        let mut parsed: Value = match serde_json::from_str(&raw) {
            Ok(val) => val,
            Err(err) => {
                let err_frame = jsonrpc_error(
                    Value::Null,
                    JSONRPC_PARSE_ERROR,
                    &format!("Parse error: {}", err),
                );
                write_rpc_frame(&mut writer, &err_frame).await?;
                continue;
            }
        };

        match evaluate_proxy_remote_request_policy(&parsed, options.allow_mutations) {
            ProxyRequestPolicy::Forward => {}
            ProxyRequestPolicy::DropNotification => continue,
            ProxyRequestPolicy::Reject(frame) => {
                write_rpc_frame(&mut writer, &frame).await?;
                continue;
            }
        }

        let is_file_read = request_is_file_read_tool(&parsed);
        apply_proxy_remote_request_limits(&mut parsed, options);
        let forward_body = serde_json::to_string(&parsed)?;
        let request_id = parsed.as_object().and_then(|obj| obj.get("id")).cloned();

        let response_res = tokio::select! {
            biased;
            () = &mut shutdown => {
                tracing::info!("mcp remote proxy shutting down cleanly while awaiting remote response");
                break 'outer;
            }
            res = client.post_mcp_raw(&forward_body, session_id.as_deref()) => res,
        };
        let response = match response_res {
            Ok(resp) => resp,
            Err(err) => {
                if let Some(id) = request_id {
                    let msg = sanitize_cli_error(&err, Some(&config));
                    let err_frame = jsonrpc_error(id, JSONRPC_INTERNAL_ERROR, &msg);
                    write_rpc_frame(&mut writer, &err_frame).await?;
                }
                continue;
            }
        };

        let status = response.status();
        if status.is_success() {
            if let Some(next_sid) = response
                .headers()
                .get("mcp-session-id")
                .and_then(|v| v.to_str().ok())
                .map(str::trim)
                .filter(|v| !v.is_empty() && !v.contains('\r') && !v.contains('\n'))
            {
                session_id = Some(next_sid.to_string());
            }
        }

        if status == reqwest::StatusCode::ACCEPTED || status == reqwest::StatusCode::NO_CONTENT {
            continue;
        }

        if !status.is_success() {
            let body_res = tokio::select! {
                biased;
                () = &mut shutdown => {
                    tracing::info!("mcp remote proxy shutting down cleanly during error body read");
                    break 'outer;
                }
                res = read_bounded_response_bytes(response, max_line_bytes, sse_idle_timeout) => res,
            };
            let body_text = match body_res {
                Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
                Err(err) => err,
            };
            let detail = serde_json::from_str::<Value>(&body_text)
                .ok()
                .and_then(|val| {
                    val.get("error")
                        .and_then(|e| {
                            e.get("message")
                                .and_then(Value::as_str)
                                .or_else(|| e.as_str())
                        })
                        .or_else(|| val.get("message").and_then(Value::as_str))
                        .map(str::to_string)
                })
                .filter(|m| !m.trim().is_empty())
                .unwrap_or_else(|| body_text.trim().to_string());
            if let Some(id) = request_id {
                let message = if detail.is_empty() {
                    format!("Remote MCP endpoint returned HTTP {}", status)
                } else {
                    format!("Remote MCP endpoint returned HTTP {}: {}", status, detail)
                };
                let sanitized = sanitize_proxy_error(&message, &config);
                let err_frame = jsonrpc_error(id, JSONRPC_INTERNAL_ERROR, &sanitized);
                write_rpc_frame(&mut writer, &err_frame).await?;
            }
            continue;
        }

        let content_type = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_ascii_lowercase();

        let effective_response_cap = if is_file_read {
            max_line_bytes.min(file_read_http_body_limit(options.max_file_bytes))
        } else {
            max_line_bytes
        };

        if content_type.starts_with("text/event-stream") {
            let mut parser = SseEventParser::new(effective_response_cap);
            let mut resp = response;
            let mut stream_err: Option<String> = None;
            let stream_started = Instant::now();
            let mut total_stream_bytes: usize = 0;

            loop {
                let Some(remaining_total) = sse_total_timeout.checked_sub(stream_started.elapsed())
                else {
                    stream_err = Some(format!(
                        "Remote MCP SSE stream exceeded maximum total duration ({}s)",
                        sse_total_timeout.as_secs()
                    ));
                    break;
                };
                if remaining_total.is_zero() {
                    stream_err = Some(format!(
                        "Remote MCP SSE stream exceeded maximum total duration ({}s)",
                        sse_total_timeout.as_secs()
                    ));
                    break;
                }
                let wait_budget = sse_idle_timeout.min(remaining_total);

                let next_chunk = tokio::select! {
                    biased;
                    () = &mut shutdown => {
                        tracing::info!("mcp remote proxy shutting down cleanly during SSE stream");
                        break 'outer;
                    }
                    res = tokio::time::timeout(wait_budget, resp.chunk()) => res,
                };

                match next_chunk {
                    Ok(Ok(Some(chunk))) => {
                        total_stream_bytes = total_stream_bytes.saturating_add(chunk.len());
                        if total_stream_bytes > sse_max_total_bytes {
                            stream_err = Some(format!(
                                "Remote MCP SSE stream exceeded maximum total byte limit ({} bytes)",
                                sse_max_total_bytes
                            ));
                            break;
                        }
                        match parser.push_bytes(&chunk) {
                            Ok(events) => {
                                for event_data in events {
                                    if let Ok(mut frame) =
                                        serde_json::from_str::<Value>(&event_data)
                                    {
                                        filter_proxy_remote_response_frame(
                                            &mut frame,
                                            options.allow_mutations,
                                        );
                                        if is_file_read {
                                            enforce_proxy_remote_file_cap(
                                                &mut frame,
                                                options.max_file_bytes,
                                            );
                                        }
                                        write_rpc_frame(&mut writer, &frame).await?;
                                    }
                                }
                            }
                            Err(err) => {
                                stream_err = Some(sanitize_cli_error(&err, Some(&config)));
                                break;
                            }
                        }
                    }
                    Ok(Ok(None)) => match parser.finish() {
                        Ok(events) => {
                            for event_data in events {
                                if let Ok(mut frame) = serde_json::from_str::<Value>(&event_data) {
                                    filter_proxy_remote_response_frame(
                                        &mut frame,
                                        options.allow_mutations,
                                    );
                                    if is_file_read {
                                        enforce_proxy_remote_file_cap(
                                            &mut frame,
                                            options.max_file_bytes,
                                        );
                                    }
                                    write_rpc_frame(&mut writer, &frame).await?;
                                }
                            }
                            break;
                        }
                        Err(err) => {
                            stream_err = Some(sanitize_cli_error(&err, Some(&config)));
                            break;
                        }
                    },
                    Ok(Err(err)) => {
                        stream_err = Some(sanitize_proxy_error(&err.to_string(), &config));
                        break;
                    }
                    Err(_) => {
                        if stream_started.elapsed() >= sse_total_timeout {
                            stream_err = Some(format!(
                                "Remote MCP SSE stream exceeded maximum total duration ({}s)",
                                sse_total_timeout.as_secs()
                            ));
                        } else {
                            stream_err = Some(format!(
                                "Remote MCP SSE stream timed out after {}s of inactivity",
                                sse_idle_timeout.as_secs()
                            ));
                        }
                        break;
                    }
                }
            }

            if let Some(msg) = stream_err {
                if let Some(id) = request_id {
                    let err_frame = jsonrpc_error(id, JSONRPC_INTERNAL_ERROR, &msg);
                    write_rpc_frame(&mut writer, &err_frame).await?;
                }
            }
        } else {
            let body_res = tokio::select! {
                biased;
                () = &mut shutdown => {
                    tracing::info!("mcp remote proxy shutting down cleanly during response read");
                    break 'outer;
                }
                res = read_bounded_response_bytes(response, effective_response_cap, sse_idle_timeout) => res,
            };
            let body_bytes = match body_res {
                Ok(bytes) => bytes,
                Err(err) => {
                    if let Some(id) = request_id {
                        let msg = sanitize_proxy_error(&err, &config);
                        let err_frame = jsonrpc_error(id, JSONRPC_INTERNAL_ERROR, &msg);
                        write_rpc_frame(&mut writer, &err_frame).await?;
                    }
                    continue;
                }
            };
            let body_text = match String::from_utf8(body_bytes) {
                Ok(text) => text,
                Err(_) => {
                    if let Some(id) = request_id {
                        let err_frame = jsonrpc_error(
                            id,
                            JSONRPC_INTERNAL_ERROR,
                            "Invalid UTF-8 returned by remote MCP endpoint",
                        );
                        write_rpc_frame(&mut writer, &err_frame).await?;
                    }
                    continue;
                }
            };
            let trimmed = body_text.trim();
            if trimmed.is_empty() {
                continue;
            }
            match serde_json::from_str::<Value>(trimmed) {
                Ok(mut frame) => {
                    filter_proxy_remote_response_frame(&mut frame, options.allow_mutations);
                    if is_file_read {
                        enforce_proxy_remote_file_cap(&mut frame, options.max_file_bytes);
                    }
                    write_rpc_frame(&mut writer, &frame).await?;
                }
                Err(err) => {
                    if let Some(id) = request_id {
                        let msg = format!("Invalid JSON returned by remote MCP endpoint: {}", err);
                        let err_frame = jsonrpc_error(
                            id,
                            JSONRPC_INTERNAL_ERROR,
                            &sanitize_proxy_error(&msg, &config),
                        );
                        write_rpc_frame(&mut writer, &err_frame).await?;
                    }
                }
            }
        }
    }

    writer.flush().await?;
    Ok(())
}

struct McpServer<'a> {
    context: &'a CommandContext,
    options: McpServerOptions,
}

impl<'a> McpServer<'a> {
    fn new(context: &'a CommandContext, options: McpServerOptions) -> Self {
        Self { context, options }
    }

    async fn handle_raw_message(&self, raw: &str) -> Option<Value> {
        let parsed: Value = match serde_json::from_str(raw) {
            Ok(val) => val,
            Err(err) => {
                return Some(jsonrpc_error(
                    Value::Null,
                    JSONRPC_PARSE_ERROR,
                    &format!("Parse error: {}", err),
                ));
            }
        };

        let Some(obj) = parsed.as_object() else {
            return Some(jsonrpc_error(
                Value::Null,
                JSONRPC_INVALID_REQUEST,
                "JSON-RPC request must be a JSON object",
            ));
        };

        let id = match obj.get("id") {
            None => None,
            Some(val) if val.is_string() || val.is_number() || val.is_null() => Some(val.clone()),
            Some(_) => {
                return Some(jsonrpc_error(
                    Value::Null,
                    JSONRPC_INVALID_REQUEST,
                    "JSON-RPC 'id' must be a string, number, or null",
                ));
            }
        };

        let version_ok = obj
            .get("jsonrpc")
            .and_then(Value::as_str)
            .is_some_and(|v| v == "2.0");
        if !version_ok {
            return Some(jsonrpc_error(
                id.unwrap_or(Value::Null),
                JSONRPC_INVALID_REQUEST,
                "JSON-RPC 'jsonrpc' field must be \"2.0\"",
            ));
        }

        let Some(method) = obj
            .get("method")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|m| !m.is_empty())
        else {
            return Some(jsonrpc_error(
                id.unwrap_or(Value::Null),
                JSONRPC_INVALID_REQUEST,
                "JSON-RPC 'method' must be a non-empty string",
            ));
        };

        let params = obj.get("params").cloned();
        self.dispatch_method(method, params, id).await
    }

    async fn dispatch_method(
        &self,
        method: &str,
        params: Option<Value>,
        id: Option<Value>,
    ) -> Option<Value> {
        // Notification semantics: never emit a response frame for notifications.
        if matches!(
            method,
            "notifications/initialized" | "notifications/cancelled"
        ) {
            tracing::debug!(method, "accepted mcp notification");
            return None;
        }
        let Some(request_id) = id else {
            tracing::debug!(method, "ignoring json-rpc notification without id");
            return None;
        };

        let outcome: std::result::Result<Value, (i64, String)> = match method {
            "initialize" => Ok(self.handle_initialize(params.as_ref())),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(self.handle_tools_list()),
            "tools/call" => self.handle_tools_call(params).await,
            "resources/list" => Ok(self.handle_resources_list()),
            "resources/read" => self.handle_resources_read(params).await,
            "prompts/list" => Ok(self.handle_prompts_list()),
            "prompts/get" => self.handle_prompts_get(params),
            _ => Err((
                JSONRPC_METHOD_NOT_FOUND,
                format!("Method not found: {}", method),
            )),
        };

        Some(match outcome {
            Ok(result) => json!({
                "jsonrpc": "2.0",
                "id": request_id,
                "result": result,
            }),
            Err((code, message)) => jsonrpc_error(request_id, code, &message),
        })
    }

    fn handle_initialize(&self, params: Option<&Value>) -> Value {
        let requested = params
            .and_then(Value::as_object)
            .and_then(|obj| obj.get("protocolVersion"))
            .and_then(Value::as_str);
        let protocol_version = negotiate_protocol_version(requested);
        let instructions = if self.options.allow_mutations {
            "Aelion Cloud MCP server running with --allow-mutations enabled. Read-only fleet inspection tools plus guarded operational tools (server_power, server_command, group_scale, create_server_backup, trigger_template_rollout, drain_node, undrain_node, drain_group_capacity, transfer_aero_player, prefetch_plugin, and confirmed restore_server_backup) are available. Destructive delete/wipe/revoke operations are disabled."
        } else {
            "Aelion Cloud MCP server running in read-only mode (default). Only non-mutating fleet inspection tools, resources, and prompts are enabled. Restart with --allow-mutations to opt into guarded operational tools."
        };

        json!({
            "protocolVersion": protocol_version,
            "capabilities": {
                "tools": { "listChanged": false },
                "resources": { "subscribe": false, "listChanged": false },
                "prompts": { "listChanged": false },
            },
            "serverInfo": {
                "name": "aecli",
                "version": env!("CARGO_PKG_VERSION"),
            },
            "instructions": instructions,
        })
    }

    fn handle_tools_list(&self) -> Value {
        let mut tools = read_only_tool_definitions();
        if self.options.allow_mutations {
            tools.extend(mutating_tool_definitions());
        }
        json!({ "tools": tools })
    }

    async fn handle_tools_call(
        &self,
        params: Option<Value>,
    ) -> std::result::Result<Value, (i64, String)> {
        let Some(obj) = params.and_then(|v| v.as_object().cloned()) else {
            return Err((
                JSONRPC_INVALID_PARAMS,
                "tools/call params must be a JSON object".to_string(),
            ));
        };

        let Some(name) = obj
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|v| !v.is_empty())
        else {
            return Err((
                JSONRPC_INVALID_PARAMS,
                "tools/call requires a non-empty string 'name'".to_string(),
            ));
        };

        let arguments = match obj.get("arguments") {
            None | Some(Value::Null) => Map::new(),
            Some(Value::Object(map)) => map.clone(),
            Some(_) => {
                return Err((
                    JSONRPC_INVALID_PARAMS,
                    "tools/call 'arguments' must be a JSON object".to_string(),
                ));
            }
        };

        if is_mutating_tool(name) && !self.options.allow_mutations {
            return Ok(tool_error_result(&format!(
                "Tool '{}' is disabled in read-only mode. Restart 'aecli mcp serve' with --allow-mutations to enable guarded operational tools.",
                name
            )));
        }

        if !is_known_tool(name) {
            return Err((JSONRPC_INVALID_PARAMS, format!("Unknown tool: {}", name)));
        }

        match self.execute_tool(name, &arguments).await {
            Ok(data) => Ok(tool_success_result(&data)),
            Err(err) => {
                let active_config = self.context.load_config().ok();
                let sanitized = sanitize_cli_error(&err, active_config.as_ref());
                Ok(tool_error_result(&sanitized))
            }
        }
    }

    async fn execute_tool(&self, name: &str, args: &Map<String, Value>) -> Result<Value> {
        match name {
            "health_check" => self.tool_health_check().await,
            "list_nodes" => {
                let client = self.authed_client()?;
                let nodes: Vec<Node> = client.get("/api/nodes").await?;
                Ok(serde_json::to_value(nodes)?)
            }
            "get_node" => {
                let node_id = required_string_arg(args, "node_id")?;
                let encoded = ApiClient::encode_path_segment(&node_id)?;
                let client = self.authed_client()?;
                let node: Node = client.get(&format!("/api/nodes/{}", encoded)).await?;
                Ok(serde_json::to_value(node)?)
            }
            "list_servers" => self.tool_list_servers(args).await,
            "get_server" => {
                let server_id = required_string_arg(args, "server_id")?;
                let encoded = ApiClient::encode_path_segment(&server_id)?;
                let client = self.authed_client()?;
                let server: Server = client.get(&format!("/api/servers/{}", encoded)).await?;
                Ok(serde_json::to_value(server)?)
            }
            "get_server_logs" => self.tool_get_server_logs(args).await,
            "list_groups" => {
                let client = self.authed_client()?;
                let groups: Vec<ServerGroup> = client.get("/api/groups").await?;
                Ok(serde_json::to_value(groups)?)
            }
            "get_group" => {
                let group_id = required_string_arg(args, "group_id")?;
                let encoded = ApiClient::encode_path_segment(&group_id)?;
                let client = self.authed_client()?;
                let group: ServerGroup = client.get(&format!("/api/groups/{}", encoded)).await?;
                Ok(serde_json::to_value(group)?)
            }
            "list_templates" => {
                let client = self.authed_client()?;
                let templates: Vec<Template> = client.get("/api/templates").await?;
                Ok(serde_json::to_value(templates)?)
            }
            "get_template" => {
                let template_id = required_string_arg(args, "template_id")?;
                let encoded = ApiClient::encode_path_segment(&template_id)?;
                let client = self.authed_client()?;
                let template: Template = client.get(&format!("/api/templates/{}", encoded)).await?;
                Ok(serde_json::to_value(template)?)
            }
            "list_server_files" => self.tool_list_server_files(args).await,
            "read_server_file" => self.tool_read_server_file(args).await,
            "list_plugins" => {
                let client = self.authed_client()?;
                let plugins: AelionPluginsResponse = client.get("/api/plugins/aelion").await?;
                Ok(serde_json::to_value(plugins)?)
            }
            "list_aero_proxies" => self.tool_list_aero_proxies(args).await,
            "list_server_backups" => {
                let server_id = required_string_arg(args, "server_id")?;
                let encoded = ApiClient::encode_path_segment(&server_id)?;
                let client = self.authed_client()?;
                let backups: Vec<ServerBackup> = client
                    .get(&format!("/api/servers/{}/backups", encoded))
                    .await?;
                Ok(serde_json::to_value(backups)?)
            }
            "list_audit_logs" => self.tool_list_audit_logs(args).await,
            "list_jobs" => {
                let client = self.authed_client()?;
                let jobs: Vec<JobInfo> = client.get("/api/jobs").await?;
                Ok(serde_json::to_value(jobs)?)
            }
            "get_node_inventory" => self.tool_get_node_inventory(args).await,
            "list_aero_players" => self.tool_list_aero_players(args).await,
            "list_template_files" => self.tool_list_template_files(args).await,
            "read_template_file" => self.tool_read_template_file(args).await,
            "get_server_metrics" => self.tool_get_server_metrics(args).await,
            "get_fleet_metrics" => self.tool_get_fleet_metrics(args).await,
            "get_update_status" => self.tool_get_update_status(args).await,
            "list_alerts" => {
                let client = self.authed_client()?;
                let alerts: Vec<NotificationChannel> =
                    client.get("/api/notifications/channels").await?;
                let redacted: Vec<NotificationChannel> =
                    alerts.iter().map(NotificationChannel::redacted).collect();
                Ok(serde_json::to_value(redacted)?)
            }
            "list_schedules" => {
                let client = self.authed_client()?;
                let schedules: Vec<ScheduledTask> = client.get("/api/schedules").await?;
                Ok(serde_json::to_value(schedules)?)
            }
            "server_power" => self.tool_server_power(args).await,
            "server_command" => self.tool_server_command(args).await,
            "group_scale" => self.tool_group_scale(args).await,
            "create_server_backup" => self.tool_create_server_backup(args).await,
            "trigger_template_rollout" => self.tool_trigger_template_rollout(args).await,
            "drain_node" => self.tool_drain_node(args).await,
            "undrain_node" => self.tool_undrain_node(args).await,
            "drain_group_capacity" => self.tool_drain_group_capacity(args).await,
            "transfer_aero_player" => self.tool_transfer_aero_player(args).await,
            "prefetch_plugin" => self.tool_prefetch_plugin(args).await,
            "restore_server_backup" => self.tool_restore_server_backup(args).await,
            _ => Err(CliError::Config(format!("Unknown tool: {}", name))),
        }
    }

    fn authed_client(&self) -> Result<ApiClient> {
        let config = self.context.require_auth()?;
        Ok(ApiClient::new(config))
    }

    async fn tool_health_check(&self) -> Result<Value> {
        let config = self.context.load_config()?;
        let client = ApiClient::new(config.clone());

        let started = Instant::now();
        let health: PublicHealth = client.get("/api/health").await?;
        let latency_ms = started.elapsed().as_millis() as u64;

        let auth_method = if !config.is_authenticated() {
            "none"
        } else {
            match config.auth_kind() {
                AuthKind::Jwt => "jwt",
                AuthKind::ApiKey => "api_key",
            }
        };

        let mut auth_info = json!({
            "authenticated": config.is_authenticated(),
            "valid": false,
            "method": auth_method,
        });
        let mut detailed_health: Option<DetailedHealth> = None;

        if config.is_authenticated() {
            match client.get::<User>("/api/auth/me").await {
                Ok(user) => {
                    auth_info["valid"] = json!(true);
                    auth_info["user"] = json!({
                        "id": user.id,
                        "username": user.username,
                        "role": user.role,
                        "permissions": user.permissions,
                    });
                    detailed_health = client
                        .get::<DetailedHealth>("/api/health/detailed")
                        .await
                        .ok();
                }
                Err(err) => {
                    auth_info["error"] = json!(sanitize_cli_error(&err, Some(&config)));
                }
            }
        }

        let mut payload = json!({
            "host": config.host,
            "profile": config.selected_profile,
            "latencyMs": latency_ms,
            "health": health,
            "auth": auth_info,
        });
        if let Some(detailed) = detailed_health {
            payload["detailedHealth"] = serde_json::to_value(detailed)?;
        }
        Ok(payload)
    }

    async fn tool_list_servers(&self, args: &Map<String, Value>) -> Result<Value> {
        let client = self.authed_client()?;
        let mut params = Vec::new();
        if let Some(node_id) = optional_string_arg(args, "node_id")? {
            params.push(("nodeId", node_id));
        }
        if let Some(group_id) = optional_string_arg(args, "group_id")? {
            params.push(("groupId", group_id));
        }
        if let Some(server_type) = optional_string_arg(args, "type")? {
            params.push(("type", server_type));
        }
        if let Some(status) = optional_string_arg(args, "status")? {
            params.push(("status", status));
        }
        let endpoint = if params.is_empty() {
            "/api/servers".to_string()
        } else {
            ApiClient::build_query_path("/api/servers", &params)?
        };
        let servers: Vec<Server> = client.get(&endpoint).await?;
        Ok(serde_json::to_value(servers)?)
    }

    async fn tool_get_server_logs(&self, args: &Map<String, Value>) -> Result<Value> {
        let server_id = required_string_arg(args, "server_id")?;
        let _ = ApiClient::encode_path_segment(&server_id)?;
        let requested_lines = optional_i64_arg(args, "lines")?;
        let lines = clamp_i64_to_usize(
            requested_lines,
            self.options.max_log_lines,
            1,
            self.options.max_log_lines,
        );

        let client = self.authed_client()?;
        let endpoint = ApiClient::build_query_path(
            "/api/logs/system",
            &[
                ("limit", lines.to_string()),
                ("serverId", server_id.trim().to_string()),
            ],
        )?;
        let logs: SystemLogList = client.get(&endpoint).await?;
        Ok(serde_json::to_value(logs)?)
    }

    async fn tool_list_server_files(&self, args: &Map<String, Value>) -> Result<Value> {
        let server_id = required_string_arg(args, "server_id")?;
        let encoded_id = ApiClient::encode_path_segment(&server_id)?;
        let raw_path = optional_string_arg(args, "path")?.unwrap_or_default();
        let normalized = validate_server_file_path(&raw_path, true)?;

        let client = self.authed_client()?;
        let endpoint = if normalized.is_empty() {
            format!("/api/servers/{}/files", encoded_id)
        } else {
            ApiClient::build_query_path(
                &format!("/api/servers/{}/files", encoded_id),
                &[("path", normalized.clone())],
            )?
        };
        let raw: Value = client.get(&endpoint).await?;
        let entries = parse_server_file_entries(raw)?;
        Ok(json!({
            "serverId": server_id.trim(),
            "path": if normalized.is_empty() { "/" } else { &normalized },
            "entries": entries,
        }))
    }

    async fn tool_read_server_file(&self, args: &Map<String, Value>) -> Result<Value> {
        let server_id = required_string_arg(args, "server_id")?;
        let encoded_id = ApiClient::encode_path_segment(&server_id)?;
        let raw_path = required_string_arg(args, "path")?;
        let normalized = validate_server_file_path(&raw_path, false)?;

        if is_blocked_secret_file(&normalized) {
            return Err(CliError::Forbidden(format!(
                "Reading protected Aelion credential file '{}' is blocked by MCP security policy",
                normalized
            )));
        }

        let client = self.authed_client()?;
        let endpoint = ApiClient::build_query_path(
            &format!("/api/servers/{}/files/content", encoded_id),
            &[("path", normalized.clone())],
        )?;
        let http_limit = file_read_http_body_limit(self.options.max_file_bytes);
        let file: FileContentResponse = client.get_with_limit(&endpoint, http_limit).await?;
        let reported_bytes = file
            .size
            .and_then(|size| usize::try_from(size).ok())
            .unwrap_or(0);
        let actual_bytes = file.content.len().max(reported_bytes);
        if actual_bytes > self.options.max_file_bytes {
            return Err(CliError::Config(format!(
                "File '{}' exceeds max_file_bytes limit ({} bytes > {} bytes)",
                normalized, actual_bytes, self.options.max_file_bytes
            )));
        }
        Ok(serde_json::to_value(file)?)
    }

    async fn tool_list_aero_proxies(&self, args: &Map<String, Value>) -> Result<Value> {
        let client = self.authed_client()?;
        if let Some(proxy_id) = optional_string_arg(args, "proxy_id")? {
            let encoded = ApiClient::encode_path_segment(&proxy_id)?;
            let proxy: Server = client.get(&format!("/api/servers/{}", encoded)).await?;
            let topology: ProxyChildrenResponse = client
                .get(&format!("/api/servers/{}/proxy-children", encoded))
                .await?;
            return Ok(json!({
                "proxy": proxy,
                "children": topology.children,
                "occupiedBackends": topology.occupied_backends,
            }));
        }

        let endpoint =
            ApiClient::build_query_path("/api/servers", &[("type", "proxy".to_string())])?;
        let proxies: Vec<Server> = client.get(&endpoint).await?;
        let relations: Vec<ProxyRelationEdge> = client
            .get("/api/servers/proxy-relations")
            .await
            .unwrap_or_default();

        Ok(json!({
            "proxies": proxies,
            "relations": relations,
        }))
    }

    async fn tool_list_audit_logs(&self, args: &Map<String, Value>) -> Result<Value> {
        let limit = clamp_i64_to_usize(
            optional_i64_arg(args, "limit")?,
            DEFAULT_AUDIT_LOG_LIMIT,
            1,
            MAX_AUDIT_LOG_LIMIT,
        );
        let mut params = vec![("limit", limit.to_string()), ("offset", "0".to_string())];
        if let Some(resource) = optional_string_arg(args, "resource")? {
            params.push(("resource", resource));
        }
        if let Some(action) = optional_string_arg(args, "action")? {
            params.push(("action", action));
        }

        let client = self.authed_client()?;
        let endpoint = ApiClient::build_query_path("/api/logs/audit", &params)?;
        let audit: AuditLogList = client.get(&endpoint).await?;
        Ok(serde_json::to_value(audit)?)
    }

    async fn tool_server_power(&self, args: &Map<String, Value>) -> Result<Value> {
        let server_id = required_string_arg(args, "server_id")?;
        let encoded = ApiClient::encode_path_segment(&server_id)?;
        let action = required_string_arg(args, "action")?
            .trim()
            .to_ascii_lowercase();
        if !matches!(action.as_str(), "start" | "stop" | "restart") {
            return Err(CliError::Config(
                "Invalid power action. Allowed values: start, stop, restart".to_string(),
            ));
        }

        let client = self.authed_client()?;
        let response: Value = client
            .post(&format!("/api/servers/{}/{}", encoded, action), &json!({}))
            .await?;
        Ok(json!({
            "status": "ok",
            "serverId": server_id.trim(),
            "action": action,
            "response": response,
        }))
    }

    async fn tool_server_command(&self, args: &Map<String, Value>) -> Result<Value> {
        let server_id = required_string_arg(args, "server_id")?;
        let encoded = ApiClient::encode_path_segment(&server_id)?;
        let raw_command = required_string_arg(args, "command")?;
        if raw_command.chars().any(char::is_control) {
            return Err(CliError::Config(
                "Console command must be a single line without control characters".to_string(),
            ));
        }
        let command = raw_command.trim().to_string();
        if command.is_empty() {
            return Err(CliError::Config(
                "Console command cannot be empty".to_string(),
            ));
        }
        if command.len() > MAX_CONSOLE_COMMAND_LEN {
            return Err(CliError::Config(format!(
                "Console command exceeds maximum length of {} bytes",
                MAX_CONSOLE_COMMAND_LEN
            )));
        }

        let config = self.context.require_auth()?;
        let client = ApiClient::new(config.clone());
        if config.is_api_key_auth() {
            let body = RestConsoleCommandRequest {
                command: command.clone(),
            };
            let resp: RestConsoleCommandResponse = client
                .post(&format!("/api/servers/{}/command", encoded), &body)
                .await?;
            if !resp.success {
                return Err(CliError::Api(
                    resp.error
                        .unwrap_or_else(|| "Console command failed".to_string()),
                ));
            }
        } else {
            let body = ConsoleCommandRequest {
                server_id: server_id.trim().to_string(),
                command: command.clone(),
            };
            let resp: ConsoleCommandResult = client
                .post_connect_json(
                    "/rpc/aelion.cloud.v2.PanelService/SendConsoleCommand",
                    &body,
                )
                .await?;
            if !resp.success {
                return Err(CliError::Api(
                    resp.error
                        .unwrap_or_else(|| "Console command failed".to_string()),
                ));
            }
        }

        Ok(json!({
            "status": "ok",
            "serverId": server_id.trim(),
            "command": command,
            "success": true,
        }))
    }

    async fn tool_group_scale(&self, args: &Map<String, Value>) -> Result<Value> {
        let group_id = required_string_arg(args, "group_id")?;
        let encoded = ApiClient::encode_path_segment(&group_id)?;
        let min_i64 = required_i64_arg(args, "min_instances")?;
        let max_i64 = required_i64_arg(args, "max_instances")?;
        let enabled = optional_bool_arg(args, "enabled")?;

        if min_i64 < 0 || max_i64 < 0 {
            return Err(CliError::Config(
                "min_instances and max_instances cannot be negative".to_string(),
            ));
        }
        if min_i64 > max_i64 {
            return Err(CliError::Config(
                "min_instances cannot be greater than max_instances".to_string(),
            ));
        }
        let min_instances = i32::try_from(min_i64)
            .map_err(|_| CliError::Config("min_instances is out of range".to_string()))?;
        let max_instances = i32::try_from(max_i64)
            .map_err(|_| CliError::Config("max_instances is out of range".to_string()))?;

        let client = self.authed_client()?;
        let existing: ServerGroup = client.get(&format!("/api/groups/{}", encoded)).await?;
        let mut scaling = existing.scaling;
        scaling.min_instances = min_instances;
        scaling.max_instances = max_instances;
        if let Some(flag) = enabled {
            scaling.enabled = flag;
        }

        let updated: ServerGroup = client
            .put(
                &format!("/api/groups/{}", encoded),
                &json!({ "scaling": scaling }),
            )
            .await?;
        Ok(serde_json::to_value(updated)?)
    }

    async fn tool_create_server_backup(&self, args: &Map<String, Value>) -> Result<Value> {
        let server_id = required_string_arg(args, "server_id")?;
        let encoded = ApiClient::encode_path_segment(&server_id)?;
        let backup_name = match args.get("name") {
            None | Some(Value::Null) => None,
            Some(Value::String(raw)) => {
                if raw.chars().any(char::is_control) {
                    return Err(CliError::Config(
                        "Backup name must not contain control characters".to_string(),
                    ));
                }
                let trimmed = raw.trim();
                if trimmed.is_empty() {
                    return Err(CliError::Config("Backup name cannot be empty".to_string()));
                }
                if trimmed.len() > MAX_BACKUP_NAME_LEN {
                    return Err(CliError::Config(format!(
                        "Backup name exceeds maximum length of {} bytes",
                        MAX_BACKUP_NAME_LEN
                    )));
                }
                Some(trimmed.to_string())
            }
            Some(_) => {
                return Err(CliError::Config(
                    "Backup 'name' must be a string".to_string(),
                ));
            }
        };

        let mut body = Map::new();
        body.insert(
            "options".to_string(),
            json!({
                "includeWorlds": true,
                "includeLogs": false,
                "includeCache": false,
                "compress": true,
            }),
        );
        if let Some(name) = &backup_name {
            body.insert("name".to_string(), json!(name));
        }

        let client = self.authed_client()?;
        let result: Value = client
            .post(
                &format!("/api/servers/{}/backups", encoded),
                &Value::Object(body),
            )
            .await?;
        Ok(json!({
            "status": "ok",
            "serverId": server_id.trim(),
            "name": backup_name,
            "backup": result,
        }))
    }

    async fn tool_get_node_inventory(&self, args: &Map<String, Value>) -> Result<Value> {
        let node_id = required_string_arg_any(args, &["node_id", "nodeId"])?;
        let encoded = ApiClient::encode_path_segment(&node_id)?;
        let client = self.authed_client()?;
        let inventory: Value = client
            .get(&format!("/api/nodes/{}/inventory", encoded))
            .await?;
        Ok(inventory)
    }

    async fn tool_list_aero_players(&self, args: &Map<String, Value>) -> Result<Value> {
        let mut params = Vec::new();
        if let Some(server_id) = optional_string_arg_any(args, &["server_id", "serverId"])? {
            params.push(("serverId", server_id));
        }
        if let Some(group_id) = optional_string_arg_any(args, &["group_id", "groupId"])? {
            params.push(("groupId", group_id));
        }
        if let Some(search) = optional_string_arg(args, "search")? {
            params.push(("search", search));
        }
        let endpoint = if params.is_empty() {
            "/api/players".to_string()
        } else {
            ApiClient::build_query_path("/api/players", &params)?
        };
        let client = self.authed_client()?;
        let players: NetworkPlayersResponse = client.get(&endpoint).await?;
        Ok(serde_json::to_value(players)?)
    }

    async fn tool_list_template_files(&self, args: &Map<String, Value>) -> Result<Value> {
        let template_id = required_string_arg_any(args, &["template_id", "templateId"])?;
        let encoded_id = ApiClient::encode_path_segment(&template_id)?;
        let raw_path = optional_string_arg(args, "path")?.unwrap_or_default();
        let normalized = validate_server_file_path(&raw_path, true)?;

        let client = self.authed_client()?;
        let listing: TemplateFilesResult = client
            .get(&format!("/api/templates/{}/files", encoded_id))
            .await?;
        let filtered: Vec<_> = if normalized.is_empty() {
            listing.files
        } else {
            let prefix = format!("{}/", normalized);
            listing
                .files
                .into_iter()
                .filter(|item| item.path == normalized || item.path.starts_with(&prefix))
                .collect()
        };
        Ok(json!({
            "templateId": template_id.trim(),
            "path": if normalized.is_empty() { "/" } else { &normalized },
            "fileCount": filtered.len(),
            "totalSize": listing.total_size,
            "files": filtered,
        }))
    }

    async fn tool_read_template_file(&self, args: &Map<String, Value>) -> Result<Value> {
        let template_id = required_string_arg_any(args, &["template_id", "templateId"])?;
        let encoded_id = ApiClient::encode_path_segment(&template_id)?;
        let raw_path = required_string_arg(args, "path")?;
        let normalized = validate_server_file_path(&raw_path, false)?;

        if is_blocked_secret_file(&normalized) {
            return Err(CliError::Forbidden(format!(
                "Reading protected Aelion credential file '{}' is blocked by MCP security policy",
                normalized
            )));
        }

        let encoded_path = ApiClient::encode_path_segments(&normalized);
        let client = self.authed_client()?;
        let http_limit = file_read_http_body_limit(self.options.max_file_bytes);
        let file: FileContentResponse = client
            .get_with_limit(
                &format!(
                    "/api/templates/{}/files/{}/content",
                    encoded_id, encoded_path
                ),
                http_limit,
            )
            .await?;
        let reported_bytes = file
            .size
            .and_then(|size| usize::try_from(size).ok())
            .unwrap_or(0);
        let actual_bytes = file.content.len().max(reported_bytes);
        if actual_bytes > self.options.max_file_bytes {
            return Err(CliError::Config(format!(
                "File '{}' exceeds max_file_bytes limit ({} bytes > {} bytes)",
                normalized, actual_bytes, self.options.max_file_bytes
            )));
        }
        Ok(serde_json::to_value(file)?)
    }

    async fn tool_get_server_metrics(&self, args: &Map<String, Value>) -> Result<Value> {
        let server_id = required_string_arg_any(args, &["server_id", "serverId"])?;
        let encoded = ApiClient::encode_path_segment(&server_id)?;
        let range = validate_metrics_range(optional_string_arg(args, "range")?)?;
        let endpoint = match range {
            Some(r) => ApiClient::build_query_path(
                &format!("/api/servers/{}/metrics", encoded),
                &[("range", r)],
            )?,
            None => format!("/api/servers/{}/metrics", encoded),
        };
        let client = self.authed_client()?;
        client.get(&endpoint).await
    }

    async fn tool_get_fleet_metrics(&self, args: &Map<String, Value>) -> Result<Value> {
        let range = validate_metrics_range(optional_string_arg(args, "range")?)?;
        let endpoint = match range {
            Some(r) => ApiClient::build_query_path("/api/metrics/fleet", &[("range", r)])?,
            None => "/api/metrics/fleet".to_string(),
        };
        let client = self.authed_client()?;
        client.get(&endpoint).await
    }

    async fn tool_get_update_status(&self, args: &Map<String, Value>) -> Result<Value> {
        let channel = optional_string_arg(args, "channel")?.map(|v| v.to_ascii_lowercase());
        if let Some(ref ch) = channel {
            if !matches!(ch.as_str(), "stable" | "rc" | "nightly") {
                return Err(CliError::Config(
                    "Invalid update channel. Allowed values: stable, rc, nightly".to_string(),
                ));
            }
        }
        let endpoint = match channel {
            Some(ch) => {
                ApiClient::build_query_path("/api/system/update-status", &[("channel", ch)])?
            }
            None => "/api/system/update-status".to_string(),
        };
        let client = self.authed_client()?;
        client.get(&endpoint).await
    }

    async fn tool_trigger_template_rollout(&self, args: &Map<String, Value>) -> Result<Value> {
        let group_id = required_string_arg_any(args, &["group_id", "groupId"])?;
        let encoded = ApiClient::encode_path_segment(&group_id)?;
        let mode = optional_string_arg(args, "mode")?
            .unwrap_or_else(|| "gradual".to_string())
            .to_ascii_lowercase();
        if mode != "gradual" && mode != "full" {
            return Err(CliError::Config(
                "Invalid rollout mode. Allowed values: gradual, full".to_string(),
            ));
        }
        let client = self.authed_client()?;
        let response: Value = client
            .post(
                &format!("/api/groups/{}/template-rollout", encoded),
                &json!({ "mode": mode }),
            )
            .await?;
        Ok(json!({
            "status": "ok",
            "groupId": group_id.trim(),
            "mode": mode,
            "response": response,
        }))
    }

    async fn tool_drain_node(&self, args: &Map<String, Value>) -> Result<Value> {
        let node_id = required_string_arg_any(args, &["node_id", "nodeId"])?;
        let encoded = ApiClient::encode_path_segment(&node_id)?;
        let reason = optional_string_arg(args, "reason")?;
        let stop_standalone = optional_bool_arg_any(args, &["stop_standalone", "stopStandalone"])?;
        let grace_timeout =
            optional_i64_arg_any(args, &["grace_timeout_seconds", "graceTimeoutSeconds"])?;
        if let Some(secs) = grace_timeout {
            if secs < 1 {
                return Err(CliError::Config(
                    "grace_timeout_seconds must be at least 1".to_string(),
                ));
            }
        }

        let mut payload = Map::new();
        if let Some(r) = reason {
            payload.insert("reason".to_string(), json!(r));
        }
        if let Some(stop) = stop_standalone {
            payload.insert("stopStandalone".to_string(), json!(stop));
        }
        if let Some(secs) = grace_timeout {
            payload.insert("graceTimeoutSeconds".to_string(), json!(secs));
        }

        let client = self.authed_client()?;
        client
            .post(
                &format!("/api/nodes/{}/drain", encoded),
                &Value::Object(payload),
            )
            .await
    }

    async fn tool_undrain_node(&self, args: &Map<String, Value>) -> Result<Value> {
        let node_id = required_string_arg_any(args, &["node_id", "nodeId"])?;
        let encoded = ApiClient::encode_path_segment(&node_id)?;
        let client = self.authed_client()?;
        client
            .post(&format!("/api/nodes/{}/drain/stop", encoded), &json!({}))
            .await
    }

    async fn tool_drain_group_capacity(&self, args: &Map<String, Value>) -> Result<Value> {
        let group_id = required_string_arg_any(args, &["group_id", "groupId"])?;
        let encoded = ApiClient::encode_path_segment(&group_id)?;
        let kick_message = optional_string_arg_any(args, &["kick_message", "kickMessage"])?;
        let body = match kick_message {
            Some(msg) => json!({ "kickMessage": msg }),
            None => json!({}),
        };
        let client = self.authed_client()?;
        client
            .post(&format!("/api/groups/{}/drain-capacity", encoded), &body)
            .await
    }

    async fn tool_transfer_aero_player(&self, args: &Map<String, Value>) -> Result<Value> {
        let uuid = required_string_arg(args, "uuid")?;
        let encoded = ApiClient::encode_path_segment(&uuid)?;
        let target_server_id =
            optional_string_arg_any(args, &["target_server_id", "targetServerId", "server_id"])?;
        let target_group_id =
            optional_string_arg_any(args, &["target_group_id", "targetGroupId", "group_id"])?;
        match (&target_server_id, &target_group_id) {
            (None, None) => {
                return Err(CliError::Config(
                    "Specify either target_server_id or target_group_id".to_string(),
                ));
            }
            (Some(_), Some(_)) => {
                return Err(CliError::Config(
                    "Specify only one of target_server_id or target_group_id".to_string(),
                ));
            }
            _ => {}
        }

        let body = PlayerTransferRequest {
            target_server_id,
            target_group_id,
        };
        let client = self.authed_client()?;
        client
            .post(&format!("/api/players/{}/transfer", encoded), &body)
            .await
    }

    async fn tool_prefetch_plugin(&self, args: &Map<String, Value>) -> Result<Value> {
        let package_id = required_string_arg_any(
            args,
            &[
                "package_id",
                "packageId",
                "package",
                "source_id",
                "sourceId",
            ],
        )?;
        let encoded = ApiClient::encode_path_segment(&package_id)?;
        let custom = optional_bool_arg(args, "custom")?.unwrap_or(false);
        let endpoint = if custom {
            format!("/api/plugins/custom/{}/prefetch", encoded)
        } else {
            format!("/api/plugins/aelion/{}/prefetch", encoded)
        };
        let client = self.authed_client()?;
        client.post(&endpoint, &json!({})).await
    }

    async fn tool_restore_server_backup(&self, args: &Map<String, Value>) -> Result<Value> {
        let server_id = required_string_arg_any(args, &["server_id", "serverId"])?;
        let snapshot_id = required_string_arg_any(args, &["snapshot_id", "snapshotId"])?;
        let encoded_server = ApiClient::encode_path_segment(&server_id)?;
        let encoded_snapshot = ApiClient::encode_path_segment(&snapshot_id)?;

        let confirmed = optional_bool_arg(args, "confirm")?;
        if confirmed != Some(true) {
            return Err(CliError::Config(
                "restore_server_backup overwrites server data and requires explicit confirm: true"
                    .to_string(),
            ));
        }

        let create_snapshot =
            optional_bool_arg_any(args, &["create_snapshot", "createSnapshot"])?.unwrap_or(true);
        let auto_start = optional_bool_arg_any(args, &["auto_start", "autoStart"])?.unwrap_or(true);

        let body = json!({
            "options": {
                "createSnapshot": create_snapshot,
                "autoStart": auto_start,
            }
        });
        let client = self.authed_client()?;
        let response: Value = client
            .post(
                &format!(
                    "/api/servers/{}/backups/{}/restore",
                    encoded_server, encoded_snapshot
                ),
                &body,
            )
            .await?;
        Ok(json!({
            "status": "ok",
            "serverId": server_id.trim(),
            "snapshotId": snapshot_id.trim(),
            "response": response,
        }))
    }

    fn handle_resources_list(&self) -> Value {
        json!({
            "resources": [
                {
                    "uri": "aelion://health",
                    "name": "Panel Health",
                    "description": "Aelion Cloud panel health, auth verification, and response latency",
                    "mimeType": "application/json",
                },
                {
                    "uri": "aelion://nodes",
                    "name": "Nodes",
                    "description": "All registered Aelion Cloud nodes with live status and capacity",
                    "mimeType": "application/json",
                },
                {
                    "uri": "aelion://servers",
                    "name": "Servers",
                    "description": "All Aelion Cloud servers with live status",
                    "mimeType": "application/json",
                },
                {
                    "uri": "aelion://groups",
                    "name": "Server Groups",
                    "description": "Auto-scaling server groups and scaling configuration",
                    "mimeType": "application/json",
                },
                {
                    "uri": "aelion://templates",
                    "name": "Templates",
                    "description": "Server templates, revisions, and node sync state",
                    "mimeType": "application/json",
                },
                {
                    "uri": "aelion://plugins",
                    "name": "Plugins",
                    "description": "Built-in Aelion plugin packages and cache versions",
                    "mimeType": "application/json",
                },
                {
                    "uri": "aelion://audit/recent",
                    "name": "Recent Audit Logs",
                    "description": "Latest 25 Aelion Cloud audit log entries",
                    "mimeType": "application/json",
                },
            ]
        })
    }

    async fn handle_resources_read(
        &self,
        params: Option<Value>,
    ) -> std::result::Result<Value, (i64, String)> {
        let Some(uri) = params
            .as_ref()
            .and_then(Value::as_object)
            .and_then(|obj| obj.get("uri"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|v| !v.is_empty())
        else {
            return Err((
                JSONRPC_INVALID_PARAMS,
                "resources/read requires a non-empty string 'uri'".to_string(),
            ));
        };

        let result = match uri {
            "aelion://health" => self.tool_health_check().await,
            "aelion://nodes" => self.execute_tool("list_nodes", &Map::new()).await,
            "aelion://servers" => self.execute_tool("list_servers", &Map::new()).await,
            "aelion://groups" => self.execute_tool("list_groups", &Map::new()).await,
            "aelion://templates" => self.execute_tool("list_templates", &Map::new()).await,
            "aelion://plugins" => self.execute_tool("list_plugins", &Map::new()).await,
            "aelion://audit/recent" => {
                let mut args = Map::new();
                args.insert("limit".to_string(), json!(DEFAULT_AUDIT_LOG_LIMIT));
                self.tool_list_audit_logs(&args).await
            }
            _ => {
                return Err((
                    JSONRPC_RESOURCE_NOT_FOUND,
                    format!("Resource not found: {}", uri),
                ));
            }
        };

        match result {
            Ok(data) => {
                let text = serde_json::to_string_pretty(&data)
                    .map_err(|err| (JSONRPC_INTERNAL_ERROR, err.to_string()))?;
                Ok(json!({
                    "contents": [
                        {
                            "uri": uri,
                            "mimeType": "application/json",
                            "text": text,
                        }
                    ]
                }))
            }
            Err(err) => {
                let active_config = self.context.load_config().ok();
                Err((
                    JSONRPC_INTERNAL_ERROR,
                    sanitize_cli_error(&err, active_config.as_ref()),
                ))
            }
        }
    }

    fn handle_prompts_list(&self) -> Value {
        json!({
            "prompts": [
                {
                    "name": "diagnose-server",
                    "description": "Inspect a server's live status, metrics, console logs, files, and host node health to identify issues",
                    "arguments": [
                        {
                            "name": "server_id",
                            "description": "Target Aelion Cloud server ID",
                            "required": true,
                        }
                    ],
                },
                {
                    "name": "fleet-overview",
                    "description": "Summarize panel health, connected nodes, active servers, live players, and scaling groups",
                    "arguments": [],
                },
                {
                    "name": "audit-review",
                    "description": "Review recent panel audit logs for operational or security anomalies",
                    "arguments": [
                        {
                            "name": "action",
                            "description": "Optional action filter (e.g. access_violation, command)",
                            "required": false,
                        }
                    ],
                },
                {
                    "name": "backup-readiness",
                    "description": "Verify a server's backup history and runtime state before maintenance or upgrades",
                    "arguments": [
                        {
                            "name": "server_id",
                            "description": "Target Aelion Cloud server ID",
                            "required": true,
                        }
                    ],
                },
                {
                    "name": "triage-fleet",
                    "description": "Check panel health, nodes, crashed or errored servers, and recent audit activity",
                    "arguments": [],
                },
                {
                    "name": "capacity-review",
                    "description": "Compare node RAM, disk, and CPU allocations against host hardware and reserved headroom",
                    "arguments": [],
                },
            ]
        })
    }

    fn handle_prompts_get(
        &self,
        params: Option<Value>,
    ) -> std::result::Result<Value, (i64, String)> {
        let Some(obj) = params.as_ref().and_then(Value::as_object) else {
            return Err((
                JSONRPC_INVALID_PARAMS,
                "prompts/get params must be a JSON object".to_string(),
            ));
        };

        let Some(name) = obj
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|v| !v.is_empty())
        else {
            return Err((
                JSONRPC_INVALID_PARAMS,
                "prompts/get requires a non-empty string 'name'".to_string(),
            ));
        };

        let args = obj
            .get("arguments")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();

        match name {
            "diagnose-server" => {
                let server_id = required_string_arg_any(&args, &["server_id", "serverId"])
                    .and_then(|id| {
                        let _ = ApiClient::encode_path_segment(&id)?;
                        Ok(id.trim().to_string())
                    })
                    .map_err(|err| (JSONRPC_INVALID_PARAMS, err.raw_message()))?;
                Ok(prompt_response(
                    &format!("Diagnose server {}", server_id),
                    &format!(
                        "Diagnose Aelion Cloud server `{server_id}`:\n\
                         1. Call `get_server` with `server_id: \"{server_id}\"` to check live status, node placement, players, memory/disk/CPU, and `lastError`.\n\
                         2. Call `get_server_logs` and `get_server_metrics` for `{server_id}` to review recent errors, CPU/RAM pressure, and TPS.\n\
                         3. Call `get_node` and `get_node_inventory` for its host node and `list_server_backups` for `{server_id}`.\n\
                         4. Summarize root causes and concrete next steps."
                    ),
                ))
            }
            "fleet-overview" => Ok(prompt_response(
                "Fleet health, players, and inventory overview",
                "Summarize the current Aelion Cloud fleet:\n\
                 1. Call `health_check`, `list_nodes`, `list_servers`, and `list_groups`.\n\
                 2. Call `list_aero_players` and `get_fleet_metrics` for live player count and fleet resource trends.\n\
                 3. Highlight offline or draining nodes, stopped/errored servers, and group scaling utilization.",
            )),
            "audit-review" => {
                let action = optional_string_arg(&args, "action")
                    .and_then(|opt| match opt {
                        Some(act) => validate_audit_action(&act).map(Some),
                        None => Ok(None),
                    })
                    .map_err(|err| (JSONRPC_INVALID_PARAMS, err.raw_message()))?;
                let text = match action {
                    Some(act) => format!(
                        "Call `list_audit_logs` with `action: \"{}\"` and summarize notable events, actors, and operational or security anomalies.",
                        act
                    ),
                    None => "Call `list_audit_logs` (limit 50) and summarize recent administrative actions, failed access attempts, and anomalies.".to_string(),
                };
                Ok(prompt_response(
                    "Security and operations audit log review",
                    &text,
                ))
            }
            "backup-readiness" => {
                let server_id = required_string_arg_any(&args, &["server_id", "serverId"])
                    .and_then(|id| {
                        let _ = ApiClient::encode_path_segment(&id)?;
                        Ok(id.trim().to_string())
                    })
                    .map_err(|err| (JSONRPC_INVALID_PARAMS, err.raw_message()))?;
                Ok(prompt_response(
                    &format!("Backup readiness check for {}", server_id),
                    &format!(
                        "Verify backup readiness for server `{server_id}`:\n\
                         1. Call `get_server` and `list_server_backups` with `server_id: \"{server_id}\"`.\n\
                         2. Report latest snapshot age, size, compression, and offsite status.\n\
                         3. Recommend whether a fresh snapshot should be created before maintenance or upgrades."
                    ),
                ))
            }
            "triage-fleet" => Ok(prompt_response(
                "Triage Aelion Cloud fleet health, nodes, errored servers, and recent audit logs",
                "Perform a structured Aelion Cloud fleet triage:\n\
                 1. Call `health_check` (or read `aelion://health`) to verify panel reachability, latency, and authentication.\n\
                 2. Call `list_nodes` and flag any disconnected, draining, or high-missed-heartbeat nodes.\n\
                 3. Call `list_servers` and identify crashed, error, or unexpectedly offline servers (plus any non-empty `lastError`).\n\
                 4. Call `list_audit_logs` (limit 25) and `list_jobs` to correlate recent operator changes or failed jobs.\n\
                 5. Summarize top anomalies by severity with concrete read-only follow-up checks.",
            )),
            "capacity-review" => Ok(prompt_response(
                "Review node RAM, disk, and CPU allocation vs host hardware",
                "Perform an Aelion Cloud node capacity review:\n\
                 1. Call `list_nodes`, `list_servers`, `list_groups`, and `get_fleet_metrics`.\n\
                 2. For each node, compare `allocatedResources` (RAM, disk, CPU) against host `resources`, `maxAllocatable*`, and `reserved*` limits.\n\
                 3. Identify nodes near saturation (>80% allocated), draining nodes, or groups whose `maxInstances` could exceed available headroom.\n\
                 4. Present a clear per-node utilization table and rebalancing recommendations.",
            )),
            _ => Err((JSONRPC_INVALID_PARAMS, format!("Unknown prompt: {}", name))),
        }
    }
}

fn negotiate_protocol_version(requested: Option<&str>) -> &'static str {
    match requested.map(str::trim).filter(|v| !v.is_empty()) {
        None => PROTOCOL_VERSION_LATEST,
        Some(ver) if ver >= PROTOCOL_VERSION_LATEST => PROTOCOL_VERSION_LATEST,
        Some(_) => PROTOCOL_VERSION_LEGACY,
    }
}

fn prompt_response(description: &str, text: &str) -> Value {
    json!({
        "description": description,
        "messages": [
            {
                "role": "user",
                "content": {
                    "type": "text",
                    "text": text,
                }
            }
        ]
    })
}

fn jsonrpc_error(id: Value, code: i64, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": code,
            "message": redact_secrets(message),
        }
    })
}

fn tool_success_result(data: &Value) -> Value {
    let text = serde_json::to_string_pretty(data).unwrap_or_else(|_| data.to_string());
    json!({
        "content": [
            {
                "type": "text",
                "text": text,
            }
        ],
        "isError": false,
    })
}

fn tool_error_result(message: &str) -> Value {
    json!({
        "content": [
            {
                "type": "text",
                "text": redact_secrets(message),
            }
        ],
        "isError": true,
    })
}

fn sanitize_cli_error(err: &CliError, config: Option<&Config>) -> String {
    let mut text = redact_secrets(&err.raw_message());
    if let Some(cfg) = config {
        for secret in [cfg.token.as_deref(), cfg.refresh_token.as_deref()]
            .into_iter()
            .flatten()
        {
            let trimmed = secret.trim();
            if !trimmed.is_empty() && text.contains(trimmed) {
                text = text.replace(trimmed, "[REDACTED]");
            }
        }
    }
    text
}

fn required_string_arg(args: &Map<String, Value>, key: &str) -> Result<String> {
    match args.get(key) {
        Some(Value::String(s)) if !s.trim().is_empty() => Ok(s.clone()),
        Some(Value::String(_)) => Err(CliError::Config(format!(
            "Parameter '{}' cannot be empty",
            key
        ))),
        _ => Err(CliError::Config(format!(
            "Missing required string parameter '{}'",
            key
        ))),
    }
}

fn optional_string_arg(args: &Map<String, Value>, key: &str) -> Result<Option<String>> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                Ok(None)
            } else {
                Ok(Some(trimmed.to_string()))
            }
        }
        Some(_) => Err(CliError::Config(format!(
            "Parameter '{}' must be a string",
            key
        ))),
    }
}

fn required_i64_arg(args: &Map<String, Value>, key: &str) -> Result<i64> {
    match args.get(key).and_then(Value::as_i64) {
        Some(val) => Ok(val),
        None => Err(CliError::Config(format!(
            "Missing required integer parameter '{}'",
            key
        ))),
    }
}

fn optional_i64_arg(args: &Map<String, Value>, key: &str) -> Result<Option<i64>> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(val) => val
            .as_i64()
            .map(Some)
            .ok_or_else(|| CliError::Config(format!("Parameter '{}' must be an integer", key))),
    }
}

fn required_string_arg_any(args: &Map<String, Value>, keys: &[&str]) -> Result<String> {
    for &key in keys {
        if args.contains_key(key) {
            return required_string_arg(args, key);
        }
    }
    let primary = keys.first().copied().unwrap_or("parameter");
    Err(CliError::Config(format!(
        "Missing required string parameter '{}'",
        primary
    )))
}

fn optional_string_arg_any(args: &Map<String, Value>, keys: &[&str]) -> Result<Option<String>> {
    for &key in keys {
        if let Some(val) = optional_string_arg(args, key)? {
            return Ok(Some(val));
        }
    }
    Ok(None)
}

fn optional_i64_arg_any(args: &Map<String, Value>, keys: &[&str]) -> Result<Option<i64>> {
    for &key in keys {
        if let Some(val) = optional_i64_arg(args, key)? {
            return Ok(Some(val));
        }
    }
    Ok(None)
}

fn optional_bool_arg_any(args: &Map<String, Value>, keys: &[&str]) -> Result<Option<bool>> {
    for &key in keys {
        if let Some(val) = optional_bool_arg(args, key)? {
            return Ok(Some(val));
        }
    }
    Ok(None)
}

fn validate_metrics_range(raw: Option<String>) -> Result<Option<String>> {
    let Some(val) = raw else {
        return Ok(None);
    };
    let lower = val.to_ascii_lowercase();
    if matches!(lower.as_str(), "1h" | "24h" | "7d" | "30d") {
        Ok(Some(lower))
    } else {
        Err(CliError::Config(
            "Invalid metrics range. Allowed values: 1h, 24h, 7d, 30d".to_string(),
        ))
    }
}

fn optional_bool_arg(args: &Map<String, Value>, key: &str) -> Result<Option<bool>> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(val) => val
            .as_bool()
            .map(Some)
            .ok_or_else(|| CliError::Config(format!("Parameter '{}' must be a boolean", key))),
    }
}

fn clamp_i64_to_usize(value: Option<i64>, default: usize, min: usize, max: usize) -> usize {
    match value {
        None => default.clamp(min, max),
        Some(v) if v <= min as i64 => min,
        Some(v) if v >= max as i64 => max,
        Some(v) => v as usize,
    }
}

pub(crate) fn validate_server_file_path(raw: &str, allow_empty: bool) -> Result<String> {
    if raw.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return Err(CliError::Config(
            "Remote file path contains invalid control characters".to_string(),
        ));
    }

    if raw.contains(':') {
        return Err(CliError::Config(
            "Remote file path must not contain ':' (drive prefixes or NTFS alternate data streams)"
                .to_string(),
        ));
    }

    if raw.trim().is_empty() {
        return if allow_empty {
            Ok(String::new())
        } else {
            Err(CliError::Config(
                "Remote file path cannot be empty".to_string(),
            ))
        };
    }

    let unstripped = raw.replace('\\', "/");
    for segment in unstripped.split('/') {
        if segment.is_empty() || segment == "." {
            continue;
        }
        if segment == ".." {
            return Err(CliError::Config(
                "Remote file path must not contain '..' traversal segments".to_string(),
            ));
        }
        if segment.ends_with('.') || segment.ends_with(|c: char| c.is_ascii_whitespace()) {
            return Err(CliError::Config(
                "Remote file path segments must not end with trailing dots or whitespace"
                    .to_string(),
            ));
        }
    }

    let normalized = crate::commands::files::normalize_remote_path(&unstripped);
    if !allow_empty && normalized.is_empty() {
        return Err(CliError::Config(
            "Remote file path cannot be empty".to_string(),
        ));
    }

    Ok(normalized)
}

pub(crate) fn is_blocked_secret_file(normalized_path: &str) -> bool {
    let normalized = normalized_path.replace('\\', "/").to_ascii_lowercase();
    let segments: Vec<&str> = normalized
        .split('/')
        .map(|s| {
            let without_ads = s.split(':').next().unwrap_or(s);
            without_ads.trim_end_matches(|c: char| c == '.' || c.is_ascii_whitespace())
        })
        .filter(|s| !s.is_empty())
        .collect();
    let Some(&file_name) = segments.last() else {
        return false;
    };

    file_name == ".env"
        || file_name.starts_with(".env.")
        || file_name == "forwarding.secret"
        || file_name.ends_with(".ae")
        || file_name.ends_with(".pem")
        || file_name.ends_with(".key")
        || file_name.ends_with(".p12")
        || file_name.ends_with(".pfx")
        || file_name.ends_with(".jks")
}

fn parse_server_file_entries(value: Value) -> Result<Vec<ServerFileEntry>> {
    if value.is_array() {
        return serde_json::from_value(value)
            .map_err(|err| CliError::Api(format!("Failed to decode file listing: {}", err)));
    }
    if let Some(entries) = value.get("entries") {
        return serde_json::from_value(entries.clone())
            .map_err(|err| CliError::Api(format!("Failed to decode file listing: {}", err)));
    }
    Ok(Vec::new())
}

fn is_read_only_tool(name: &str) -> bool {
    matches!(
        name,
        "health_check"
            | "list_nodes"
            | "get_node"
            | "get_node_inventory"
            | "list_servers"
            | "get_server"
            | "get_server_logs"
            | "get_server_metrics"
            | "get_fleet_metrics"
            | "list_groups"
            | "get_group"
            | "list_templates"
            | "get_template"
            | "list_template_files"
            | "read_template_file"
            | "list_server_files"
            | "read_server_file"
            | "list_plugins"
            | "list_aero_proxies"
            | "list_aero_players"
            | "list_server_backups"
            | "list_audit_logs"
            | "list_jobs"
            | "get_update_status"
            | "list_alerts"
            | "list_schedules"
    )
}

fn is_mutating_tool(name: &str) -> bool {
    matches!(
        name,
        "server_power"
            | "server_command"
            | "group_scale"
            | "create_server_backup"
            | "trigger_template_rollout"
            | "drain_node"
            | "undrain_node"
            | "drain_group_capacity"
            | "transfer_aero_player"
            | "prefetch_plugin"
            | "restore_server_backup"
    )
}

fn is_known_tool(name: &str) -> bool {
    is_read_only_tool(name) || is_mutating_tool(name)
}

fn read_only_annotations() -> Value {
    json!({
        "readOnlyHint": true,
        "destructiveHint": false,
        "idempotentHint": true,
        "openWorldHint": true,
    })
}

fn tool_def(
    name: &str,
    description: &str,
    properties: Value,
    required: &[&str],
    annotations: Value,
) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": {
            "type": "object",
            "properties": properties,
            "required": required,
            "additionalProperties": false,
        },
        "annotations": annotations,
    })
}

fn read_only_tool_definitions() -> Vec<Value> {
    let ro = read_only_annotations();
    vec![
        tool_def(
            "health_check",
            "Check Aelion Cloud panel /api/health latency and verify stored authentication via /api/auth/me",
            json!({}),
            &[],
            ro.clone(),
        ),
        tool_def(
            "list_nodes",
            "List all registered Aelion Cloud nodes with live status, hardware resources, and allocations",
            json!({}),
            &[],
            ro.clone(),
        ),
        tool_def(
            "get_node",
            "Fetch detailed metadata and resource allocations for a single node",
            json!({
                "node_id": { "type": "string", "description": "Node ID" }
            }),
            &["node_id"],
            ro.clone(),
        ),
        tool_def(
            "list_servers",
            "List Aelion Cloud servers with optional node, group, type, or status filters",
            json!({
                "node_id": { "type": "string", "description": "Filter by node ID" },
                "group_id": { "type": "string", "description": "Filter by group ID" },
                "type": { "type": "string", "description": "Filter by server type (e.g. java, proxy)" },
                "status": { "type": "string", "description": "Filter by server status (e.g. online, offline, error)" }
            }),
            &[],
            ro.clone(),
        ),
        tool_def(
            "get_server",
            "Fetch detailed configuration and live runtime state for a single server",
            json!({
                "server_id": { "type": "string", "description": "Server ID" }
            }),
            &["server_id"],
            ro.clone(),
        ),
        tool_def(
            "get_server_logs",
            "Fetch recent log entries for a server (clamped to server max_log_lines limit)",
            json!({
                "server_id": { "type": "string", "description": "Server ID" },
                "lines": { "type": "integer", "minimum": 1, "description": "Number of log lines to return (clamped to server cap)" }
            }),
            &["server_id"],
            ro.clone(),
        ),
        tool_def(
            "list_groups",
            "List all auto-scaling server groups",
            json!({}),
            &[],
            ro.clone(),
        ),
        tool_def(
            "get_group",
            "Fetch detailed configuration and scaling state for a single server group",
            json!({
                "group_id": { "type": "string", "description": "Server group ID" }
            }),
            &["group_id"],
            ro.clone(),
        ),
        tool_def(
            "list_templates",
            "List all server templates and revision metadata",
            json!({}),
            &[],
            ro.clone(),
        ),
        tool_def(
            "get_template",
            "Fetch detailed metadata and per-node sync status for a single template",
            json!({
                "template_id": { "type": "string", "description": "Template ID" }
            }),
            &["template_id"],
            ro.clone(),
        ),
        tool_def(
            "list_server_files",
            "List files and directories inside a server directory",
            json!({
                "server_id": { "type": "string", "description": "Server ID" },
                "path": { "type": "string", "description": "Optional relative directory path (defaults to root)" }
            }),
            &["server_id"],
            ro.clone(),
        ),
        tool_def(
            "read_server_file",
            "Read a UTF-8 text file from a server (blocks traversal, protected .ae credential files, and oversized files)",
            json!({
                "server_id": { "type": "string", "description": "Server ID" },
                "path": { "type": "string", "description": "Relative remote file path" }
            }),
            &["server_id", "path"],
            ro.clone(),
        ),
        tool_def(
            "list_plugins",
            "List built-in Aelion plugin packages and cache versions",
            json!({}),
            &[],
            ro.clone(),
        ),
        tool_def(
            "list_aero_proxies",
            "List Aero proxy servers and backend relations, or inspect children for a specific proxy_id",
            json!({
                "proxy_id": { "type": "string", "description": "Optional proxy server ID to inspect attached backend children" }
            }),
            &[],
            ro.clone(),
        ),
        tool_def(
            "list_server_backups",
            "List snapshot backups for a server",
            json!({
                "server_id": { "type": "string", "description": "Server ID" }
            }),
            &["server_id"],
            ro.clone(),
        ),
        tool_def(
            "list_audit_logs",
            "List recent panel audit log entries (limit clamped to 1..100)",
            json!({
                "limit": { "type": "integer", "minimum": 1, "maximum": 100, "description": "Maximum entries to return (default 25, max 100)" },
                "resource": { "type": "string", "description": "Optional resource filter (e.g. servers, nodes, settings)" },
                "action": { "type": "string", "description": "Optional action filter" }
            }),
            &[],
            ro.clone(),
        ),
        tool_def(
            "list_jobs",
            "List queued and recent background jobs",
            json!({}),
            &[],
            ro.clone(),
        ),
        tool_def(
            "get_node_inventory",
            "Fetch live heartbeat-backed running server inventory and resource utilization for a node",
            json!({
                "node_id": { "type": "string", "description": "Node ID" }
            }),
            &["node_id"],
            ro.clone(),
        ),
        tool_def(
            "list_aero_players",
            "List live online players aggregated across Aero proxies and backends with optional filters",
            json!({
                "server_id": { "type": "string", "description": "Optional backend or proxy server ID filter" },
                "group_id": { "type": "string", "description": "Optional server group ID filter" },
                "search": { "type": "string", "description": "Optional username or UUID search filter" }
            }),
            &[],
            ro.clone(),
        ),
        tool_def(
            "list_template_files",
            "List files inside a server template, optionally filtered by relative path prefix",
            json!({
                "template_id": { "type": "string", "description": "Template ID" },
                "path": { "type": "string", "description": "Optional relative directory prefix filter" }
            }),
            &["template_id"],
            ro.clone(),
        ),
        tool_def(
            "read_template_file",
            "Read a UTF-8 text file from a server template (blocks traversal, protected .ae credential files, and oversized files)",
            json!({
                "template_id": { "type": "string", "description": "Template ID" },
                "path": { "type": "string", "description": "Relative template file path" }
            }),
            &["template_id", "path"],
            ro.clone(),
        ),
        tool_def(
            "get_server_metrics",
            "Fetch historical CPU, RAM, player, and TPS/MSPT metrics for a server",
            json!({
                "server_id": { "type": "string", "description": "Server ID" },
                "range": { "type": "string", "enum": ["1h", "24h", "7d", "30d"], "description": "Time range (default 1h)" }
            }),
            &["server_id"],
            ro.clone(),
        ),
        tool_def(
            "get_fleet_metrics",
            "Fetch fleet-wide aggregated historical player, CPU, and RAM metrics",
            json!({
                "range": { "type": "string", "enum": ["1h", "24h", "7d", "30d"], "description": "Time range (default 1h)" }
            }),
            &[],
            ro.clone(),
        ),
        tool_def(
            "get_update_status",
            "Check panel and connected daemon fleet update status for a release channel",
            json!({
                "channel": { "type": "string", "enum": ["stable", "rc", "nightly"], "description": "Optional release channel" }
            }),
            &[],
            ro.clone(),
        ),
        tool_def(
            "list_alerts",
            "List configured alert notification webhook channels",
            json!({}),
            &[],
            ro.clone(),
        ),
        tool_def(
            "list_schedules",
            "List configured scheduled cron tasks",
            json!({}),
            &[],
            ro,
        ),
    ]
}

fn mutating_tool_definitions() -> Vec<Value> {
    vec![
        tool_def(
            "server_power",
            "Send a non-destructive power lifecycle action (start, stop, or restart) to a server",
            json!({
                "server_id": { "type": "string", "description": "Server ID" },
                "action": { "type": "string", "enum": ["start", "stop", "restart"], "description": "Power action to perform" }
            }),
            &["server_id", "action"],
            json!({
                "readOnlyHint": false,
                "destructiveHint": false,
                "idempotentHint": false,
                "openWorldHint": true,
            }),
        ),
        tool_def(
            "server_command",
            "Send a single-line console command to a running server",
            json!({
                "server_id": { "type": "string", "description": "Server ID" },
                "command": { "type": "string", "minLength": 1, "maxLength": 512, "description": "Single-line console command" }
            }),
            &["server_id", "command"],
            json!({
                "readOnlyHint": false,
                "destructiveHint": false,
                "idempotentHint": false,
                "openWorldHint": true,
            }),
        ),
        tool_def(
            "group_scale",
            "Update auto-scaling min_instances and max_instances bounds for a server group",
            json!({
                "group_id": { "type": "string", "description": "Server group ID" },
                "min_instances": { "type": "integer", "minimum": 0, "description": "Minimum running instances" },
                "max_instances": { "type": "integer", "minimum": 0, "description": "Maximum running instances (>= min_instances)" },
                "enabled": { "type": "boolean", "description": "Optional flag to enable or pause autoscaling" }
            }),
            &["group_id", "min_instances", "max_instances"],
            json!({
                "readOnlyHint": false,
                "destructiveHint": false,
                "idempotentHint": true,
                "openWorldHint": true,
            }),
        ),
        tool_def(
            "create_server_backup",
            "Create a snapshot backup for a server",
            json!({
                "server_id": { "type": "string", "description": "Server ID" },
                "name": { "type": "string", "maxLength": 128, "description": "Optional snapshot label" }
            }),
            &["server_id"],
            json!({
                "readOnlyHint": false,
                "destructiveHint": false,
                "idempotentHint": false,
                "openWorldHint": true,
            }),
        ),
        tool_def(
            "trigger_template_rollout",
            "Trigger a gradual or full template rollout on a server group",
            json!({
                "group_id": { "type": "string", "description": "Server group ID" },
                "mode": { "type": "string", "enum": ["gradual", "full"], "description": "Rollout strategy (default: gradual)" }
            }),
            &["group_id"],
            json!({
                "readOnlyHint": false,
                "destructiveHint": false,
                "idempotentHint": false,
                "openWorldHint": true,
            }),
        ),
        tool_def(
            "drain_node",
            "Cordon and actively evacuate group servers from a node for maintenance",
            json!({
                "node_id": { "type": "string", "description": "Node ID" },
                "reason": { "type": "string", "description": "Optional maintenance drain reason" },
                "stop_standalone": { "type": "boolean", "description": "Also gracefully stop standalone servers on this node" },
                "grace_timeout_seconds": { "type": "integer", "minimum": 1, "description": "Player evacuation grace timeout in seconds" }
            }),
            &["node_id"],
            json!({
                "readOnlyHint": false,
                "destructiveHint": false,
                "idempotentHint": true,
                "openWorldHint": true,
            }),
        ),
        tool_def(
            "undrain_node",
            "Clear drain/cordon state on a node and return it to active scheduling",
            json!({
                "node_id": { "type": "string", "description": "Node ID" }
            }),
            &["node_id"],
            json!({
                "readOnlyHint": false,
                "destructiveHint": false,
                "idempotentHint": true,
                "openWorldHint": true,
            }),
        ),
        tool_def(
            "drain_group_capacity",
            "Initiate a graceful capacity drain on a server group",
            json!({
                "group_id": { "type": "string", "description": "Server group ID" },
                "kick_message": { "type": "string", "description": "Optional player evacuation or kick message" }
            }),
            &["group_id"],
            json!({
                "readOnlyHint": false,
                "destructiveHint": false,
                "idempotentHint": true,
                "openWorldHint": true,
            }),
        ),
        tool_def(
            "transfer_aero_player",
            "Transfer an online player by UUID to a target server or group via Aero",
            json!({
                "uuid": { "type": "string", "description": "Player UUID" },
                "target_server_id": { "type": "string", "description": "Target server ID (mutually exclusive with target_group_id)" },
                "target_group_id": { "type": "string", "description": "Target server group ID (mutually exclusive with target_server_id)" }
            }),
            &["uuid"],
            json!({
                "readOnlyHint": false,
                "destructiveHint": false,
                "idempotentHint": false,
                "openWorldHint": true,
            }),
        ),
        tool_def(
            "prefetch_plugin",
            "Queue a prefetch job to cache a built-in Aelion plugin package or custom plugin source",
            json!({
                "package_id": { "type": "string", "description": "Built-in package ID (e.g. aero, signs) or custom source ID" },
                "custom": { "type": "boolean", "description": "Set true when prefetching a custom plugin source" }
            }),
            &["package_id"],
            json!({
                "readOnlyHint": false,
                "destructiveHint": false,
                "idempotentHint": true,
                "openWorldHint": true,
            }),
        ),
        tool_def(
            "restore_server_backup",
            "Restore a snapshot onto a server (overwrites current server data; requires explicit confirm: true)",
            json!({
                "server_id": { "type": "string", "description": "Server ID" },
                "snapshot_id": { "type": "string", "description": "Snapshot ID to restore" },
                "confirm": { "type": "boolean", "description": "Must be explicitly set to true to confirm destructive restore" },
                "create_snapshot": { "type": "boolean", "description": "Create a safety snapshot before restoring (default: true)" },
                "auto_start": { "type": "boolean", "description": "Automatically start server after restore (default: true)" }
            }),
            &["server_id", "snapshot_id", "confirm"],
            json!({
                "readOnlyHint": false,
                "destructiveHint": true,
                "idempotentHint": false,
                "openWorldHint": true,
            }),
        ),
    ]
}

#[cfg(test)]
#[path = "mcp.tests.rs"]
mod tests;
