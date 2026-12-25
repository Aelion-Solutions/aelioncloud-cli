use crate::api::ApiClient;
use crate::cli::CommandContext;
use crate::error::Result;
use crate::types::User;
use crate::utils::{create_spinner, format_date, print_info, print_json, print_section, truncate};
use colored::Colorize;
use prettytable::{row, Table};

pub async fn list(context: &CommandContext) -> Result<()> {
    let config = context.require_auth()?;
    let spinner = create_spinner(context.spinner_enabled(), "Fetching users...");

    let client = ApiClient::new(config);
    let result: Result<Vec<User>> = client.get("/api/users").await;
    spinner.finish_and_clear();
    let users = result?;

    if context.json_output() {
        print_json(&users);
        return Ok(());
    }

    if users.is_empty() {
        print_info("No users found");
        return Ok(());
    }

    print_section(&format!("Users ({})", users.len()));

    let mut table = Table::new();
    table.add_row(row![
        "ID".cyan(),
        "Username".cyan(),
        "Email".cyan(),
        "Role".cyan(),
        "Status".cyan(),
        "Last Login".cyan(),
    ]);

    for user in users {
        table.add_row(row![
            truncate(&user.id, 8).bright_black(),
            user.username,
            user.email
                .unwrap_or_else(|| "N/A".bright_black().to_string()),
            user.role_details
                .as_ref()
                .map(|role| role.name.clone())
                .or(user.role)
                .unwrap_or_else(|| "N/A".bright_black().to_string()),
            if user.is_active.unwrap_or(false) {
                "Active".green().to_string()
            } else {
                "Disabled".red().to_string()
            },
            user.last_login
                .as_deref()
                .map(format_date)
                .unwrap_or_else(|| "Never".bright_black().to_string()),
        ]);
    }

    table.printstd();
    Ok(())
}

pub async fn get(context: &CommandContext, id: &str) -> Result<()> {
    let encoded_id = ApiClient::encode_path_segment(id)?;
    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Fetching user {}...", id),
    );

    let client = ApiClient::new(config);
    let result: Result<User> = client.get(&format!("/api/users/{}", encoded_id)).await;
    spinner.finish_and_clear();
    let user = result?;

    if context.json_output() {
        print_json(&user);
        return Ok(());
    }

    print_section("User Details");
    println!();
    println!("  {:<14} {}", "ID:".bright_black(), user.id.bright_black());
    println!(
        "  {:<14} {}",
        "Username:".bright_black(),
        user.username.bold()
    );
    println!(
        "  {:<14} {}",
        "Email:".bright_black(),
        user.email
            .unwrap_or_else(|| "N/A".bright_black().to_string())
    );
    println!(
        "  {:<14} {}",
        "Name:".bright_black(),
        match (user.first_name, user.last_name) {
            (Some(first), Some(last)) => format!("{} {}", first, last),
            (Some(first), None) => first,
            (None, Some(last)) => last,
            (None, None) => "N/A".bright_black().to_string(),
        }
    );
    println!(
        "  {:<14} {}",
        "Role:".bright_black(),
        user.role_details
            .as_ref()
            .map(|role| role.name.clone())
            .or(user.role)
            .unwrap_or_else(|| "N/A".bright_black().to_string())
    );
    println!(
        "  {:<14} {}",
        "Status:".bright_black(),
        if user.is_active.unwrap_or(false) {
            "Active".green().to_string()
        } else {
            "Disabled".red().to_string()
        }
    );
    println!(
        "  {:<14} {}",
        "2FA:".bright_black(),
        if user.two_factor_enabled.unwrap_or(false) {
            "Enabled".green().to_string()
        } else {
            "Disabled".bright_black().to_string()
        }
    );
    println!(
        "  {:<14} {}",
        "Last Login:".bright_black(),
        user.last_login
            .as_deref()
            .map(format_date)
            .unwrap_or_else(|| "Never".bright_black().to_string())
    );
    println!(
        "  {:<14} {}",
        "Created:".bright_black(),
        user.created_at
            .as_deref()
            .map(format_date)
            .unwrap_or_else(|| "N/A".bright_black().to_string())
    );
    println!();
    Ok(())
}

#[cfg(test)]
#[path = "users.tests.rs"]
mod tests;
