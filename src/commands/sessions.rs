use crate::api::ApiClient;
use crate::cli::CommandContext;
use crate::error::Result;
use crate::types::SessionInfo;
use crate::utils::{
    confirm_destructive, create_spinner, create_table, format_date, print_dry_run, print_info,
    print_json, print_section, print_success,
};
use colored::Colorize;
use prettytable::row;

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

    let mut table = create_table();
    table.set_titles(row![
        "ID".cyan(),
        "Device".cyan(),
        "IP".cyan(),
        "Last Used".cyan(),
        "Created".cyan(),
        "Expires".cyan()
    ]);

    for session in sessions {
        table.add_row(row![
            session.id.bright_black(),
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

pub async fn revoke(context: &CommandContext, id: &str, force: bool) -> Result<()> {
    let encoded_id = ApiClient::encode_path_segment(id)?;

    if context.dry_run() {
        print_dry_run(
            context,
            &format!("Would revoke session {}", id),
            &serde_json::json!({
                "dryRun": true,
                "command": "sessions.revoke",
                "id": id,
            }),
        );
        return Ok(());
    }

    if !confirm_destructive(context, force, format!("Revoke session {}?", id))? {
        print_info("Revocation cancelled");
        return Ok(());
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

pub async fn revoke_all(context: &CommandContext, force: bool) -> Result<()> {
    if context.dry_run() {
        print_dry_run(
            context,
            "Would revoke all active sessions",
            &serde_json::json!({
                "dryRun": true,
                "command": "sessions.revoke_all",
            }),
        );
        return Ok(());
    }

    if !confirm_destructive(context, force, "Revoke all sessions?")? {
        print_info("Revocation cancelled");
        return Ok(());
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
