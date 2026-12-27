use chrono::{DateTime, Local};
use colored::Colorize;
use indicatif::{ProgressBar, ProgressStyle};
use prettytable::format::{FormatBuilder, LinePosition, LineSeparator};
use prettytable::Table;
use serde::Serialize;
use std::io::IsTerminal;
use std::sync::OnceLock;

use crate::cli::{CommandContext, GlobalArgs, PaginationArgs};
use crate::error::{redact_secrets, CliError, Result};
use crate::types::PaginationMeta;

#[derive(Debug, Clone)]
pub struct OutputOptions {
    pub quiet: bool,
    pub json: bool,
    pub color: bool,
}

static OUTPUT_OPTIONS: OnceLock<OutputOptions> = OnceLock::new();

pub(crate) fn should_enable_color(
    no_color_flag: bool,
    json: bool,
    no_color_env: Option<&str>,
    stdout_is_tty: bool,
) -> bool {
    if no_color_flag || json || !stdout_is_tty {
        return false;
    }
    if no_color_env.is_some_and(|value| !value.is_empty()) {
        return false;
    }
    true
}

pub fn init_output(args: GlobalArgs) {
    let no_color_env = std::env::var("NO_COLOR").ok();
    let color = should_enable_color(
        args.no_color,
        args.json,
        no_color_env.as_deref(),
        std::io::stdout().is_terminal(),
    );
    let options = OutputOptions {
        quiet: args.quiet,
        json: args.json,
        color,
    };

    let _ = OUTPUT_OPTIONS.set(options);
    if !color {
        colored::control::set_override(false);
    } else {
        colored::control::unset_override();
    }
}

pub fn create_table() -> Table {
    let mut table = Table::new();
    let format = FormatBuilder::new()
        .column_separator(' ')
        .borders(' ')
        .separators(
            &[LinePosition::Title],
            LineSeparator::new('-', ' ', ' ', ' '),
        )
        .padding(0, 2)
        .build();
    table.set_format(format);
    table
}

pub fn confirm_destructive(
    context: &CommandContext,
    force: bool,
    prompt: impl Into<String>,
) -> Result<bool> {
    confirm_action(context, force, prompt, false)
}

pub fn confirm_action(
    context: &CommandContext,
    force: bool,
    prompt: impl Into<String>,
    default_val: bool,
) -> Result<bool> {
    confirm_action_with(
        context,
        force,
        prompt.into(),
        default_val,
        std::io::stdin().is_terminal(),
        |msg, default_choice| {
            dialoguer::Confirm::new()
                .with_prompt(msg)
                .default(default_choice)
                .interact()
                .map_err(|err| {
                    CliError::Config(format!(
                        "Confirmation prompt failed (re-run with --yes or --force in non-interactive shells): {}",
                        err
                    ))
                })
        },
    )
}

pub(crate) fn confirm_action_with<F>(
    context: &CommandContext,
    force: bool,
    prompt: String,
    default_val: bool,
    stdin_is_tty: bool,
    prompt_fn: F,
) -> Result<bool>
where
    F: FnOnce(&str, bool) -> Result<bool>,
{
    if force || context.skip_confirmations() {
        return Ok(true);
    }
    if !stdin_is_tty || context.json_output() {
        return Err(CliError::Config(
            "Confirmation required in non-interactive or --json mode. Re-run with --yes or --force."
                .to_string(),
        ));
    }
    prompt_fn(&prompt, default_val)
}

pub fn print_dry_run(context: &CommandContext, summary: &str, payload: &serde_json::Value) {
    print_dry_run_with(output_options(), context, summary, payload);
}

pub(crate) fn print_dry_run_with(
    options: &OutputOptions,
    context: &CommandContext,
    summary: &str,
    payload: &serde_json::Value,
) {
    if context.json_output() {
        print_json(payload);
        return;
    }
    if context.quiet() || options.quiet {
        return;
    }
    println!("{} {}", label_dry_run(), summary);
    if let Some(obj) = payload.as_object() {
        for (key, value) in obj {
            if key == "dryRun" || key == "command" || value.is_null() {
                continue;
            }
            let rendered = match value {
                serde_json::Value::String(s) => s.clone(),
                serde_json::Value::Bool(b) => b.to_string(),
                serde_json::Value::Number(n) => n.to_string(),
                other => other.to_string(),
            };
            println!("  {:<16} {}", format!("{}:", key).bright_black(), rendered);
        }
    }
}

pub fn print_warn(msg: &str) {
    print_warn_with(output_options(), msg);
}

pub(crate) fn print_warn_with(options: &OutputOptions, msg: &str) {
    if !options.quiet && !options.json {
        eprintln!("{} {}", label_warn(), redact_secrets(msg));
    }
}

pub fn output_options() -> &'static OutputOptions {
    OUTPUT_OPTIONS.get_or_init(|| OutputOptions {
        quiet: false,
        json: false,
        color: true,
    })
}

pub struct Spinner(ProgressBar);

impl std::ops::Deref for Spinner {
    type Target = ProgressBar;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl Drop for Spinner {
    fn drop(&mut self) {
        if !self.0.is_finished() {
            self.0.finish_and_clear();
        }
    }
}

pub fn create_spinner(enabled: bool, message: impl Into<String>) -> Spinner {
    create_spinner_with(output_options(), enabled, message)
}

pub(crate) fn create_spinner_with(
    options: &OutputOptions,
    enabled: bool,
    message: impl Into<String>,
) -> Spinner {
    if !enabled {
        return Spinner(ProgressBar::hidden());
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
    Spinner(spinner)
}

pub fn print_json<T: Serialize>(value: &T) {
    match serde_json::to_string_pretty(value) {
        Ok(serialized) => println!("{}", serialized),
        Err(err) => print_error(&format!("Failed to serialize JSON output: {}", err)),
    }
}

#[cfg(test)]
pub fn scaffold_payload(command: &str, details: serde_json::Value) -> serde_json::Value {
    serde_json::json!({
        "status": "scaffolded",
        "command": command,
        "details": details,
    })
}

#[cfg(test)]
pub fn not_implemented(
    context: &CommandContext,
    command: &str,
    details: serde_json::Value,
    message: Option<&str>,
) -> Result<()> {
    let resolved_message = message.map(str::to_string).unwrap_or_else(|| {
        format!(
            "{} is scaffolded, but the API workflow is not implemented yet.",
            command
        )
    });
    let payload = scaffold_payload(command, details);

    if context.json_output() {
        print_json(&payload);
    } else if !context.quiet() {
        print_warn(&resolved_message);
    }

    Err(CliError::NotImplemented(resolved_message))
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

    not_implemented(context, command, details, None)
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

/// Strips ANSI CSI/OSC/DCS/SOS/PM/APC/2-byte escape sequences and unsafe C0/C1 control
/// characters from untrusted remote text (e.g., server console output or log streams) before
/// rendering to a terminal.
pub fn sanitize_terminal_text(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();

    while let Some(ch) = chars.next() {
        match ch {
            '\x1b' => {
                match chars.peek().copied() {
                    // CSI: ESC [ <params/intermediates 0x20..=0x3f>* <final 0x40..=0x7e>
                    Some('[') => {
                        chars.next();
                        for next in chars.by_ref() {
                            if ('@'..='~').contains(&next) {
                                break;
                            }
                        }
                    }
                    // OSC / DCS / SOS / PM / APC: terminated by BEL (\x07), ST (ESC \), or C1 ST (\u{009c})
                    Some(']' | 'P' | 'X' | '^' | '_') => {
                        chars.next();
                        while let Some(next) = chars.next() {
                            if next == '\x07' || next == '\u{009c}' {
                                break;
                            }
                            if next == '\x1b' && chars.peek() == Some(&'\\') {
                                chars.next();
                                break;
                            }
                        }
                    }
                    // Charset / 2-byte / nF escape sequences: ESC <0x20..=0x2f>* <0x30..=0x7e>
                    Some(c) if (' '..='~').contains(&c) => {
                        chars.next();
                        if (' '..='/').contains(&c) {
                            for next in chars.by_ref() {
                                if ('0'..='~').contains(&next) {
                                    break;
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            // C1 8-bit CSI
            '\u{009b}' => {
                for next in chars.by_ref() {
                    if ('@'..='~').contains(&next) {
                        break;
                    }
                }
            }
            // C1 8-bit OSC / DCS / SOS / PM / APC
            '\u{009d}' | '\u{0090}' | '\u{0098}' | '\u{009e}' | '\u{009f}' => {
                while let Some(next) = chars.next() {
                    if next == '\x07' || next == '\u{009c}' {
                        break;
                    }
                    if next == '\x1b' && chars.peek() == Some(&'\\') {
                        chars.next();
                        break;
                    }
                }
            }
            // Preserve tab and newline; strip all other C0/DEL/C1 control characters
            '\t' | '\n' => out.push(ch),
            c if c.is_control() => {}
            other => out.push(other),
        }
    }

    out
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

pub fn append_pagination_params(
    params: &mut Vec<(&'static str, String)>,
    pagination: &PaginationArgs,
) -> Result<()> {
    if let Some(limit) = pagination.limit {
        if limit == 0 || limit > 500 {
            return Err(CliError::Config(
                "Pagination --limit must be between 1 and 500".to_string(),
            ));
        }
        params.push(("limit", limit.to_string()));
    }
    if let Some(offset) = pagination.offset {
        params.push(("offset", offset.to_string()));
    }
    Ok(())
}

pub fn format_pagination_footer(returned: usize, meta: &PaginationMeta) -> Option<String> {
    if meta.total == 0 {
        return None;
    }
    let is_paginated = meta.has_more || meta.offset > 0 || returned < meta.total;
    if !is_paginated {
        return None;
    }
    if returned == 0 {
        return Some(format!(
            "Showing 0 of {} (offset {})",
            meta.total, meta.offset
        ));
    }
    let start = meta.offset.saturating_add(1);
    let end = meta.offset.saturating_add(returned).min(meta.total);
    if meta.has_more {
        let next_offset = meta.offset.saturating_add(returned);
        Some(format!(
            "Showing {}-{} of {} (pass --offset {} for next page)",
            start, end, meta.total, next_offset
        ))
    } else {
        Some(format!("Showing {}-{} of {}", start, end, meta.total))
    }
}

pub fn print_pagination_footer(returned: usize, meta: Option<&PaginationMeta>) {
    if let Some(footer) = meta.and_then(|m| format_pagination_footer(returned, m)) {
        print_info(&footer);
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

fn label_dry_run() -> colored::ColoredString {
    "dry-run".yellow().bold()
}

fn label_wait() -> colored::ColoredString {
    "wait".cyan().bold()
}

#[cfg(test)]
#[path = "utils.tests.rs"]
mod tests;
