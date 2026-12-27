use crate::cli::CommandContext;
use crate::config::{AuthKind, Config};
use crate::error::{CliError, Result};
use crate::secure_storage::SecureStorage;
use crate::utils::{
    confirm_destructive, create_table, print_dry_run, print_info, print_json, print_section,
    print_success,
};
use colored::Colorize;
use prettytable::row;
use serde::Serialize;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ContextSummary {
    name: String,
    host: String,
    active: bool,
    authenticated: bool,
    auth_method: &'static str,
    username: Option<String>,
    user_id: Option<String>,
}

fn validate_strict_profile_name(name: &str) -> Result<()> {
    if name != name.trim() {
        return Err(CliError::Config(
            "Profile name must not contain leading or trailing whitespace".to_string(),
        ));
    }
    Config::validate_profile_name(name)
}

fn auth_method_str(kind: AuthKind, authenticated: bool) -> &'static str {
    if !authenticated {
        return "none";
    }
    match kind {
        AuthKind::Jwt => "jwt",
        AuthKind::ApiKey => "api_key",
    }
}

pub async fn list(context: &CommandContext) -> Result<()> {
    let config_path = Config::resolved_path(context.config_path())?;
    let config = Config::load_raw_with_path_and_policy(
        Some(config_path.as_path()),
        context.global().allow_insecure_http,
    )?;

    let mut entries = Vec::new();
    for (name, profile) in &config.profiles {
        let authenticated = Config::profile_has_token_with_policy(
            name,
            &profile.host,
            config_path.as_path(),
            profile.allow_insecure_http || context.global().allow_insecure_http,
        )?;
        entries.push(ContextSummary {
            name: name.clone(),
            host: profile.host.clone(),
            active: config.active_profile.as_deref() == Some(name.as_str()),
            authenticated,
            auth_method: auth_method_str(profile.auth_kind, authenticated),
            username: profile.username.clone(),
            user_id: profile.user_id.clone(),
        });
    }

    if context.json_output() {
        print_json(&serde_json::json!({
            "activeProfile": config.active_profile,
            "defaultHost": config.host,
            "profiles": entries,
        }));
        return Ok(());
    }

    if entries.is_empty() {
        print_info("No named contexts configured. Add one with 'aecli context add <name> <url>'.");
        print_info(&format!("Default host: {}", config.host.bright_black()));
        return Ok(());
    }

    print_section(&format!("Contexts ({})", entries.len()));

    let mut table = create_table();
    table.set_titles(row![
        "Active".cyan(),
        "Name".cyan(),
        "Host".cyan(),
        "User".cyan(),
        "Auth".cyan(),
    ]);

    for entry in entries {
        table.add_row(row![
            if entry.active {
                "*".green().bold().to_string()
            } else {
                "".to_string()
            },
            if entry.active {
                entry.name.bold().to_string()
            } else {
                entry.name
            },
            entry.host,
            entry
                .username
                .unwrap_or_else(|| "-".bright_black().to_string()),
            if entry.authenticated {
                entry.auth_method.green().to_string()
            } else {
                "unauthenticated".bright_black().to_string()
            },
        ]);
    }

    table.printstd();
    Ok(())
}

pub async fn add(
    context: &CommandContext,
    name: &str,
    host: Option<String>,
    activate: bool,
) -> Result<()> {
    validate_strict_profile_name(name)?;
    let raw_host = host
        .or_else(|| context.global().host.clone())
        .ok_or_else(|| {
            CliError::Config("Host URL is required. Pass <url> or --host <url>.".to_string())
        })?;
    let allow_insecure_http = context.global().allow_insecure_http;
    let normalized_host = Config::normalize_host_url_with_policy(&raw_host, allow_insecure_http)?;

    if context.dry_run() {
        print_dry_run(
            context,
            &format!("Would save context '{}' ({})", name, normalized_host),
            &serde_json::json!({
                "dryRun": true,
                "command": "context.add",
                "name": name,
                "host": normalized_host,
                "activate": activate,
            }),
        );
        return Ok(());
    }

    let config_path = Config::resolved_path(context.config_path())?;
    let mut config =
        Config::load_raw_with_path_and_policy(Some(config_path.as_path()), allow_insecure_http)?;

    if let Some(existing) = config.profiles.get_mut(name) {
        if existing.host != normalized_host {
            let old_key = Config::profile_storage_key_with_policy(
                Some(name),
                &existing.host,
                config_path.as_path(),
                existing.allow_insecure_http || allow_insecure_http,
            )?;
            let old_storage = SecureStorage::new(&old_key);
            old_storage.set_access_token(None)?;
            old_storage.set_refresh_token(None)?;
            existing.auth_kind = AuthKind::Jwt;
            existing.user_id = None;
            existing.username = None;
        }
    }

    config.upsert_profile_with_policy(name, &normalized_host, activate, allow_insecure_http)?;
    config.save_metadata_with_path(Some(config_path.as_path()))?;

    if context.json_output() {
        print_json(&serde_json::json!({
            "status": "ok",
            "action": "add",
            "name": name,
            "host": normalized_host,
            "active": config.active_profile.as_deref() == Some(name),
        }));
        return Ok(());
    }

    print_success(&format!("Context '{}' saved ({})", name, normalized_host));
    if config.active_profile.as_deref() == Some(name) {
        print_info(&format!("Active context is now '{}'", name.bold()));
    }
    Ok(())
}

pub async fn use_profile(context: &CommandContext, name: &str) -> Result<()> {
    validate_strict_profile_name(name)?;

    if context.dry_run() {
        print_dry_run(
            context,
            &format!("Would switch active context to '{}'", name),
            &serde_json::json!({
                "dryRun": true,
                "command": "context.use",
                "name": name,
            }),
        );
        return Ok(());
    }

    let config_path = Config::resolved_path(context.config_path())?;
    let mut config = Config::load_raw_with_path(Some(config_path.as_path()))?;
    config.set_active_profile(name)?;
    config.save_metadata_with_path(Some(config_path.as_path()))?;

    if context.json_output() {
        print_json(&serde_json::json!({
            "status": "ok",
            "action": "use",
            "name": name,
            "host": config.host,
        }));
        return Ok(());
    }

    print_success(&format!(
        "Switched active context to '{}' ({})",
        name, config.host
    ));
    Ok(())
}

pub async fn remove(context: &CommandContext, name: &str, force: bool) -> Result<()> {
    validate_strict_profile_name(name)?;

    if context.dry_run() {
        print_dry_run(
            context,
            &format!("Would remove context '{}'", name),
            &serde_json::json!({
                "dryRun": true,
                "command": "context.remove",
                "name": name,
            }),
        );
        return Ok(());
    }

    if !confirm_destructive(
        context,
        force,
        format!(
            "Remove context '{}' and clear its stored credentials?",
            name
        ),
    )? {
        print_info("Removal cancelled");
        return Ok(());
    }

    let config_path = Config::resolved_path(context.config_path())?;
    let mut config = Config::load_raw_with_path(Some(config_path.as_path()))?;
    let was_active = config.active_profile.as_deref() == Some(name);
    config.remove_profile_with_path(name, Some(config_path.as_path()))?;

    if context.json_output() {
        print_json(&serde_json::json!({
            "status": "ok",
            "action": "remove",
            "name": name,
            "activeProfile": config.active_profile,
        }));
        return Ok(());
    }

    print_success(&format!("Context '{}' removed", name));
    if was_active {
        print_info(
            "Active context cleared. Run 'aecli context use <name>' to select another profile.",
        );
    }
    Ok(())
}

pub async fn show(context: &CommandContext, name: Option<String>) -> Result<()> {
    let config_path = Config::resolved_path(context.config_path())?;
    let requested = name.as_deref().or(context.global().profile.as_deref());
    if let Some(req_name) = requested {
        validate_strict_profile_name(req_name)?;
    }
    let mut config = Config::load_with_profile_and_policy(
        Some(config_path.as_path()),
        requested,
        context.global().allow_insecure_http,
    )?;
    if let Some(host) = &context.global().host {
        config.override_host_and_reload_tokens_with_policy(
            host,
            config_path.as_path(),
            config.allow_insecure_http || context.global().allow_insecure_http,
        )?;
    }

    let authenticated = config.is_authenticated();
    let auth_method = auth_method_str(config.auth_kind(), authenticated);
    let profile_name = config.selected_profile.clone();

    if context.json_output() {
        print_json(&serde_json::json!({
            "profile": profile_name,
            "activeProfile": config.active_profile,
            "host": config.host,
            "authenticated": authenticated,
            "authMethod": auth_method,
            "username": config.username,
            "userId": config.user_id,
            "configPath": config_path.display().to_string(),
        }));
        return Ok(());
    }

    print_section("Current Context");
    println!();
    println!(
        "  {:<16} {}",
        "Profile:".bright_black(),
        profile_name.as_deref().unwrap_or("default").bold()
    );
    println!("  {:<16} {}", "Host:".bright_black(), config.host);
    println!(
        "  {:<16} {}",
        "Authenticated:".bright_black(),
        if authenticated {
            "yes".green().to_string()
        } else {
            "no".yellow().to_string()
        }
    );
    println!("  {:<16} {}", "Auth Method:".bright_black(), auth_method);
    println!(
        "  {:<16} {}",
        "Username:".bright_black(),
        config.username.as_deref().unwrap_or("N/A")
    );
    println!(
        "  {:<16} {}",
        "Config Path:".bright_black(),
        config_path.display().to_string().bright_black()
    );
    println!();
    Ok(())
}

#[cfg(test)]
#[path = "context.tests.rs"]
mod tests;
