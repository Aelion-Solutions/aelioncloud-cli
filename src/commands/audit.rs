use crate::api::ApiClient;
use crate::cli::{AuditListArgs, CommandContext};
use crate::error::{CliError, Result};
use crate::types::{AuditLogList, PaginationMeta};
use crate::utils::{
    create_spinner, create_table, format_date, print_info, print_json, print_pagination_footer,
    print_section,
};
use colored::Colorize;
use prettytable::row;

pub async fn list(context: &CommandContext, args: &AuditListArgs) -> Result<()> {
    if args.limit == 0 {
        return Err(CliError::Config(
            "Audit log limit must be at least 1".to_string(),
        ));
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(context.spinner_enabled(), "Fetching audit logs...");

    let mut params = vec![
        ("limit", args.limit.to_string()),
        ("offset", args.offset.to_string()),
    ];
    for action in &args.actions {
        params.push(("action", action.clone()));
    }
    if let Some(resource) = &args.resource {
        params.push(("resource", resource.clone()));
    }
    if let Some(resource_id) = &args.resource_id {
        params.push(("resourceId", resource_id.clone()));
    }
    if let Some(user_id) = &args.user_id {
        params.push(("userId", user_id.clone()));
    }
    if let Some(search) = &args.search {
        params.push(("search", search.clone()));
    }

    let endpoint = ApiClient::build_query_path("/api/logs/audit", &params)?;
    let client = ApiClient::new(config);
    let result = client.get_paginated::<AuditLogList>(&endpoint).await;
    spinner.finish_and_clear();
    let paginated = result?;
    let result = paginated.data;
    let fallback_meta = PaginationMeta {
        total: result.total,
        limit: result.limit,
        offset: result.offset,
        has_more: result.has_more,
    };
    let page_meta = paginated.pagination.as_ref().unwrap_or(&fallback_meta);

    if context.json_output() {
        print_json(&result);
        return Ok(());
    }

    if result.logs.is_empty() {
        print_info("No audit logs found");
        print_pagination_footer(0, Some(page_meta));
        return Ok(());
    }

    let count = result.logs.len();
    print_section(&format!("Audit Logs ({} of {})", count, page_meta.total));

    let mut table = create_table();
    table.set_titles(row![
        "Time".cyan(),
        "User".cyan(),
        "Action".cyan(),
        "Resource".cyan(),
        "Resource ID".cyan(),
        "IP".cyan(),
    ]);

    for entry in result.logs {
        let ts = if !entry.timestamp.is_empty() {
            entry.timestamp.as_str()
        } else {
            entry.created_at.as_deref().unwrap_or("")
        };
        table.add_row(row![
            format_date(ts).bright_black(),
            entry
                .username
                .unwrap_or_else(|| "system".bright_black().to_string()),
            entry.action,
            entry.resource,
            entry
                .resource_id
                .unwrap_or_else(|| "-".bright_black().to_string()),
            entry
                .ip_address
                .unwrap_or_else(|| "-".bright_black().to_string()),
        ]);
    }

    table.printstd();
    print_pagination_footer(count, Some(page_meta));
    Ok(())
}

#[cfg(test)]
#[path = "audit.tests.rs"]
mod tests;
