use crate::api::ApiClient;
use crate::cli::CommandContext;
use crate::error::{CliError, Result};
use crate::utils::{
    create_spinner, print_info, print_json, print_section, print_success, truncate,
};
use colored::Colorize;
use prettytable::{row, Table};
use serde_json::Value;
use std::collections::BTreeMap;

pub fn parse_setting_value(raw: &str, force_string: bool) -> Value {
    if force_string {
        return Value::String(raw.to_string());
    }

    let trimmed = raw.trim();
    if trimmed == "true" {
        return Value::Bool(true);
    }
    if trimmed == "false" {
        return Value::Bool(false);
    }
    if trimmed == "null" {
        return Value::Null;
    }
    if let Ok(int_val) = trimmed.parse::<i64>() {
        return Value::from(int_val);
    }
    if let Ok(float_val) = trimmed.parse::<f64>() {
        if float_val.is_finite() {
            if let Some(num) = serde_json::Number::from_f64(float_val) {
                return Value::Number(num);
            }
        }
    }
    if (trimmed.starts_with('{') && trimmed.ends_with('}'))
        || (trimmed.starts_with('[') && trimmed.ends_with(']'))
    {
        if let Ok(parsed) = serde_json::from_str::<Value>(trimmed) {
            return parsed;
        }
    }

    Value::String(raw.to_string())
}

fn is_sensitive_setting_key(key: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    let leaf = lower.rsplit('.').next().unwrap_or(&lower);
    leaf.ends_with("password")
        || leaf.ends_with("secret")
        || leaf.ends_with("token")
        || leaf.ends_with("apikey")
        || leaf.ends_with("api_key")
}

fn format_setting_display(key: &str, value: &Value) -> String {
    if is_sensitive_setting_key(key) {
        if let Value::String(s) = value {
            if !s.is_empty() {
                return "********".bright_black().to_string();
            }
        }
    }
    match value {
        Value::String(s) => truncate(s, 64),
        Value::Null => "null".bright_black().to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        other => truncate(&other.to_string(), 64),
    }
}

pub async fn list(context: &CommandContext, category: Option<String>) -> Result<()> {
    let config = context.require_auth()?;
    let spinner = create_spinner(context.spinner_enabled(), "Fetching settings...");
    let client = ApiClient::new(config);

    let endpoint = match &category {
        Some(cat) => format!("/api/settings/category/{}", cat),
        None => "/api/settings".to_string(),
    };
    let settings: BTreeMap<String, Value> = client.get(&endpoint).await?;

    spinner.finish_and_clear();

    if context.json_output() {
        print_json(&settings);
        return Ok(());
    }

    if settings.is_empty() {
        print_info("No settings found");
        return Ok(());
    }

    let title = match &category {
        Some(cat) => format!("Settings: {} ({})", cat, settings.len()),
        None => format!("Settings ({})", settings.len()),
    };
    print_section(&title);

    let mut table = Table::new();
    table.add_row(row!["Key".cyan(), "Value".cyan()]);
    for (key, value) in &settings {
        table.add_row(row![key, format_setting_display(key, value)]);
    }
    table.printstd();
    Ok(())
}

pub async fn get(context: &CommandContext, key: &str) -> Result<()> {
    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Fetching setting {}...", key),
    );
    let client = ApiClient::new(config);
    let settings: BTreeMap<String, Value> = client.get("/api/settings").await?;
    spinner.finish_and_clear();

    let value = settings
        .get(key)
        .ok_or_else(|| CliError::Api(format!("Setting '{}' not found", key)))?;

    if context.json_output() {
        print_json(&serde_json::json!({
            "key": key,
            "value": value,
        }));
        return Ok(());
    }

    println!("{} = {}", key.bold(), format_setting_display(key, value));
    Ok(())
}

pub async fn set(
    context: &CommandContext,
    key: &str,
    raw_value: &str,
    force_string: bool,
) -> Result<()> {
    let value = parse_setting_value(raw_value, force_string);
    let body = serde_json::json!({ "value": value });

    if context.dry_run() {
        print_json(&serde_json::json!({
            "dryRun": true,
            "command": "settings.set",
            "key": key,
            "value": value,
        }));
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Updating setting {}...", key),
    );
    let client = ApiClient::new(config);
    client
        .put::<Value, _>(&format!("/api/settings/{}", key), &body)
        .await?;

    spinner.finish_and_clear();

    if context.json_output() {
        print_json(&serde_json::json!({
            "status": "ok",
            "key": key,
            "value": value,
        }));
    } else {
        print_success(&format!(
            "Updated {} = {}",
            key,
            format_setting_display(key, &value)
        ));
    }
    Ok(())
}

#[cfg(test)]
#[path = "settings.tests.rs"]
mod tests;
