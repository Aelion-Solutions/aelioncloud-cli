use crate::api::ApiClient;
use crate::cli::CommandContext;
use crate::error::{CliError, Result};
use crate::types::{
    PaginationMeta, StreamLogEntry, SubscribeLogsFilter, SubscribeLogsRequest, SystemLogEntry,
    SystemLogList,
};
use crate::utils::{
    create_spinner, format_date, print_info, print_json, print_pagination_footer, print_section,
    sanitize_terminal_text,
};
use colored::Colorize;
use std::collections::{HashSet, VecDeque};
use std::io::Write;

const SUBSCRIBE_LOGS_PROCEDURE: &str = "/rpc/aelion.cloud.v2.PanelService/SubscribeLogs";
const MAX_SEEN_LOG_IDS: usize = 512;

#[cfg(test)]
pub async fn server(context: &CommandContext, id: &str, lines: usize, follow: bool) -> Result<()> {
    server_paginated(context, id, lines, None, follow).await
}

pub async fn server_paginated(
    context: &CommandContext,
    id: &str,
    lines: usize,
    offset: Option<usize>,
    follow: bool,
) -> Result<()> {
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
    let mut params = vec![
        ("limit", lines.to_string()),
        ("serverId", trimmed_id.to_string()),
    ];
    if let Some(off) = offset {
        params.push(("offset", off.to_string()));
    }
    let endpoint = ApiClient::build_query_path("/api/logs/system", &params)?;

    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Fetching logs for server {}...", trimmed_id),
    );

    let client = ApiClient::new(config);
    let result = client.get_paginated::<SystemLogList>(&endpoint).await;
    spinner.finish_and_clear();
    let paginated = result?;

    let mut stdout = std::io::stdout();
    if follow {
        let req = SubscribeLogsRequest {
            filter: Some(SubscribeLogsFilter {
                server_id: Some(trimmed_id.to_string()),
            }),
        };
        return follow_logs_with_writer(
            context,
            &client,
            &format!("Server Logs ({})", trimmed_id),
            paginated.data.logs,
            &req,
            &mut stdout,
        )
        .await;
    }

    render_snapshot(
        context,
        &format!("Server Logs ({})", trimmed_id),
        &paginated.data,
        paginated.pagination.as_ref(),
    );
    Ok(())
}

#[cfg(test)]
pub async fn system(context: &CommandContext, lines: usize, follow: bool) -> Result<()> {
    system_paginated(context, lines, None, follow).await
}

pub async fn system_paginated(
    context: &CommandContext,
    lines: usize,
    offset: Option<usize>,
    follow: bool,
) -> Result<()> {
    if lines == 0 {
        return Err(CliError::Config(
            "Line limit must be at least 1".to_string(),
        ));
    }

    let config = context.require_auth()?;
    let mut params = vec![("limit", lines.to_string())];
    if let Some(off) = offset {
        params.push(("offset", off.to_string()));
    }
    let endpoint = ApiClient::build_query_path("/api/logs/system", &params)?;
    let spinner = create_spinner(context.spinner_enabled(), "Fetching system logs...");

    let client = ApiClient::new(config);
    let result = client.get_paginated::<SystemLogList>(&endpoint).await;
    spinner.finish_and_clear();
    let paginated = result?;

    let mut stdout = std::io::stdout();
    if follow {
        let req = SubscribeLogsRequest { filter: None };
        return follow_logs_with_writer(
            context,
            &client,
            "System Logs",
            paginated.data.logs,
            &req,
            &mut stdout,
        )
        .await;
    }

    render_snapshot(
        context,
        "System Logs",
        &paginated.data,
        paginated.pagination.as_ref(),
    );
    Ok(())
}

pub(crate) async fn follow_logs_with_writer<W: Write>(
    context: &CommandContext,
    client: &ApiClient,
    title: &str,
    initial_logs: Vec<SystemLogEntry>,
    subscribe_req: &SubscribeLogsRequest,
    writer: &mut W,
) -> Result<()> {
    let mut seen_ids = SeenLogIds::new(MAX_SEEN_LOG_IDS);

    if !context.json_output() && !context.quiet() {
        print_section(title);
        writeln!(writer)?;
    }

    for entry in initial_logs {
        if !entry.id.is_empty() {
            seen_ids.insert(entry.id.clone());
        }
        write_log_entry(context, &entry, writer)?;
    }
    writer.flush()?;

    let mut stream = client
        .open_connect_stream(SUBSCRIBE_LOGS_PROCEDURE, subscribe_req)
        .await?;

    while let Some(raw_entry) = stream.next_message::<StreamLogEntry>().await? {
        let entry = raw_entry.into_system_log_entry();
        if !entry.id.is_empty() && !seen_ids.insert(entry.id.clone()) {
            continue;
        }
        write_log_entry(context, &entry, writer)?;
        writer.flush()?;
    }

    Ok(())
}

fn render_snapshot(
    context: &CommandContext,
    title: &str,
    logs: &SystemLogList,
    sibling_pagination: Option<&PaginationMeta>,
) {
    if context.json_output() {
        print_json(logs);
        return;
    }

    let fallback_meta = PaginationMeta {
        total: logs.total,
        limit: logs.limit,
        offset: logs.offset,
        has_more: logs.has_more,
    };
    let meta = sibling_pagination.unwrap_or(&fallback_meta);

    if !context.quiet() {
        print_section(title);
    }

    if logs.logs.is_empty() {
        print_info("No logs found");
        print_pagination_footer(0, Some(meta));
        return;
    }

    if !context.quiet() {
        println!();
    }
    for log in &logs.logs {
        println!("{}", format_human_log_line(log));
    }
    if !context.quiet() {
        println!();
    }

    print_pagination_footer(logs.logs.len(), Some(meta));
}

fn write_log_entry<W: Write>(
    context: &CommandContext,
    entry: &SystemLogEntry,
    writer: &mut W,
) -> Result<()> {
    if context.json_output() {
        writeln!(writer, "{}", serde_json::to_string(entry)?)?;
    } else {
        writeln!(writer, "{}", format_human_log_line(entry))?;
    }
    Ok(())
}

pub(crate) fn format_human_log_line(log: &SystemLogEntry) -> String {
    let ts = sanitize_terminal_text(&format_date(&log.timestamp));
    let level = format_level(&sanitize_terminal_text(&log.level));
    let source = sanitize_terminal_text(&log.source).to_uppercase();
    let msg = sanitize_terminal_text(&log.message);
    format!(
        "  {}  {:<5} {:<8} {}",
        ts.bright_black(),
        level,
        source.bright_black(),
        msg
    )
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

struct SeenLogIds {
    max: usize,
    set: HashSet<String>,
    order: VecDeque<String>,
}

impl SeenLogIds {
    fn new(max: usize) -> Self {
        Self {
            max,
            set: HashSet::new(),
            order: VecDeque::new(),
        }
    }

    fn insert(&mut self, id: String) -> bool {
        if !self.set.insert(id.clone()) {
            return false;
        }
        self.order.push_back(id);
        while self.order.len() > self.max {
            if let Some(evicted) = self.order.pop_front() {
                self.set.remove(&evicted);
            }
        }
        true
    }
}

#[cfg(test)]
#[path = "logs.tests.rs"]
mod tests;
