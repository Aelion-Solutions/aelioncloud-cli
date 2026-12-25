use crate::api::ApiClient;
use crate::cli::CommandContext;
use crate::error::{CliError, Result};
use crate::types::{SystemLogEntry, SystemLogList};
use crate::utils::{
    create_spinner, format_date, print_info, print_json, print_section, print_warn,
};
use colored::Colorize;
use serde::Serialize;

const FOLLOW_UNSUPPORTED_NOTICE: &str =
    "Live log streaming (--follow) is not yet supported; showing the latest log snapshot. Use --lines <N> or the web panel console for live streaming.";

#[derive(Serialize)]
struct LogsFollowSnapshotJson<'a> {
    #[serde(flatten)]
    snapshot: &'a SystemLogList,
    #[serde(rename = "followRequested")]
    follow_requested: bool,
    #[serde(rename = "followSupported")]
    follow_supported: bool,
    notice: &'static str,
}

fn emit_logs_json(logs: &SystemLogList, follow: bool) {
    if follow {
        print_json(&LogsFollowSnapshotJson {
            snapshot: logs,
            follow_requested: true,
            follow_supported: false,
            notice: FOLLOW_UNSUPPORTED_NOTICE,
        });
    } else {
        print_json(logs);
    }
}

pub async fn server(context: &CommandContext, id: &str, lines: usize, follow: bool) -> Result<()> {
    let trimmed_id = id.trim();
    if trimmed_id.is_empty() {
        return Err(CliError::Config("Server ID cannot be empty".to_string()));
    }
    if trimmed_id.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return Err(CliError::Config(
            "Server ID contains invalid control characters".to_string(),
        ));
    }
    if lines == 0 {
        return Err(CliError::Config(
            "Line limit must be at least 1".to_string(),
        ));
    }

    let config = context.require_auth()?;
    let endpoint = ApiClient::build_query_path(
        "/api/logs/system",
        &[
            ("limit", lines.to_string()),
            ("serverId", trimmed_id.to_string()),
        ],
    )?;

    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Fetching logs for server {}...", trimmed_id),
    );

    let client = ApiClient::new(config);
    let result = client.get::<SystemLogList>(&endpoint).await;
    spinner.finish_and_clear();
    let logs = result?;

    if context.json_output() {
        emit_logs_json(&logs, follow);
        return Ok(());
    }

    if follow {
        print_warn(FOLLOW_UNSUPPORTED_NOTICE);
    }

    print_log_snapshot(
        context,
        &format!("Server Logs ({})", trimmed_id),
        &logs.logs,
        logs.has_more,
    );
    Ok(())
}

pub async fn system(context: &CommandContext, lines: usize, follow: bool) -> Result<()> {
    if lines == 0 {
        return Err(CliError::Config(
            "Line limit must be at least 1".to_string(),
        ));
    }

    let config = context.require_auth()?;
    let endpoint =
        ApiClient::build_query_path("/api/logs/system", &[("limit", lines.to_string())])?;
    let spinner = create_spinner(context.spinner_enabled(), "Fetching system logs...");

    let client = ApiClient::new(config);
    let result = client.get::<SystemLogList>(&endpoint).await;
    spinner.finish_and_clear();
    let logs = result?;

    if context.json_output() {
        emit_logs_json(&logs, follow);
        return Ok(());
    }

    if follow {
        print_warn(FOLLOW_UNSUPPORTED_NOTICE);
    }

    print_log_snapshot(context, "System Logs", &logs.logs, logs.has_more);
    Ok(())
}

fn print_log_snapshot(
    context: &CommandContext,
    title: &str,
    logs: &[SystemLogEntry],
    has_more: bool,
) {
    if !context.quiet() {
        print_section(title);
    }

    if logs.is_empty() {
        print_info("No logs found");
        return;
    }

    if !context.quiet() {
        println!();
    }
    for log in logs {
        println!(
            "  {}  {:<5} {:<8} {}",
            format_date(&log.timestamp).bright_black(),
            format_level(&log.level),
            log.source.to_uppercase().bright_black(),
            log.message
        );
    }
    if !context.quiet() {
        println!();
    }

    if has_more {
        print_info("More logs are available. Increase --lines to fetch a larger window.");
    }
}

fn format_level(level: &str) -> String {
    match level.to_ascii_lowercase().as_str() {
        "debug" => "DEBUG".bright_black().to_string(),
        "info" => "INFO".blue().to_string(),
        "warn" => "WARN".yellow().to_string(),
        "error" => "ERROR".red().to_string(),
        "fatal" => "FATAL".red().bold().to_string(),
        _ => level.to_uppercase(),
    }
}

#[cfg(test)]
#[path = "logs.tests.rs"]
mod tests;
