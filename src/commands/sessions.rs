use crate::api::ApiClient;
use crate::cli::CommandContext;
use crate::error::{CliError, Result};
use crate::types::SessionInfo;
use crate::utils::{
    create_spinner, format_date, print_info, print_json, print_section, print_success, truncate,
};
use colored::Colorize;
use dialoguer::Confirm;
use prettytable::{row, Table};
use reqwest::Url;

fn encode_path_segment(label: &str, value: &str) -> Result<String> {
    if value.trim().is_empty() {
        return Err(CliError::Config(format!("{} cannot be empty", label)));
    }
    if value.chars().any(char::is_control) {
        return Err(CliError::Config(format!(
            "Invalid {}: contains control characters",
            label
        )));
    }
    if value.contains('/')
        || value.contains('\\')
        || value == "."
        || value == ".."
        || value.contains("..")
    {
        return Err(CliError::Config(format!(
            "Invalid {}: must not contain path separators or traversal segments",
            label
        )));
    }

    let mut url = Url::parse("http://aelion.local/")
        .map_err(|err| CliError::Config(format!("Failed to encode {}: {}", label, err)))?;
    url.path_segments_mut()
        .map_err(|_| CliError::Config(format!("Failed to encode {}", label)))?
        .push(value);
    Ok(url.path().trim_start_matches('/').to_string())
}

pub async fn list(context: &CommandContext) -> Result<()> {
    let config = context.require_auth()?;
    let spinner = create_spinner(context.spinner_enabled(), "Fetching sessions...");

    let client = ApiClient::new(config);
    let result: Result<Vec<SessionInfo>> = client.get("/api/users/me/sessions").await;
    spinner.finish_and_clear();
    let sessions = result?;

    if context.json_output() {
        print_json(&sessions);
        return Ok(());
    }

    if sessions.is_empty() {
        print_info("No active sessions found");
        return Ok(());
    }

    print_section(&format!("Sessions ({})", sessions.len()));

    let mut table = Table::new();
    table.add_row(row![
        "ID".cyan(),
        "Device".cyan(),
        "IP".cyan(),
        "Last Used".cyan(),
        "Created".cyan(),
        "Expires".cyan()
    ]);

    for session in sessions {
        table.add_row(row![
            truncate(&session.id, 8).bright_black(),
            session
                .device_name
                .unwrap_or_else(|| "Unknown".bright_black().to_string()),
            session
                .ip_address
                .unwrap_or_else(|| "Unknown".bright_black().to_string()),
            format_date(&session.last_used_at),
            format_date(&session.created_at),
            format_date(&session.expires_at),
        ]);
    }

    table.printstd();
    Ok(())
}

pub async fn revoke(context: &CommandContext, id: &str) -> Result<()> {
    let encoded_id = encode_path_segment("session ID", id)?;

    if context.dry_run() {
        print_json(&serde_json::json!({
            "dryRun": true,
            "command": "sessions.revoke",
            "id": id,
        }));
        return Ok(());
    }

    if !context.skip_confirmations() {
        let confirmed = Confirm::new()
            .with_prompt(format!("Revoke session {}?", id))
            .default(false)
            .interact()
            .unwrap_or(false);
        if !confirmed {
            return Ok(());
        }
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Revoking session {}...", id),
    );

    let client = ApiClient::new(config);
    let result = client
        .delete(&format!("/api/users/me/sessions/{}", encoded_id))
        .await;
    spinner.finish_and_clear();
    result?;

    if context.json_output() {
        print_json(&serde_json::json!({ "status": "ok", "action": "revoke", "id": id }));
    } else {
        print_success(&format!("Session {} revoked", id));
    }
    Ok(())
}

pub async fn revoke_all(context: &CommandContext) -> Result<()> {
    if context.dry_run() {
        print_json(&serde_json::json!({
            "dryRun": true,
            "command": "sessions.revoke_all",
        }));
        return Ok(());
    }

    if !context.skip_confirmations() {
        let confirmed = Confirm::new()
            .with_prompt("Revoke all sessions?")
            .default(false)
            .interact()
            .unwrap_or(false);
        if !confirmed {
            return Ok(());
        }
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(context.spinner_enabled(), "Revoking all sessions...");

    let client = ApiClient::new(config);
    let result = client.delete("/api/users/me/sessions").await;
    spinner.finish_and_clear();
    result?;

    if context.json_output() {
        print_json(&serde_json::json!({ "status": "ok", "action": "revoke_all" }));
    } else {
        print_success("All sessions revoked");
    }
    Ok(())
}

#[cfg(test)]
#[path = "sessions.tests.rs"]
mod tests;
