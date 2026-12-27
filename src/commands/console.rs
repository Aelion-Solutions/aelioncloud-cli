use crate::api::{ApiClient, ConnectStream};
use crate::cli::{CommandContext, ConsoleAttachArgs};
use crate::error::{redact_secrets, CliError, Result};
use crate::types::{
    ConsoleEvent, ConsoleLine, ConsoleOpenRequest, RestConsoleCommandRequest,
    RestConsoleCommandResponse, RpcErrorDetail,
};
use crate::utils::{print_info, print_warn, sanitize_terminal_text};
use colored::Colorize;
use serde_json::json;
use std::future::Future;
use std::io::Write;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, BufReader};

const OPEN_CONSOLE_PROCEDURE: &str = "/rpc/aelion.cloud.v2.PanelService/OpenConsole";
const DETACH_COMMAND: &str = ":detach";

pub(crate) trait ConsoleEventStream {
    fn next_event(&mut self) -> impl Future<Output = Result<Option<ConsoleEvent>>>;
}

impl ConsoleEventStream for ConnectStream {
    fn next_event(&mut self) -> impl Future<Output = Result<Option<ConsoleEvent>>> {
        self.next_message::<ConsoleEvent>()
    }
}

pub async fn attach(context: &CommandContext, args: &ConsoleAttachArgs) -> Result<()> {
    let mut stdout = std::io::stdout();
    if args.read_only {
        attach_with_io::<tokio::io::Empty, _>(context, args, None, &mut stdout).await
    } else {
        let stdin = BufReader::new(tokio::io::stdin());
        attach_with_io(context, args, Some(stdin), &mut stdout).await
    }
}

pub(crate) async fn attach_with_io<R, W>(
    context: &CommandContext,
    args: &ConsoleAttachArgs,
    stdin: Option<R>,
    writer: &mut W,
) -> Result<()>
where
    R: AsyncBufRead + Unpin,
    W: Write,
{
    let trimmed = args.id.trim();
    let encoded_id = ApiClient::encode_path_segment(trimmed)?;
    let config = context.require_auth()?;
    let client = ApiClient::new(config);

    let stream = client
        .open_connect_stream(
            OPEN_CONSOLE_PROCEDURE,
            &ConsoleOpenRequest {
                server_id: trimmed.to_string(),
            },
        )
        .await?;

    run_attach_loop(
        context,
        &client,
        trimmed,
        &encoded_id,
        args,
        stream,
        stdin,
        writer,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn run_attach_loop<S, R, W>(
    context: &CommandContext,
    client: &ApiClient,
    server_id: &str,
    encoded_id: &str,
    args: &ConsoleAttachArgs,
    mut stream: S,
    mut stdin: Option<R>,
    writer: &mut W,
) -> Result<()>
where
    S: ConsoleEventStream,
    R: AsyncBufRead + Unpin,
    W: Write,
{
    if !context.json_output() && !context.quiet() {
        let mode = if args.read_only {
            "read-only"
        } else {
            "interactive"
        };
        print_info(&format!(
            "Attached to console for {} ({}). Type '{}' or press Ctrl+C to detach.",
            server_id, mode, DETACH_COMMAND
        ));
    }

    let command_path = format!("/api/servers/{}/command", encoded_id);
    let mut input_buf = String::new();
    let mut stdin_open = stdin.is_some();

    loop {
        if stdin_open {
            if let Some(reader) = stdin.as_mut() {
                input_buf.clear();
                tokio::select! {
                    msg = stream.next_event() => {
                        match msg? {
                            Some(event) => handle_console_event(context, event, args.lines, writer)?,
                            None => break,
                        }
                    }
                    read_res = reader.read_line(&mut input_buf) => {
                        let bytes = read_res?;
                        if bytes == 0 {
                            stdin_open = false;
                            continue;
                        }
                        if handle_console_input(context, client, &command_path, &input_buf, writer).await? {
                            break;
                        }
                    }
                }
                continue;
            }
        }

        match stream.next_event().await? {
            Some(event) => handle_console_event(context, event, args.lines, writer)?,
            None => break,
        }
    }

    Ok(())
}

async fn handle_console_input<W: Write>(
    context: &CommandContext,
    client: &ApiClient,
    command_path: &str,
    raw_line: &str,
    writer: &mut W,
) -> Result<bool> {
    let command = raw_line.trim();
    if command.is_empty() {
        return Ok(false);
    }
    if command == DETACH_COMMAND {
        if !context.json_output() && !context.quiet() {
            print_info("Detached from console.");
        }
        return Ok(true);
    }

    let req = RestConsoleCommandRequest {
        command: command.to_string(),
    };
    match client
        .post::<RestConsoleCommandResponse, _>(command_path, &req)
        .await
    {
        Ok(resp) if resp.success => Ok(false),
        Ok(resp) => {
            let err_msg = resp
                .error
                .unwrap_or_else(|| "Console command failed".to_string());
            emit_command_error(context, command, &err_msg, writer)?;
            Ok(false)
        }
        Err(err) => {
            emit_command_error(context, command, &err.raw_message(), writer)?;
            Ok(false)
        }
    }
}

fn emit_command_error<W: Write>(
    context: &CommandContext,
    command: &str,
    message: &str,
    writer: &mut W,
) -> Result<()> {
    let safe_msg = redact_secrets(message);
    if context.json_output() {
        let payload = json!({
            "type": "commandError",
            "command": command,
            "error": safe_msg,
        });
        writeln!(writer, "{}", serde_json::to_string(&payload)?)?;
        writer.flush()?;
    } else {
        print_warn(&format!(
            "Command '{}' failed: {}",
            sanitize_terminal_text(command),
            sanitize_terminal_text(&safe_msg)
        ));
    }
    Ok(())
}

fn handle_console_event<W: Write>(
    context: &CommandContext,
    event: ConsoleEvent,
    history_limit: Option<usize>,
    writer: &mut W,
) -> Result<()> {
    if let Some(err) = event.error {
        return Err(map_console_stream_error(&err));
    }

    if let Some(history) = event.history {
        let slice = match history_limit {
            Some(0) => &[][..],
            Some(limit) => {
                let start = history.lines.len().saturating_sub(limit);
                &history.lines[start..]
            }
            None => &history.lines[..],
        };
        for line in slice {
            write_console_line(context, line, writer)?;
        }
        writer.flush()?;
    }

    if let Some(line) = event.line {
        write_console_line(context, &line, writer)?;
        writer.flush()?;
    }

    Ok(())
}

fn map_console_stream_error(err: &RpcErrorDetail) -> CliError {
    let msg = if err.message.trim().is_empty() {
        "Console stream error".to_string()
    } else {
        redact_secrets(err.message.trim())
    };
    match err.code.to_ascii_uppercase().as_str() {
        "UNAUTHENTICATED" | "UNAUTHORIZED" => CliError::Auth(msg),
        "FORBIDDEN" | "PERMISSION_DENIED" => CliError::Forbidden(msg),
        "NOT_FOUND" => CliError::NotFound(msg),
        _ => CliError::Api(msg),
    }
}

fn write_console_line<W: Write>(
    context: &CommandContext,
    line: &ConsoleLine,
    writer: &mut W,
) -> Result<()> {
    let kind = line.normalized_type();
    if context.json_output() {
        let payload = json!({
            "serverId": line.server_id,
            "timestamp": line.timestamp,
            "type": kind,
            "content": line.content,
        });
        writeln!(writer, "{}", serde_json::to_string(&payload)?)?;
        return Ok(());
    }

    let safe_content = sanitize_terminal_text(&line.content);
    let rendered = match kind {
        "stderr" => safe_content.red().to_string(),
        "system" => safe_content.cyan().to_string(),
        "command" => safe_content.bright_black().to_string(),
        _ => safe_content,
    };
    writeln!(writer, "{}", rendered)?;
    Ok(())
}

#[cfg(test)]
#[path = "console.tests.rs"]
mod tests;
