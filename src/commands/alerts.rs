use crate::api::ApiClient;
use crate::cli::{AlertCreateArgs, CommandContext};
use crate::error::{CliError, Result};
use crate::types::{
    CreateNotificationChannelRequest, NotificationChannel, NotificationDelivery,
    NotificationTestResult,
};
use crate::utils::{
    confirm_destructive, create_spinner, create_table, format_date, format_status, print_dry_run,
    print_info, print_json, print_section, print_success, print_warn, truncate,
};
use colored::Colorize;
use prettytable::row;

const ALLOWED_CHANNEL_TYPES: &[&str] = &["discord", "slack", "webhook"];
const ALLOWED_SEVERITIES: &[&str] = &["info", "warning", "critical"];

fn normalize_channel_type(raw: &str) -> Result<String> {
    let value = raw.trim().to_ascii_lowercase();
    if ALLOWED_CHANNEL_TYPES.contains(&value.as_str()) {
        Ok(value)
    } else {
        Err(CliError::Config(
            "--type must be one of: discord, slack, webhook".to_string(),
        ))
    }
}

fn normalize_severity(raw: Option<&str>) -> Result<Option<String>> {
    let Some(raw_val) = raw.map(str::trim).filter(|v| !v.is_empty()) else {
        return Ok(None);
    };
    let lower = raw_val.to_ascii_lowercase();
    if ALLOWED_SEVERITIES.contains(&lower.as_str()) {
        Ok(Some(lower))
    } else {
        Err(CliError::Config(
            "--min-severity must be one of: info, warning, critical".to_string(),
        ))
    }
}

pub async fn list(context: &CommandContext) -> Result<()> {
    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        "Fetching alert notification channels...",
    );
    let client = ApiClient::new(config);
    let result: Result<Vec<NotificationChannel>> = client.get("/api/notifications/channels").await;
    spinner.finish_and_clear();
    let channels = result?;

    if context.json_output() {
        let redacted: Vec<NotificationChannel> =
            channels.iter().map(NotificationChannel::redacted).collect();
        print_json(&redacted);
        return Ok(());
    }

    if channels.is_empty() {
        print_info("No alert notification channels configured");
        return Ok(());
    }

    print_section(&format!("Alert Channels ({})", channels.len()));
    let mut table = create_table();
    table.set_titles(row![
        "ID".cyan(),
        "Name".cyan(),
        "Type".cyan(),
        "Enabled".cyan(),
        "Severity".cyan(),
        "Cooldown".cyan(),
        "Events".cyan(),
        "HMAC".cyan(),
    ]);

    for ch in channels {
        let events_label = if ch.events.is_empty() {
            "all".to_string()
        } else {
            truncate(&ch.events.join(", "), 36)
        };
        table.add_row(row![
            ch.id.bright_black(),
            ch.name,
            ch.channel_type,
            if ch.enabled {
                "yes".green().to_string()
            } else {
                "no".bright_black().to_string()
            },
            ch.min_severity.as_deref().unwrap_or("info"),
            ch.cooldown_sec
                .map(|s| format!("{}s", s))
                .unwrap_or_else(|| "-".to_string()),
            events_label,
            if ch.has_secret { "yes" } else { "no" },
        ]);
    }
    table.printstd();
    Ok(())
}

pub async fn create(context: &CommandContext, args: &AlertCreateArgs) -> Result<()> {
    let name = args.name.trim();
    if name.is_empty() {
        return Err(CliError::Config(
            "Alert channel name cannot be empty".to_string(),
        ));
    }
    let channel_type = normalize_channel_type(&args.channel_type)?;
    let url = args.url.trim();
    if url.is_empty() || !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err(CliError::Config(
            "Alert webhook --url must start with https:// or http://".to_string(),
        ));
    }
    let min_severity = normalize_severity(args.min_severity.as_deref())?;
    if let Some(cooldown) = args.cooldown {
        if cooldown < 0 {
            return Err(CliError::Config(
                "--cooldown cannot be negative".to_string(),
            ));
        }
    }
    let events: Vec<String> = args
        .events
        .iter()
        .map(|e| e.trim().to_string())
        .filter(|e| !e.is_empty())
        .collect();
    let secret = args
        .secret
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let req = CreateNotificationChannelRequest {
        name: name.to_string(),
        channel_type,
        url: url.to_string(),
        secret,
        events,
        enabled: !args.disabled,
        min_severity,
        cooldown_sec: args.cooldown,
    };

    if context.dry_run() {
        print_dry_run(
            context,
            &format!(
                "Would create {} alert channel '{}'",
                req.channel_type, req.name
            ),
            &serde_json::json!({
                "dryRun": true,
                "command": "alerts.create",
                "name": req.name,
                "type": req.channel_type,
                "url": "[REDACTED]",
                "hasSecret": req.secret.is_some(),
                "events": req.events,
                "enabled": req.enabled,
                "minSeverity": req.min_severity,
                "cooldownSec": req.cooldown_sec,
            }),
        );
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Creating alert channel '{}'...", req.name),
    );
    let client = ApiClient::new(config);
    let result: Result<NotificationChannel> =
        client.post("/api/notifications/channels", &req).await;
    spinner.finish_and_clear();
    let created = result?;

    if context.json_output() {
        print_json(&created.redacted());
    } else {
        print_success(&format!(
            "Alert channel '{}' created (ID: {})",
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
            &format!("Would delete alert channel {}", id),
            &serde_json::json!({
                "dryRun": true,
                "command": "alerts.delete",
                "id": id,
            }),
        );
        return Ok(());
    }

    if !confirm_destructive(
        context,
        force,
        format!("Delete alert notification channel {}?", id),
    )? {
        print_info("Deletion cancelled");
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Deleting alert channel {}...", id),
    );
    let client = ApiClient::new(config);
    let result = client
        .delete(&format!("/api/notifications/channels/{}", encoded_id))
        .await;
    spinner.finish_and_clear();
    result?;

    if context.json_output() {
        print_json(&serde_json::json!({ "status": "ok", "action": "delete", "id": id }));
    } else {
        print_success(&format!("Alert channel {} deleted", id));
    }
    Ok(())
}

pub async fn test_channel(context: &CommandContext, id: &str) -> Result<()> {
    let encoded_id = ApiClient::encode_path_segment(id)?;
    if context.dry_run() {
        print_dry_run(
            context,
            &format!("Would send test alert to channel {}", id),
            &serde_json::json!({
                "dryRun": true,
                "command": "alerts.test",
                "id": id,
            }),
        );
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Sending test notification to channel {}...", id),
    );
    let client = ApiClient::new(config);
    let result: Result<NotificationTestResult> = client
        .post(
            &format!("/api/notifications/channels/{}/test", encoded_id),
            &serde_json::json!({}),
        )
        .await;
    spinner.finish_and_clear();
    let res = result?;

    if context.json_output() {
        print_json(&res);
        return Ok(());
    }

    if res.delivered {
        let code_note = res
            .status_code
            .map(|c| format!(" (HTTP {})", c))
            .unwrap_or_default();
        print_success(&format!(
            "Test notification delivered to channel {}{}",
            id, code_note
        ));
    } else {
        print_warn(&format!(
            "Test notification to channel {} failed: {}",
            id,
            res.error.as_deref().unwrap_or("unknown delivery error")
        ));
    }
    Ok(())
}

pub async fn deliveries(context: &CommandContext, limit: usize) -> Result<()> {
    if limit == 0 || limit > 500 {
        return Err(CliError::Config(
            "--limit must be between 1 and 500".to_string(),
        ));
    }

    let endpoint = ApiClient::build_query_path(
        "/api/notifications/deliveries",
        &[("limit", limit.to_string())],
    )?;
    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        "Fetching alert delivery history...",
    );
    let client = ApiClient::new(config);
    let result: Result<Vec<NotificationDelivery>> = client.get(&endpoint).await;
    spinner.finish_and_clear();
    let items = result?;

    if context.json_output() {
        print_json(&items);
        return Ok(());
    }

    if items.is_empty() {
        print_info("No alert deliveries recorded");
        return Ok(());
    }

    print_section(&format!("Alert Deliveries ({})", items.len()));
    let mut table = create_table();
    table.set_titles(row![
        "Time".cyan(),
        "Channel".cyan(),
        "Event".cyan(),
        "Status".cyan(),
        "HTTP".cyan(),
        "Error".cyan(),
    ]);

    for item in items {
        let status_str = item.status.as_deref().unwrap_or_else(|| {
            if item.delivered.unwrap_or(false) {
                "delivered"
            } else {
                "failed"
            }
        });
        table.add_row(row![
            item.created_at
                .as_deref()
                .map(format_date)
                .unwrap_or_else(|| "-".to_string()),
            item.channel_name.as_deref().unwrap_or(&item.channel_id),
            item.event,
            format_status(status_str),
            item.status_code
                .map(|c| c.to_string())
                .unwrap_or_else(|| "-".to_string()),
            item.error
                .as_deref()
                .map(|e| truncate(e, 40))
                .unwrap_or_else(|| "-".to_string()),
        ]);
    }
    table.printstd();
    Ok(())
}

#[cfg(test)]
#[path = "alerts.tests.rs"]
mod tests;
