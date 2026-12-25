use crate::api::ApiClient;
use crate::cli::{CommandContext, PaginationArgs};
use crate::error::Result;
use crate::types::{JobCleanupResult, JobInfo};
use crate::utils::{
    append_pagination_params, confirm_destructive, create_spinner, create_table, format_date,
    print_dry_run, print_info, print_json, print_pagination_footer, print_section, print_success,
    truncate,
};
use colored::Colorize;
use prettytable::row;

#[cfg(test)]
pub async fn jobs(context: &CommandContext) -> Result<()> {
    jobs_paginated(context, &PaginationArgs::default()).await
}

pub async fn jobs_paginated(context: &CommandContext, pagination: &PaginationArgs) -> Result<()> {
    let mut params = Vec::new();
    append_pagination_params(&mut params, pagination)?;
    let endpoint = if params.is_empty() {
        "/api/jobs".to_string()
    } else {
        ApiClient::build_query_path("/api/jobs", &params)?
    };

    let config = context.require_auth()?;
    let spinner = create_spinner(context.spinner_enabled(), "Fetching jobs...");

    let client = ApiClient::new(config);
    let result = client.get_paginated::<Vec<JobInfo>>(&endpoint).await;
    spinner.finish_and_clear();
    let paginated = result?;
    let jobs = paginated.data;
    let page_meta = paginated.pagination;

    if context.json_output() {
        print_json(&jobs);
        return Ok(());
    }

    if jobs.is_empty() {
        print_info("No jobs found");
        print_pagination_footer(0, page_meta.as_ref());
        return Ok(());
    }

    let count = jobs.len();
    print_section(&format!("Jobs ({})", count));

    let mut table = create_table();
    table.set_titles(row![
        "ID".cyan(),
        "Type".cyan(),
        "Status".cyan(),
        "Progress".cyan(),
        "Resource".cyan(),
        "Created".cyan(),
    ]);

    for job in jobs {
        table.add_row(row![
            job.id.bright_black(),
            job.type_,
            job.status,
            format!("{}%", job.progress),
            match (job.resource_type, job.resource_id) {
                (Some(resource_type), Some(resource_id)) => {
                    truncate(&format!("{}:{}", resource_type, resource_id), 24)
                }
                _ => "N/A".bright_black().to_string(),
            },
            format_date(&job.created_at),
        ]);
    }

    table.printstd();
    print_pagination_footer(count, page_meta.as_ref());
    Ok(())
}

pub async fn cleanup(context: &CommandContext, force: bool) -> Result<()> {
    if context.dry_run() {
        print_dry_run(
            context,
            "Would clean up old jobs (older than 30 days)",
            &serde_json::json!({
                "dryRun": true,
                "command": "maintenance.cleanup",
                "olderThanDays": 30,
            }),
        );
        return Ok(());
    }

    if !confirm_destructive(context, force, "Cleanup old jobs?")? {
        print_info("Cleanup cancelled");
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(context.spinner_enabled(), "Cleaning up jobs...");

    let client = ApiClient::new(config);
    let result: Result<JobCleanupResult> = client
        .post("/api/jobs/cleanup", &serde_json::json!({}))
        .await;
    spinner.finish_and_clear();
    let result = result?;

    if context.json_output() {
        print_json(&result);
        return Ok(());
    }

    let fallback;
    let msg = match result.message.as_deref() {
        Some(message) if !message.is_empty() => message,
        _ => {
            fallback = format!("Cleaned up {} old jobs", result.count);
            &fallback
        }
    };
    print_success(msg);
    Ok(())
}

#[cfg(test)]
#[path = "maintenance.tests.rs"]
mod tests;
