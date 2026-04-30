use crate::api::ApiClient;
use crate::cli::CommandContext;
use crate::error::Result;
use crate::types::{ApiKeyInfo, CreateApiKeyRequest, CreatedApiKeyInfo};
use crate::utils::{
    create_spinner, format_date, print_json, print_section, print_success, truncate,
};
use chrono::{Duration, Utc};
use colored::Colorize;
use prettytable::{row, Table};

const DEFAULT_CLI_API_KEY_PERMISSIONS: &[&str] = &[
    "servers.read",
    "servers.execute",
    "servers.delete",
    "nodes.read",
    "logs.read",
];

pub async fn list(context: &CommandContext) -> Result<()> {
    let config = context.require_auth()?;
    let spinner = create_spinner(context.spinner_enabled(), "Fetching API keys...");

    let client = ApiClient::new(config);
    let keys: Vec<ApiKeyInfo> = client.get("/api/users/me/api-keys").await?;

    spinner.finish_and_clear();

    if context.json_output() {
        print_json(&keys);
        return Ok(());
    }

    print_section(&format!("API Keys ({})", keys.len()));

    let mut table = Table::new();
    table.add_row(row![
        "ID".cyan(),
        "Name".cyan(),
        "Prefix".cyan(),
        "Permissions".cyan(),
        "Last Used".cyan(),
        "Expires".cyan()
    ]);

    for key in keys {
        table.add_row(row![
            truncate(&key.id, 8).bright_black(),
            key.name,
            key.key_prefix.bright_black(),
            if key.permissions.is_empty() {
                "none".bright_black().to_string()
            } else {
                truncate(&key.permissions.join(", "), 40)
            },
            key.last_used_at
                .as_deref()
                .map(format_date)
                .unwrap_or_else(|| "Never".bright_black().to_string()),
            key.expires_at
                .as_deref()
                .map(format_date)
                .unwrap_or_else(|| "Never".bright_black().to_string()),
        ]);
    }

    table.printstd();
    Ok(())
}

pub async fn create(
    context: &CommandContext,
    name: &str,
    expires_in_days: Option<u32>,
    permissions: &[String],
) -> Result<()> {
    let permissions = if permissions.is_empty() {
        DEFAULT_CLI_API_KEY_PERMISSIONS
            .iter()
            .map(|value| (*value).to_string())
            .collect::<Vec<_>>()
    } else {
        permissions.to_vec()
    };

    let expires_at =
        expires_in_days.map(|days| (Utc::now() + Duration::days(days as i64)).to_rfc3339());

    if context.dry_run() {
        print_json(&serde_json::json!({
            "dryRun": true,
            "command": "api-keys.create",
            "name": name,
            "permissions": permissions,
            "expiresAt": expires_at,
        }));
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(context.spinner_enabled(), "Creating API key...");

    let client = ApiClient::new(config);
    let request = CreateApiKeyRequest {
        name: name.to_string(),
        permissions,
        expires_at,
    };
    let key: CreatedApiKeyInfo = client.post("/api/users/me/api-keys", &request).await?;

    spinner.finish_and_clear();

    if context.json_output() {
        print_json(&key);
        return Ok(());
    }

    print_success("API key created successfully");
    println!();
    println!("  {:<14} {}", "Name:".bright_black(), key.name.bold());
    println!("  {:<14} {}", "Key:".bright_black(), key.key);
    println!(
        "  {:<14} {}",
        "Prefix:".bright_black(),
        key.key_prefix.bright_black()
    );
    println!(
        "  {:<14} {}",
        "Permissions:".bright_black(),
        key.permissions.join(", ")
    );
    println!();
    Ok(())
}

pub async fn revoke(context: &CommandContext, id: &str) -> Result<()> {
    if context.dry_run() {
        print_json(&serde_json::json!({
            "dryRun": true,
            "command": "api-keys.revoke",
            "id": id,
        }));
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Revoking API key {}...", id),
    );

    let client = ApiClient::new(config);
    client
        .delete(&format!("/api/users/me/api-keys/{}", id))
        .await?;

    spinner.finish_and_clear();
    if context.json_output() {
        print_json(&serde_json::json!({ "status": "ok", "action": "revoke", "id": id }));
    } else {
        print_success(&format!("API key {} revoked", id));
    }
    Ok(())
}
