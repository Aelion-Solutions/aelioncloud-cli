use crate::api::ApiClient;
use crate::config::Config;
use crate::error::Result;
use crate::types::Server;
use crate::utils::{format_date, format_status, print_error, print_section, truncate};
use colored::Colorize;
use dialoguer::Confirm;
use indicatif::{ProgressBar, ProgressStyle};
use prettytable::{row, Table};

pub async fn list() -> Result<()> {
    let config = Config::require_auth()?;

    let spinner = ProgressBar::new_spinner();
    spinner.set_style(
        ProgressStyle::default_spinner()
            .template("{spinner:.cyan} {msg}")
            .unwrap(),
    );
    spinner.set_message("Fetching servers...");
    spinner.enable_steady_tick(std::time::Duration::from_millis(100));

    let client = ApiClient::new(config);
    let servers: Vec<Server> = client.get("/api/servers").await?;

    spinner.finish_and_clear();

    if servers.is_empty() {
        print_error("No servers found");
        return Ok(());
    }

    print_section(&format!("Servers ({})", servers.len()));

    let mut table = Table::new();
    table.add_row(row![
        "ID".cyan(),
        "Name".cyan(),
        "Status".cyan(),
        "Node".cyan(),
        "Type".cyan(),
        "Players".cyan(),
        "Created".cyan()
    ]);

    for server in servers {
        table.add_row(row![
            truncate(&server.id, 8).bright_black(),
            server.name,
            format_status(&server.status),
            server
                .node
                .as_ref()
                .map(|n| n.name.as_str())
                .unwrap_or("N/A")
                .bright_black(),
            server
                .server_type
                .unwrap_or_else(|| "N/A".bright_black().to_string()),
            match (server.current_players, server.max_players) {
                (Some(current), Some(max)) => format!("{}/{}", current, max),
                _ => "N/A".bright_black().to_string(),
            },
            format_date(&server.created_at)
        ]);
    }

    table.printstd();
    Ok(())
}

pub async fn get(id: &str) -> Result<()> {
    let config = Config::require_auth()?;

    let spinner = ProgressBar::new_spinner();
    spinner.set_style(
        ProgressStyle::default_spinner()
            .template("{spinner:.cyan} {msg}")
            .unwrap(),
    );
    spinner.set_message(format!("Fetching server {}...", id));
    spinner.enable_steady_tick(std::time::Duration::from_millis(100));

    let client = ApiClient::new(config);
    let server: Server = client.get(&format!("/api/servers/{}", id)).await?;

    spinner.finish_and_clear();

    print_section("Server Details");
    println!();
    println!("  {:<12} {}", "ID:".bright_black(), server.id);
    println!("  {:<12} {}", "Name:".bright_black(), server.name.bold());
    println!(
        "  {:<12} {}",
        "Status:".bright_black(),
        format_status(&server.status)
    );
    println!(
        "  {:<12} {}",
        "Node:".bright_black(),
        server
            .node
            .as_ref()
            .map(|n| n.name.as_str())
            .unwrap_or("N/A")
            .bright_black()
    );
    println!(
        "  {:<12} {}",
        "Type:".bright_black(),
        server
            .server_type
            .unwrap_or_else(|| "N/A".bright_black().to_string())
    );
    println!(
        "  {:<12} {}",
        "Version:".bright_black(),
        server
            .version
            .unwrap_or_else(|| "N/A".bright_black().to_string())
    );
    println!(
        "  {:<12} {}",
        "Players:".bright_black(),
        match (server.current_players, server.max_players) {
            (Some(current), Some(max)) => format!("{}/{}", current, max),
            _ => "N/A".bright_black().to_string(),
        }
    );
    println!(
        "  {:<12} {}",
        "Memory:".bright_black(),
        server
            .memory
            .map(|m| format!("{} MB", m))
            .unwrap_or_else(|| "N/A".bright_black().to_string())
    );
    println!(
        "  {:<12} {}",
        "Port:".bright_black(),
        server
            .port
            .map(|p| p.to_string())
            .unwrap_or_else(|| "N/A".bright_black().to_string())
    );
    println!(
        "  {:<12} {}",
        "Created:".bright_black(),
        format_date(&server.created_at)
    );
    println!();
    Ok(())
}

pub async fn start(id: &str) -> Result<()> {
    let config = Config::require_auth()?;

    let spinner = ProgressBar::new_spinner();
    spinner.set_style(
        ProgressStyle::default_spinner()
            .template("{spinner:.cyan} {msg}")
            .unwrap(),
    );
    spinner.set_message(format!("Starting server {}...", id));
    spinner.enable_steady_tick(std::time::Duration::from_millis(100));

    let client = ApiClient::new(config);
    client
        .post::<serde_json::Value, _>(&format!("/api/servers/{}/start", id), &())
        .await?;

    spinner.finish_with_message(format!(
        "{} Server {} started successfully",
        "✓".green(),
        id
    ));
    Ok(())
}

pub async fn stop(id: &str) -> Result<()> {
    let config = Config::require_auth()?;

    let spinner = ProgressBar::new_spinner();
    spinner.set_style(
        ProgressStyle::default_spinner()
            .template("{spinner:.cyan} {msg}")
            .unwrap(),
    );
    spinner.set_message(format!("Stopping server {}...", id));
    spinner.enable_steady_tick(std::time::Duration::from_millis(100));

    let client = ApiClient::new(config);
    client
        .post::<serde_json::Value, _>(&format!("/api/servers/{}/stop", id), &())
        .await?;

    spinner.finish_with_message(format!(
        "{} Server {} stopped successfully",
        "✓".green(),
        id
    ));
    Ok(())
}

pub async fn restart(id: &str) -> Result<()> {
    let config = Config::require_auth()?;

    let spinner = ProgressBar::new_spinner();
    spinner.set_style(
        ProgressStyle::default_spinner()
            .template("{spinner:.cyan} {msg}")
            .unwrap(),
    );
    spinner.set_message(format!("Restarting server {}...", id));
    spinner.enable_steady_tick(std::time::Duration::from_millis(100));

    let client = ApiClient::new(config);
    client
        .post::<serde_json::Value, _>(&format!("/api/servers/{}/restart", id), &())
        .await?;

    spinner.finish_with_message(format!(
        "{} Server {} restarted successfully",
        "✓".green(),
        id
    ));
    Ok(())
}

pub async fn delete(id: &str, force: bool) -> Result<()> {
    if !force {
        let confirm = Confirm::new()
            .with_prompt(format!("Are you sure you want to delete server {}?", id))
            .default(false)
            .interact()
            .unwrap();

        if !confirm {
            print_error("Deletion cancelled");
            return Ok(());
        }
    }

    let config = Config::require_auth()?;

    let spinner = ProgressBar::new_spinner();
    spinner.set_style(
        ProgressStyle::default_spinner()
            .template("{spinner:.cyan} {msg}")
            .unwrap(),
    );
    spinner.set_message(format!("Deleting server {}...", id));
    spinner.enable_steady_tick(std::time::Duration::from_millis(100));

    let client = ApiClient::new(config);
    client.delete(&format!("/api/servers/{}", id)).await?;

    spinner.finish_with_message(format!(
        "{} Server {} deleted successfully",
        "✓".green(),
        id
    ));
    Ok(())
}
