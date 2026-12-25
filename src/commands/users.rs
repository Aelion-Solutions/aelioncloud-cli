use crate::api::ApiClient;
use crate::cli::{CommandContext, PaginationArgs};
use crate::error::Result;
use crate::types::User;
use crate::utils::{
    append_pagination_params, create_spinner, create_table, format_date, print_info, print_json,
    print_pagination_footer, print_section,
};
use colored::Colorize;
use prettytable::row;

#[cfg(test)]
pub async fn list(context: &CommandContext) -> Result<()> {
    list_paginated(context, &PaginationArgs::default()).await
}

pub async fn list_paginated(context: &CommandContext, pagination: &PaginationArgs) -> Result<()> {
    let mut params = Vec::new();
    append_pagination_params(&mut params, pagination)?;
    let endpoint = if params.is_empty() {
        "/api/users".to_string()
    } else {
        ApiClient::build_query_path("/api/users", &params)?
    };

    let config = context.require_auth()?;
    let spinner = create_spinner(context.spinner_enabled(), "Fetching users...");

    let client = ApiClient::new(config);
    let result = client.get_paginated::<Vec<User>>(&endpoint).await;
    spinner.finish_and_clear();
    let paginated = result?;
    let users = paginated.data;
    let page_meta = paginated.pagination;

    if context.json_output() {
        print_json(&users);
        return Ok(());
    }

    if users.is_empty() {
        print_info("No users found");
        print_pagination_footer(0, page_meta.as_ref());
        return Ok(());
    }

    let count = users.len();
    print_section(&format!("Users ({})", count));

    let mut table = create_table();
    table.set_titles(row![
        "ID".cyan(),
        "Username".cyan(),
        "Email".cyan(),
        "Role".cyan(),
        "Status".cyan(),
        "Last Login".cyan(),
    ]);

    for user in users {
        table.add_row(row![
            user.id.bright_black(),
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
    print_pagination_footer(count, page_meta.as_ref());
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
