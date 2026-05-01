use crate::api::ApiClient;
use crate::cli::CommandContext;
use crate::error::Result;
use crate::types::Node;
use crate::utils::{
    create_spinner, format_bytes, format_date, format_status, print_error, print_json,
    print_section, truncate,
};
use colored::Colorize;
use prettytable::{row, Table};

pub async fn list(context: &CommandContext) -> Result<()> {
    let config = context.require_auth()?;

    let spinner = create_spinner(context.spinner_enabled(), "Fetching nodes...");

    let client = ApiClient::new(config);
    let nodes: Vec<Node> = client.get("/api/nodes").await?;

    spinner.finish_and_clear();

    if context.json_output() {
        print_json(&nodes);
        return Ok(());
    }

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
        "Host".cyan(),
        "Memory".cyan(),
        "Last Seen".cyan()
    ]);

    for node in nodes {
        table.add_row(row![
            truncate(&node.id, 8).bright_black(),
            node.name,
            format_status(&node.status),
            node.hostname
                .unwrap_or_else(|| "N/A".bright_black().to_string()),
            node.resources
                .as_ref()
                .and_then(|resources| resources.memory)
                .map(|memory| format_bytes((memory * 1024.0 * 1024.0) as i64))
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

pub async fn get(context: &CommandContext, id: &str) -> Result<()> {
    let config = context.require_auth()?;

    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Fetching node {}...", id),
    );

    let client = ApiClient::new(config);
    let node: Node = client.get(&format!("/api/nodes/{}", id)).await?;

    spinner.finish_and_clear();

    if context.json_output() {
        print_json(&node);
        return Ok(());
    }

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
        node.hostname
            .unwrap_or_else(|| "N/A".bright_black().to_string())
    );
    println!(
        "  {:<14} {}",
        "Port:".bright_black(),
        node.port
            .map(|p: f64| (p as i64).to_string())
            .unwrap_or_else(|| "N/A".bright_black().to_string())
    );
    println!(
        "  {:<14} {}",
        "Connected:".bright_black(),
        node.is_connected
            .map(|connected| if connected { "Yes" } else { "No" }.to_string())
            .unwrap_or_else(|| "Unknown".to_string())
    );
    println!(
        "  {:<14} {}",
        "Memory:".bright_black(),
        node.resources
            .as_ref()
            .and_then(|resources| resources.memory)
            .map(|memory| format_bytes((memory * 1024.0 * 1024.0) as i64))
            .unwrap_or_else(|| "N/A".bright_black().to_string())
    );
    println!(
        "  {:<14} {}",
        "CPU Cores:".bright_black(),
        node.resources
            .as_ref()
            .and_then(|resources| resources.cpu_cores)
            .map(|cores: f64| (cores as i64).to_string())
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

pub async fn health(context: &CommandContext, id: &str) -> Result<()> {
    let config = context.require_auth()?;

    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Fetching health for node {}...", id),
    );

    let client = ApiClient::new(config);
    let node: Node = client.get(&format!("/api/nodes/{}", id)).await?;

    spinner.finish_and_clear();

    if context.json_output() {
        print_json(&node);
        return Ok(());
    }

    print_section("Node Health");
    println!();
    println!(
        "  {:<14} {}",
        "Status:".bright_black(),
        format_status(&node.status)
    );
    println!(
        "  {:<14} {}",
        "Connected:".bright_black(),
        node.is_connected
            .map(|connected| if connected { "Yes" } else { "No" })
            .unwrap_or("Unknown")
    );
    println!(
        "  {:<14} {}",
        "Draining:".bright_black(),
        if node.status.eq_ignore_ascii_case("maintenance") { "Yes" } else { "No" }
    );
    println!(
        "  {:<14} {}",
        "Heartbeat:".bright_black(),
        node.last_heartbeat
            .as_deref()
            .map(format_date)
            .unwrap_or_else(|| "Never".bright_black().to_string())
    );
    println!(
        "  {:<14} {}",
        "Host:".bright_black(),
        node.hostname
            .unwrap_or_else(|| "N/A".bright_black().to_string())
    );
    println!(
        "  {:<14} {}",
        "Memory:".bright_black(),
        node.resources
            .as_ref()
            .and_then(|resources| resources.memory)
            .map(|memory| format_bytes((memory * 1024.0 * 1024.0) as i64))
            .unwrap_or_else(|| "N/A".bright_black().to_string())
    );
    println!();
    Ok(())
}

#[cfg(test)]
#[path = "nodes.tests.rs"]
mod tests;
