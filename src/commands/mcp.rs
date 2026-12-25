use crate::api::ApiClient;
use crate::cli::{
    CommandContext, McpArgs, McpCommands, McpConfigArgs, McpConfigClient, McpServeArgs,
};
use crate::config::{AuthKind, Config};
use crate::error::{redact_secrets, CliError, Result};
use crate::signal::global_shield;
use crate::types::{
    AelionPluginsResponse, AuditLogList, ConsoleCommandRequest, ConsoleCommandResult,
    DetailedHealth, FileContentResponse, JobInfo, Node, ProxyChildrenResponse, ProxyRelationEdge,
    PublicHealth, RestConsoleCommandRequest, RestConsoleCommandResponse, Server, ServerBackup,
    ServerFileEntry, ServerGroup, SystemLogList, Template, User,
};
use serde_json::{json, Map, Value};
use std::future::Future;
use std::io::Write;
use std::time::Instant;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt, BufReader};

pub const DEFAULT_MAX_LOG_LINES: usize = 200;
pub const MAX_LOG_LINES_CAP: usize = 1_000;
pub const DEFAULT_MAX_FILE_BYTES: usize = 262_144;
pub const MAX_FILE_BYTES_CAP: usize = 1_048_576;
pub const MAX_RPC_LINE_BYTES: usize = 2 * 1024 * 1024;
pub const DEFAULT_AUDIT_LOG_LIMIT: usize = 25;
pub const MAX_AUDIT_LOG_LIMIT: usize = 100;
pub const MAX_CONSOLE_COMMAND_LEN: usize = 512;
pub const MAX_BACKUP_NAME_LEN: usize = 128;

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
    pub max_log_lines: usize,
    pub max_file_bytes: usize,
}

impl Default for McpServerOptions {
    fn default() -> Self {
        Self {
            allow_mutations: false,
            max_log_lines: DEFAULT_MAX_LOG_LINES,
            max_file_bytes: DEFAULT_MAX_FILE_BYTES,
        }
    }
}

impl McpServerOptions {
    pub fn from_serve_args(parent: &McpServeArgs, sub: Option<&McpServeArgs>) -> Result<Self> {
        let allow_mutations = parent.allow_mutations || sub.is_some_and(|s| s.allow_mutations);
        let read_only = parent.read_only || sub.is_some_and(|s| s.read_only);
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
        Some(McpCommands::Config(cfg)) => print_config(context, cfg, args.serve.allow_mutations),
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
    serve_with_io_and_shutdown(stdin, stdout, context, options, MAX_RPC_LINE_BYTES, ctrl_c).await
}

pub fn print_config(
    context: &CommandContext,
    args: &McpConfigArgs,
    parent_allow_mutations: bool,
) -> Result<()> {
    let allow_mutations = args.allow_mutations || parent_allow_mutations;
    let command = resolve_client_command(args.client);
    let snippet = build_client_config(
        args.client,
        &command,
        allow_mutations,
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
            "Aelion Cloud MCP server running with --allow-mutations enabled. Read-only fleet inspection tools plus guarded operational tools (server_power start/stop/restart, server_command, group_scale, create_server_backup) are available. Destructive delete/wipe/revoke operations are disabled."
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
            "server_power" => self.tool_server_power(args).await,
            "server_command" => self.tool_server_command(args).await,
            "group_scale" => self.tool_group_scale(args).await,
            "create_server_backup" => self.tool_create_server_backup(args).await,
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
        let file: FileContentResponse = client.get(&endpoint).await?;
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
                    "name": "triage-fleet",
                    "description": "Check panel health, nodes, crashed or errored servers, and recent audit activity",
                    "arguments": [],
                },
                {
                    "name": "inspect-server",
                    "description": "Inspect a server's live status, allocated resources, files, and recent logs",
                    "arguments": [
                        {
                            "name": "server_id",
                            "description": "Target Aelion Cloud server ID",
                            "required": true,
                        }
                    ],
                },
                {
                    "name": "capacity-review",
                    "description": "Compare node RAM, disk, and CPU allocations against host hardware and reserved headroom",
                    "arguments": [],
                },
                {
                    "name": "proxy-sync-check",
                    "description": "Inspect Aero proxy servers and backend routing relations for drift or missing links",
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
            "triage-fleet" => Ok(prompt_response(
                "Triage Aelion Cloud fleet health, nodes, errored servers, and recent audit logs",
                "Perform a structured Aelion Cloud fleet triage:\n\
                 1. Call `health_check` (or read `aelion://health`) to verify panel reachability, latency, and authentication.\n\
                 2. Call `list_nodes` and flag any disconnected, draining, or high-missed-heartbeat nodes.\n\
                 3. Call `list_servers` and identify crashed, error, or unexpectedly offline servers (plus any non-empty `lastError`).\n\
                 4. Call `list_audit_logs` (limit 25) and `list_jobs` to correlate recent operator changes or failed jobs.\n\
                 5. Summarize top anomalies by severity with concrete read-only follow-up checks.",
            )),
            "inspect-server" => {
                let server_id = required_string_arg(&args, "server_id")
                    .and_then(|id| {
                        let _ = ApiClient::encode_path_segment(&id)?;
                        Ok(id.trim().to_string())
                    })
                    .map_err(|err| (JSONRPC_INVALID_PARAMS, err.raw_message()))?;
                Ok(prompt_response(
                    "Inspect a specific server's status, resources, and recent logs",
                    &format!(
                        "Inspect Aelion Cloud server `{server_id}`:\n\
                         1. Call `get_server` with `server_id: \"{server_id}\"` to check live status, node placement, players, memory/disk/CPU, and `lastError`.\n\
                         2. Call `get_server_logs` with `server_id: \"{server_id}\"` to review recent startup/runtime errors.\n\
                         3. Call `list_server_files` and `list_server_backups` for `{server_id}` to verify config files and latest backup state.\n\
                         4. Summarize root causes and recommended next steps."
                    ),
                ))
            }
            "capacity-review" => Ok(prompt_response(
                "Review node RAM, disk, and CPU allocation vs host hardware",
                "Perform an Aelion Cloud node capacity review:\n\
                 1. Call `list_nodes` and `list_servers` (plus `list_groups` for auto-scaling upper bounds).\n\
                 2. For each node, compare `allocatedResources` (RAM, disk, CPU) against host `resources`, `maxAllocatable*`, and `reserved*` limits.\n\
                 3. Identify nodes near saturation (>80% allocated), draining nodes, or groups whose `maxInstances` could exceed available headroom.\n\
                 4. Present a clear per-node utilization table and rebalancing recommendations.",
            )),
            "proxy-sync-check" => Ok(prompt_response(
                "Check Aero proxies and backend server routing",
                "Perform an Aero proxy and backend routing audit:\n\
                 1. Call `list_aero_proxies` to list all proxy servers and global proxy-to-backend relations.\n\
                 2. For each proxy server, call `list_aero_proxies` with `proxy_id` to inspect attached children, roles (`lobby`, `backend`, `try`), registry names, and live child statuses.\n\
                 3. Cross-reference with `list_servers` and `list_groups` to spot unattached backends, offline targets still routed by a proxy, or Aero plugin version drift via `list_plugins`.\n\
                 4. Summarize any routing drift or unhealthy proxy links.",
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

    let cleaned = raw.trim().replace('\\', "/");
    if cleaned.len() >= 2
        && cleaned.as_bytes()[0].is_ascii_alphabetic()
        && cleaned.as_bytes()[1] == b':'
    {
        return Err(CliError::Config(
            "Remote file path must be relative and cannot contain a drive prefix".to_string(),
        ));
    }

    if cleaned.split('/').any(|segment| segment == "..") {
        return Err(CliError::Config(
            "Remote file path must not contain '..' traversal segments".to_string(),
        ));
    }

    let normalized = crate::commands::files::normalize_remote_path(&cleaned);
    if !allow_empty && normalized.is_empty() {
        return Err(CliError::Config(
            "Remote file path cannot be empty".to_string(),
        ));
    }

    Ok(normalized)
}

pub(crate) fn is_blocked_secret_file(normalized_path: &str) -> bool {
    let lower = normalized_path.to_ascii_lowercase();
    let segments: Vec<&str> = lower.split('/').filter(|s| !s.is_empty()).collect();
    let Some(&file_name) = segments.last() else {
        return false;
    };

    if file_name.starts_with(".aelion-") && file_name.ends_with(".ae") {
        return true;
    }

    segments.first() == Some(&"plugins") && file_name == "aero.ae"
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

fn is_mutating_tool(name: &str) -> bool {
    matches!(
        name,
        "server_power" | "server_command" | "group_scale" | "create_server_backup"
    )
}

fn is_known_tool(name: &str) -> bool {
    matches!(
        name,
        "health_check"
            | "list_nodes"
            | "get_node"
            | "list_servers"
            | "get_server"
            | "get_server_logs"
            | "list_groups"
            | "get_group"
            | "list_templates"
            | "get_template"
            | "list_server_files"
            | "read_server_file"
            | "list_plugins"
            | "list_aero_proxies"
            | "list_server_backups"
            | "list_audit_logs"
            | "list_jobs"
            | "server_power"
            | "server_command"
            | "group_scale"
            | "create_server_backup"
    )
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
    ]
}

#[cfg(test)]
#[path = "mcp.tests.rs"]
mod tests;
