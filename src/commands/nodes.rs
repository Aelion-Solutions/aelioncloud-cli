use crate::api::ApiClient;
use crate::config::Config;
use crate::error::Result;
use crate::types::{Node, NodeHealth};
use crate::utils::{
    format_bytes, format_date, format_status, print_error, print_section, truncate,
};
use colored::Colorize;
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
    spinner.set_message("Fetching nodes...");
    spinner.enable_steady_tick(std::time::Duration::from_millis(100));

    let client = ApiClient::new(config);
    let nodes: Vec<Node> = client.get("/api/nodes").await?;

    spinner.finish_and_clear();

    if nodes.is_empty() {
        print_error("No nodes found");
        return Ok(());
    }

    print_section(&format!("Nodes ({})", nodes.len()));

    let mut table = Table::new();
    table.add_row(row![
        "ID".cyan(),
        "Name".cyan(),
        "Status".cyan(),
        "Location".cyan(),
        "Servers".cyan(),
        "Memory".cyan(),
        "Last Seen".cyan()
    ]);

    for node in nodes {
        table.add_row(row![
            truncate(&node.id, 8).bright_black(),
            node.name,
            format_status(&node.status),
            node.location
                .unwrap_or_else(|| "N/A".bright_black().to_string()),
            node.server_count
                .map(|c| c.to_string())
                .unwrap_or_else(|| "N/A".bright_black().to_string()),
            node.total_memory
                .map(|m| format_bytes(m * 1024 * 1024))
                .unwrap_or_else(|| "N/A".bright_black().to_string()),
            node.last_heartbeat
                .as_ref()
                .map(|d| format_date(d))
                .unwrap_or_else(|| "Never".bright_black().to_string())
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
    spinner.set_message(format!("Fetching node {}...", id));
    spinner.enable_steady_tick(std::time::Duration::from_millis(100));

    let client = ApiClient::new(config);
    let node: Node = client.get(&format!("/api/nodes/{}", id)).await?;

    spinner.finish_and_clear();

    print_section("Node Details");
    println!();
    println!("  {:<14} {}", "ID:".bright_black(), node.id);
    println!("  {:<14} {}", "Name:".bright_black(), node.name.bold());
    println!(
        "  {:<14} {}",
        "Status:".bright_black(),
        format_status(&node.status)
    );
    println!(
        "  {:<14} {}",
        "Location:".bright_black(),
        node.location
            .unwrap_or_else(|| "N/A".bright_black().to_string())
    );
    println!(
        "  {:<14} {}",
        "Host:".bright_black(),
        node.host
            .unwrap_or_else(|| "N/A".bright_black().to_string())
    );
    println!(
        "  {:<14} {}",
        "Port:".bright_black(),
        node.port
            .map(|p| p.to_string())
            .unwrap_or_else(|| "N/A".bright_black().to_string())
    );
    println!(
        "  {:<14} {}",
        "Servers:".bright_black(),
        node.server_count.unwrap_or(0)
    );
    println!(
        "  {:<14} {}",
        "Memory:".bright_black(),
        node.total_memory
            .map(|m| format_bytes(m * 1024 * 1024))
            .unwrap_or_else(|| "N/A".bright_black().to_string())
    );
    println!(
        "  {:<14} {}",
        "CPU Cores:".bright_black(),
        node.cpu_cores
            .map(|c| c.to_string())
            .unwrap_or_else(|| "N/A".bright_black().to_string())
    );
    println!(
        "  {:<14} {}",
        "Last Seen:".bright_black(),
        node.last_heartbeat
            .as_ref()
            .map(|d| format_date(d))
            .unwrap_or_else(|| "Never".bright_black().to_string())
    );
    println!(
        "  {:<14} {}",
        "Created:".bright_black(),
        format_date(&node.created_at)
    );
    println!();
    Ok(())
}

pub async fn health(id: &str) -> Result<()> {
    let config = Config::require_auth()?;

    let spinner = ProgressBar::new_spinner();
    spinner.set_style(
        ProgressStyle::default_spinner()
            .template("{spinner:.cyan} {msg}")
            .unwrap(),
    );
    spinner.set_message(format!("Fetching health for node {}...", id));
    spinner.enable_steady_tick(std::time::Duration::from_millis(100));

    let client = ApiClient::new(config);
    let health: NodeHealth = client.get(&format!("/api/nodes/{}/health", id)).await?;

    spinner.finish_and_clear();

    print_section("Node Health");
    println!();
    println!(
        "  {:<14} {}",
        "Status:".bright_black(),
        format_status(&health.status)
    );
    println!(
        "  {:<14} {}",
        "CPU Usage:".bright_black(),
        health
            .cpu_usage
            .map(|u| format!("{:.1}%", u))
            .unwrap_or_else(|| "N/A".bright_black().to_string())
    );
    println!(
        "  {:<14} {}",
        "Memory Usage:".bright_black(),
        health
            .memory_usage
            .map(|u| format!("{:.1}%", u))
            .unwrap_or_else(|| "N/A".bright_black().to_string())
    );
    println!(
        "  {:<14} {}",
        "Disk Usage:".bright_black(),
        health
            .disk_usage
            .map(|u| format!("{:.1}%", u))
            .unwrap_or_else(|| "N/A".bright_black().to_string())
    );
    println!(
        "  {:<14} {}",
        "Uptime:".bright_black(),
        health
            .uptime
            .map(|u| format!("{}h", u / 3600))
            .unwrap_or_else(|| "N/A".bright_black().to_string())
    );
    println!();
    Ok(())
}
