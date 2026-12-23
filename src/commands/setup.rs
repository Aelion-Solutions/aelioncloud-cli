use crate::api::ApiClient;
use crate::cli::{CommandContext, SetupCompleteArgs};
use crate::error::Result;
use crate::types::{SetupCompleteResult, SetupStatus};
use crate::utils::{create_spinner, print_json, print_section, print_success};
use colored::Colorize;

pub async fn status(context: &CommandContext) -> Result<()> {
    let config = context.load_config()?;
    let spinner = create_spinner(context.spinner_enabled(), "Checking setup status...");

    let client = ApiClient::new(config);
    let status: SetupStatus = client.get("/api/setup/status").await?;

    spinner.finish_and_clear();

    if context.json_output() {
        print_json(&status);
        return Ok(());
    }

    print_section("Setup Status");
    println!();
    println!(
        "  {:<16} {}",
        "Setup Required:".bright_black(),
        if status.setup_required {
            "yes".yellow().to_string()
        } else {
            "no".green().to_string()
        }
    );
    println!(
        "  {:<16} {}",
        "Admin Exists:".bright_black(),
        if status.admin_exists {
            "yes".green().to_string()
        } else {
            "no".yellow().to_string()
        }
    );
    println!();
    Ok(())
}

pub async fn complete(context: &CommandContext, args: &SetupCompleteArgs) -> Result<()> {
    let mut payload = serde_json::Map::new();
    payload.insert(
        "adminUsername".to_string(),
        serde_json::json!(args.admin_username),
    );
    payload.insert(
        "adminEmail".to_string(),
        serde_json::json!(args.admin_email),
    );
    if let Some(password) = &args.admin_password {
        payload.insert("adminPassword".to_string(), serde_json::json!(password));
    }
    if let Some(current_password) = &args.current_password {
        payload.insert(
            "currentPassword".to_string(),
            serde_json::json!(current_password),
        );
    }
    if let Some(site_name) = &args.site_name {
        payload.insert("siteName".to_string(), serde_json::json!(site_name));
    }
    if let Some(site_desc) = &args.site_description {
        payload.insert("siteDescription".to_string(), serde_json::json!(site_desc));
    }
    if let Some(frontend_url) = &args.frontend_url {
        payload.insert("frontendUrl".to_string(), serde_json::json!(frontend_url));
    }
    if let Some(backend_url) = &args.backend_url {
        payload.insert("backendUrl".to_string(), serde_json::json!(backend_url));
    }
    if let Some(allow_registration) = args.allow_registration {
        payload.insert(
            "allowRegistration".to_string(),
            serde_json::json!(allow_registration),
        );
    }
    if let Some(two_factor) = args.two_factor {
        payload.insert(
            "twoFactorEnabled".to_string(),
            serde_json::json!(two_factor),
        );
    }
    if let Some(max_attempts) = args.max_login_attempts {
        payload.insert(
            "maxLoginAttempts".to_string(),
            serde_json::json!(max_attempts),
        );
    }

    if context.dry_run() {
        let mut redacted = payload.clone();
        if redacted.contains_key("adminPassword") {
            redacted.insert("adminPassword".to_string(), serde_json::json!("********"));
        }
        if redacted.contains_key("currentPassword") {
            redacted.insert("currentPassword".to_string(), serde_json::json!("********"));
        }
        print_json(&serde_json::json!({
            "dryRun": true,
            "command": "setup.complete",
            "payload": redacted,
        }));
        return Ok(());
    }

    let config = context.load_config()?;
    let spinner = create_spinner(context.spinner_enabled(), "Completing initial setup...");

    let client = ApiClient::new(config);
    let body = serde_json::Value::Object(payload);
    let result: SetupCompleteResult = client
        .post_with_headers(
            "/api/setup/complete",
            &body,
            &[("X-Setup-Token", args.token.as_str())],
        )
        .await?;

    spinner.finish_and_clear();

    if context.json_output() {
        print_json(&result);
        return Ok(());
    }

    print_success(
        result
            .message
            .as_deref()
            .unwrap_or("Setup completed successfully"),
    );
    Ok(())
}

#[cfg(test)]
#[path = "setup.tests.rs"]
mod tests;
