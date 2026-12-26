use crate::api::ApiClient;
use crate::cli::{CommandContext, ScheduleCreateArgs};
use crate::error::{CliError, Result};
use crate::types::{CreateScheduledTaskRequest, ScheduledTask, ScheduledTaskRun};
use crate::utils::{
    confirm_destructive, create_spinner, create_table, format_date, format_status, print_dry_run,
    print_info, print_json, print_section, print_success, truncate,
};
use colored::Colorize;
use prettytable::row;
use serde_json::Value;

const ALLOWED_TARGET_TYPES: &[&str] = &["server", "group", "tag", "fleet"];
const ALLOWED_ACTIONS: &[&str] = &[
    "graceful_restart",
    "console_command",
    "snapshot",
    "template_rollout",
    "plugin_update_check",
];

pub(crate) fn validate_cron_expression(expr: &str) -> Result<String> {
    let trimmed = expr.trim();
    let fields: Vec<&str> = trimmed.split_whitespace().collect();
    if fields.len() != 5 {
        return Err(CliError::Config(format!(
            "Invalid cron expression '{}': expected 5 whitespace-separated fields (min hour dom month dow)",
            expr
        )));
    }
    Ok(fields.join(" "))
}

pub async fn list(context: &CommandContext) -> Result<()> {
    let config = context.require_auth()?;
    let spinner = create_spinner(context.spinner_enabled(), "Fetching scheduled tasks...");
    let client = ApiClient::new(config);
    let result: Result<Vec<ScheduledTask>> = client.get("/api/schedules").await;
    spinner.finish_and_clear();
    let tasks = result?;

    if context.json_output() {
        print_json(&tasks);
        return Ok(());
    }

    if tasks.is_empty() {
        print_info("No scheduled tasks configured");
        return Ok(());
    }

    print_section(&format!("Scheduled Tasks ({})", tasks.len()));
    let mut table = create_table();
    table.set_titles(row![
        "ID".cyan(),
        "Name".cyan(),
        "Cron".cyan(),
        "TZ".cyan(),
        "Target".cyan(),
        "Action".cyan(),
        "Enabled".cyan(),
        "Last Status".cyan(),
        "Next Run".cyan(),
    ]);

    for task in tasks {
        let target = match task.target_id.as_deref().filter(|v| !v.is_empty()) {
            Some(tid) => format!("{}:{}", task.target_type, tid),
            None => task.target_type.clone(),
        };
        table.add_row(row![
            task.id.bright_black(),
            task.name,
            task.cron_expr,
            task.timezone,
            target,
            task.action,
            if task.enabled {
                "yes".green().to_string()
            } else {
                "no".bright_black().to_string()
            },
            task.last_status
                .as_deref()
                .map(format_status)
                .unwrap_or_else(|| "-".bright_black().to_string()),
            task.next_run_at
                .as_deref()
                .map(format_date)
                .unwrap_or_else(|| "-".bright_black().to_string()),
        ]);
    }
    table.printstd();
    Ok(())
}

pub async fn create(context: &CommandContext, args: &ScheduleCreateArgs) -> Result<()> {
    let name = args.name.trim();
    if name.is_empty() {
        return Err(CliError::Config(
            "Schedule name cannot be empty".to_string(),
        ));
    }
    let cron_expr = validate_cron_expression(&args.cron)?;
    let timezone = args.timezone.trim();
    if timezone.is_empty() {
        return Err(CliError::Config("Timezone cannot be empty".to_string()));
    }
    let target_type = args.target_type.trim().to_ascii_lowercase();
    if !ALLOWED_TARGET_TYPES.contains(&target_type.as_str()) {
        return Err(CliError::Config(
            "--target-type must be one of: server, group, tag, fleet".to_string(),
        ));
    }
    let target_id = args
        .target_id
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_string);
    if target_type != "fleet" && target_id.is_none() {
        return Err(CliError::Config(format!(
            "--target-id is required when --target-type is '{}'",
            target_type
        )));
    }
    let action = args.action.trim().to_ascii_lowercase();
    if !ALLOWED_ACTIONS.contains(&action.as_str()) {
        return Err(CliError::Config(
            "--action must be one of: graceful_restart, console_command, snapshot, template_rollout, plugin_update_check"
                .to_string(),
        ));
    }
    let payload: Option<Value> = match args
        .payload
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(raw) => {
            let parsed: Value = serde_json::from_str(raw)
                .map_err(|err| CliError::Config(format!("Invalid JSON for --payload: {}", err)))?;
            if !parsed.is_object() {
                return Err(CliError::Config(
                    "--payload must be a JSON object".to_string(),
                ));
            }
            Some(parsed)
        }
        None => None,
    };

    let req = CreateScheduledTaskRequest {
        name: name.to_string(),
        cron_expr,
        timezone: timezone.to_string(),
        target_type,
        target_id,
        action,
        payload,
        enabled: !args.disabled,
    };

    if context.dry_run() {
        print_dry_run(
            context,
            &format!("Would create schedule '{}' ({})", req.name, req.cron_expr),
            &serde_json::json!({
                "dryRun": true,
                "command": "schedules.create",
                "payload": req,
            }),
        );
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Creating scheduled task '{}'...", req.name),
    );
    let client = ApiClient::new(config);
    let result: Result<ScheduledTask> = client.post("/api/schedules", &req).await;
    spinner.finish_and_clear();
    let created = result?;

    if context.json_output() {
        print_json(&created);
    } else {
        print_success(&format!(
            "Scheduled task '{}' created (ID: {})",
            created.name, created.id
        ));
    }
    Ok(())
}

pub async fn delete(context: &CommandContext, id: &str, force: bool) -> Result<()> {
    let encoded_id = ApiClient::encode_path_segment(id)?;
    if context.dry_run() {
        print_dry_run(
            context,
            &format!("Would delete scheduled task {}", id),
            &serde_json::json!({
                "dryRun": true,
                "command": "schedules.delete",
                "id": id,
            }),
        );
        return Ok(());
    }

    if !confirm_destructive(context, force, format!("Delete scheduled task {}?", id))? {
        print_info("Deletion cancelled");
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Deleting scheduled task {}...", id),
    );
    let client = ApiClient::new(config);
    let result = client
        .delete(&format!("/api/schedules/{}", encoded_id))
        .await;
    spinner.finish_and_clear();
    result?;

    if context.json_output() {
        print_json(&serde_json::json!({ "status": "ok", "action": "delete", "id": id }));
    } else {
        print_success(&format!("Scheduled task {} deleted", id));
    }
    Ok(())
}

pub async fn run_now(context: &CommandContext, id: &str) -> Result<()> {
    let encoded_id = ApiClient::encode_path_segment(id)?;
    if context.dry_run() {
        print_dry_run(
            context,
            &format!("Would trigger immediate run of scheduled task {}", id),
            &serde_json::json!({
                "dryRun": true,
                "command": "schedules.run",
                "id": id,
            }),
        );
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Triggering scheduled task {}...", id),
    );
    let client = ApiClient::new(config);
    let result: Result<Value> = client
        .post(
            &format!("/api/schedules/{}/run", encoded_id),
            &serde_json::json!({}),
        )
        .await;
    spinner.finish_and_clear();
    let res = result?;

    if context.json_output() {
        print_json(&res);
    } else {
        print_success(&format!("Scheduled task {} triggered", id));
    }
    Ok(())
}

pub async fn runs(context: &CommandContext, id: &str, limit: usize) -> Result<()> {
    let encoded_id = ApiClient::encode_path_segment(id)?;
    if limit == 0 || limit > 500 {
        return Err(CliError::Config(
            "--limit must be between 1 and 500".to_string(),
        ));
    }

    let endpoint = ApiClient::build_query_path(
        &format!("/api/schedules/{}/runs", encoded_id),
        &[("limit", limit.to_string())],
    )?;
    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Fetching run history for schedule {}...", id),
    );
    let client = ApiClient::new(config);
    let result: Result<Vec<ScheduledTaskRun>> = client.get(&endpoint).await;
    spinner.finish_and_clear();
    let history = result?;

    if context.json_output() {
        print_json(&history);
        return Ok(());
    }

    if history.is_empty() {
        print_info("No runs recorded for this schedule");
        return Ok(());
    }

    print_section(&format!("Schedule Runs for {} ({})", id, history.len()));
    let mut table = create_table();
    table.set_titles(row![
        "Run ID".cyan(),
        "Status".cyan(),
        "Started".cyan(),
        "Completed".cyan(),
        "Error".cyan(),
    ]);

    for run in history {
        table.add_row(row![
            run.id.bright_black(),
            format_status(&run.status),
            run.started_at
                .as_deref()
                .map(format_date)
                .unwrap_or_else(|| "-".to_string()),
            run.completed_at
                .as_deref()
                .map(format_date)
                .unwrap_or_else(|| "-".to_string()),
            run.error
                .as_deref()
                .map(|e| truncate(e, 44))
                .unwrap_or_else(|| "-".to_string()),
        ]);
    }
    table.printstd();
    Ok(())
}

#[cfg(test)]
#[path = "schedules.tests.rs"]
mod tests;
