use crate::api::ApiClient;
use crate::cli::CommandContext;
use crate::error::{CliError, Result};
use crate::types::{SystemLogEntry, SystemLogList};
use crate::utils::{create_spinner, format_date, print_info, print_json, print_section};
use colored::Colorize;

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
        print_json(&logs);
        return Ok(());
    }

    if follow {
        print_info("Follow mode is not available yet. Showing the latest log snapshot.");
    }

    print_log_snapshot(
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
        print_json(&logs);
        return Ok(());
    }

    if follow {
        print_info("Follow mode is not available yet. Showing the latest log snapshot.");
    }

    print_log_snapshot("System Logs", &logs.logs, logs.has_more);
    Ok(())
}

fn print_log_snapshot(title: &str, logs: &[SystemLogEntry], has_more: bool) {
    print_section(title);

    if logs.is_empty() {
        print_info("No logs found");
        return;
    }

    println!();
    for log in logs {
        println!(
            "  {}  {:<5} {:<8} {}",
            format_date(&log.timestamp).bright_black(),
            format_level(&log.level),
            log.source.to_uppercase().bright_black(),
            log.message
        );
    }
    println!();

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
