use crate::api::ApiClient;
use crate::cli::CommandContext;
use crate::error::Result;
use crate::types::{JobCleanupResult, JobInfo};
use crate::utils::{
    create_spinner, format_date, print_info, print_json, print_section, print_success, truncate,
};
use colored::Colorize;
use dialoguer::Confirm;
use prettytable::{row, Table};

pub async fn jobs(context: &CommandContext) -> Result<()> {
    let config = context.require_auth()?;
    let spinner = create_spinner(context.spinner_enabled(), "Fetching jobs...");

    let client = ApiClient::new(config);
    let result: Result<Vec<JobInfo>> = client.get("/api/jobs").await;
    spinner.finish_and_clear();
    let jobs = result?;

    if context.json_output() {
        print_json(&jobs);
        return Ok(());
    }

    if jobs.is_empty() {
        print_info("No jobs found");
        return Ok(());
    }

    print_section(&format!("Jobs ({})", jobs.len()));

    let mut table = Table::new();
    table.add_row(row![
        "ID".cyan(),
        "Type".cyan(),
        "Status".cyan(),
        "Progress".cyan(),
        "Resource".cyan(),
        "Created".cyan(),
    ]);

    for job in jobs {
        table.add_row(row![
            truncate(&job.id, 8).bright_black(),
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
    Ok(())
}

pub async fn cleanup(context: &CommandContext) -> Result<()> {
    if context.dry_run() {
        print_json(&serde_json::json!({
            "dryRun": true,
            "command": "maintenance.cleanup",
            "olderThanDays": 30,
        }));
        return Ok(());
    }

    if !context.skip_confirmations() {
        let confirmed = Confirm::new()
            .with_prompt("Cleanup old jobs?")
            .default(false)
            .interact()
            .unwrap_or(false);

        if !confirmed {
            return Ok(());
        }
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
