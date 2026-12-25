use chrono::{DateTime, Local};
use colored::Colorize;
use indicatif::{ProgressBar, ProgressStyle};
use serde::Serialize;
use std::sync::OnceLock;

use crate::cli::{CommandContext, GlobalArgs};
use crate::error::{redact_secrets, CliError, Result};

#[derive(Debug, Clone)]
pub struct OutputOptions {
    pub quiet: bool,
    pub json: bool,
    pub color: bool,
}

static OUTPUT_OPTIONS: OnceLock<OutputOptions> = OnceLock::new();

pub fn init_output(args: GlobalArgs) {
    let options = OutputOptions {
        quiet: args.quiet,
        json: args.json,
        color: !args.no_color,
    };

    let _ = OUTPUT_OPTIONS.set(options.clone());
    colored::control::set_override(options.color);
}

pub fn output_options() -> &'static OutputOptions {
    OUTPUT_OPTIONS.get_or_init(|| OutputOptions {
        quiet: false,
        json: false,
        color: true,
    })
}

pub fn create_spinner(enabled: bool, message: impl Into<String>) -> ProgressBar {
    create_spinner_with(output_options(), enabled, message)
}

pub(crate) fn create_spinner_with(
    options: &OutputOptions,
    enabled: bool,
    message: impl Into<String>,
) -> ProgressBar {
    if !enabled {
        return ProgressBar::hidden();
    }

    let spinner = ProgressBar::new_spinner();
    let template = if options.color {
        "{prefix:.cyan.bold} {spinner:.cyan} {msg}"
    } else {
        "{prefix} {spinner} {msg}"
    };
    let style = ProgressStyle::default_spinner()
        .template(template)
        .unwrap_or_else(|_| ProgressStyle::default_spinner())
        .tick_strings(&["-", "\\", "|", "/"]);
    spinner.set_style(style);
    spinner.set_prefix(label_wait().to_string());
    spinner.set_message(message.into());
    spinner.enable_steady_tick(std::time::Duration::from_millis(100));
    spinner
}

pub fn print_json<T: Serialize>(value: &T) {
    match serde_json::to_string_pretty(value) {
        Ok(serialized) => println!("{}", serialized),
        Err(err) => print_error(&format!("Failed to serialize JSON output: {}", err)),
    }
}

pub fn print_not_implemented(command: &str) {
    print_not_implemented_with(output_options(), command);
}

pub(crate) fn print_not_implemented_with(options: &OutputOptions, command: &str) {
    if !options.quiet {
        eprintln!(
            "{} {} is scaffolded, but the API workflow is not implemented yet.",
            label_warn(),
            command
        );
    }
}

pub fn scaffold_payload(command: &str, details: serde_json::Value) -> serde_json::Value {
    serde_json::json!({
        "status": "scaffolded",
        "command": command,
        "details": details,
    })
}

pub fn not_implemented(
    context: &CommandContext,
    command: &str,
    details: serde_json::Value,
) -> Result<()> {
    let payload = scaffold_payload(command, details);

    if context.json_output() {
        print_json(&payload);
    } else {
        print_not_implemented(command);
    }

    Err(CliError::NotImplemented(format!(
        "{} is scaffolded, but the API workflow is not implemented yet.",
        command
    )))
}

#[cfg(test)]
pub fn dry_run_or_not_implemented(
    context: &CommandContext,
    command: &str,
    details: serde_json::Value,
) -> Result<()> {
    if context.dry_run() {
        print_json(&serde_json::json!({
            "dryRun": true,
            "command": command,
            "details": details,
        }));
        return Ok(());
    }

    not_implemented(context, command, details)
}

pub fn format_status(status: &str) -> String {
    match status.to_lowercase().as_str() {
        "online" => "ONLINE".green().bold().to_string(),
        "offline" => "OFFLINE".red().bold().to_string(),
        "starting" => "STARTING".yellow().bold().to_string(),
        "stopping" => "STOPPING".yellow().bold().to_string(),
        "running" => "RUNNING".green().bold().to_string(),
        "stopped" => "STOPPED".bright_black().bold().to_string(),
        "error" => "ERROR".red().bold().to_string(),
        _ => status.to_uppercase().bright_black().to_string(),
    }
}

pub fn format_date(date_str: &str) -> String {
    if let Ok(dt) = DateTime::parse_from_rfc3339(date_str) {
        let local: DateTime<Local> = dt.into();
        local.format("%m/%d/%Y, %I:%M %p").to_string()
    } else {
        date_str.to_string()
    }
}

pub fn format_bytes(bytes: i64) -> String {
    const UNITS: &[&str] = &["B", "KB", "MB", "GB", "TB"];
    let sign = if bytes < 0 { "-" } else { "" };
    let mut size = (bytes as f64).abs();
    let mut unit_idx = 0;

    while size >= 1024.0 && unit_idx < UNITS.len() - 1 {
        size /= 1024.0;
        unit_idx += 1;
    }

    format!("{}{:.2} {}", sign, size, UNITS[unit_idx])
}

pub fn truncate(s: &str, max_len: usize) -> String {
    let char_count = s.chars().count();
    if char_count <= max_len {
        return s.to_string();
    }

    if max_len <= 3 {
        return s.chars().take(max_len).collect();
    }

    let prefix: String = s.chars().take(max_len - 3).collect();
    format!("{}...", prefix)
}

pub fn print_success(msg: &str) {
    print_success_with(output_options(), msg);
}

pub(crate) fn print_success_with(options: &OutputOptions, msg: &str) {
    if !options.quiet && !options.json {
        println!("{} {}", label_done(), msg);
    }
}

pub fn print_error(msg: &str) {
    eprintln!("{} {}", label_error(), redact_secrets(msg));
}

pub fn print_info(msg: &str) {
    print_info_with(output_options(), msg);
}

pub(crate) fn print_info_with(options: &OutputOptions, msg: &str) {
    if !options.quiet && !options.json {
        println!("{} {}", label_info(), msg);
    }
}

pub fn print_section(title: &str) {
    print_section_with(output_options(), title);
}

pub(crate) fn print_section_with(options: &OutputOptions, title: &str) {
    if !options.quiet && !options.json {
        println!("\n{}", title.bold().cyan());
        println!("{}", "-".repeat(title.len()).bright_black());
    }
}

fn label_done() -> colored::ColoredString {
    "done".green().bold()
}

fn label_error() -> colored::ColoredString {
    "error".red().bold()
}

fn label_info() -> colored::ColoredString {
    "info".blue().bold()
}

fn label_warn() -> colored::ColoredString {
    "warn".yellow().bold()
}

fn label_wait() -> colored::ColoredString {
    "wait".cyan().bold()
}

#[cfg(test)]
#[path = "utils.tests.rs"]
mod tests;
