use crate::api::ApiClient;
use crate::cli::CommandContext;
use crate::error::Result;
use crate::types::Server;
use crate::utils::{
    create_spinner, dry_run_or_not_implemented, format_date, format_status, print_error,
    print_json, print_section, print_success, truncate,
};
use colored::Colorize;
use dialoguer::Confirm;
use prettytable::{row, Table};

pub async fn create(context: &CommandContext, name: &str, image: &str, size: &str) -> Result<()> {
    dry_run_or_not_implemented(
        context,
        "servers create",
        serde_json::json!({
            "name": name,
            "image": image,
            "size": size,
        }),
    )
}

pub async fn list(context: &CommandContext) -> Result<()> {
    let config = context.require_auth()?;

    let spinner = create_spinner(context.spinner_enabled(), "Fetching servers...");

    let client = ApiClient::new(config);
    let servers: Vec<Server> = client.get("/api/servers").await?;

    spinner.finish_and_clear();

    if context.json_output() {
        print_json(&servers);
        return Ok(());
    }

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
                .node_id
                .as_ref()
                .map(|value| truncate(value, 8))
                .unwrap_or_else(|| "N/A".to_string())
                .bright_black(),
            server.type_,
            match (server.current_players, server.max_players) {
                (Some(current), Some(max)) => {
                    format!("{}/{}", current as i64, max as i64)
                }
                _ => "N/A".bright_black().to_string(),
            },
            format_date(&server.created_at)
        ]);
    }

    table.printstd();
    Ok(())
}

pub async fn get(context: &CommandContext, id: &str) -> Result<()> {
    let config = context.require_auth()?;

    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Fetching server {}...", id),
    );

    let client = ApiClient::new(config);
    let server: Server = client.get(&format!("/api/servers/{}", id)).await?;

    spinner.finish_and_clear();

    if context.json_output() {
        print_json(&server);
        return Ok(());
    }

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
        server.node_id.as_deref().unwrap_or("N/A").bright_black()
    );
    println!("  {:<12} {}", "Type:".bright_black(), server.type_);
    println!(
        "  {:<12} {}",
        "Managed:".bright_black(),
        server
            .management_type
            .unwrap_or_else(|| "N/A".bright_black().to_string())
    );
    println!(
        "  {:<12} {}",
        "Players:".bright_black(),
        match (server.current_players, server.max_players) {
            (Some(current), Some(max)) => format!("{}/{}", current as i64, max as i64),
            _ => "N/A".bright_black().to_string(),
        }
    );
    println!(
        "  {:<12} {}",
        "Memory:".bright_black(),
        server
            .memory
            .map(|m| format!("{} MB", m as i64))
            .unwrap_or_else(|| "N/A".bright_black().to_string())
    );
    println!(
        "  {:<12} {}",
        "Port:".bright_black(),
        server
            .port
            .map(|p: f64| (p as i64).to_string())
            .unwrap_or_else(|| "N/A".bright_black().to_string())
    );
    println!(
        "  {:<12} {}",
        "Group:".bright_black(),
        server
            .group
            .as_ref()
            .map(|group| group.name.clone())
            .or(server.group_id)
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

pub async fn start(context: &CommandContext, id: &str) -> Result<()> {
    let config = context.require_auth()?;

    if context.dry_run() {
        print_json(&serde_json::json!({
            "dryRun": true,
            "command": "servers.start",
            "id": id,
        }));
        return Ok(());
    }

    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Starting server {}...", id),
    );

    let client = ApiClient::new(config);
    client
        .post::<serde_json::Value, _>(&format!("/api/servers/{}/start", id), &())
        .await?;

    spinner.finish_and_clear();
    if context.json_output() {
        print_json(&serde_json::json!({ "status": "ok", "action": "start", "id": id }));
    } else {
        print_success(&format!("Server {} started successfully", id));
    }
    Ok(())
}

pub async fn stop(context: &CommandContext, id: &str) -> Result<()> {
    let config = context.require_auth()?;

    if context.dry_run() {
        print_json(&serde_json::json!({
            "dryRun": true,
            "command": "servers.stop",
            "id": id,
        }));
        return Ok(());
    }

    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Stopping server {}...", id),
    );

    let client = ApiClient::new(config);
    client
        .post::<serde_json::Value, _>(&format!("/api/servers/{}/stop", id), &())
        .await?;

    spinner.finish_and_clear();
    if context.json_output() {
        print_json(&serde_json::json!({ "status": "ok", "action": "stop", "id": id }));
    } else {
        print_success(&format!("Server {} stopped successfully", id));
    }
    Ok(())
}

pub async fn restart(context: &CommandContext, id: &str) -> Result<()> {
    let config = context.require_auth()?;

    if context.dry_run() {
        print_json(&serde_json::json!({
            "dryRun": true,
            "command": "servers.restart",
            "id": id,
        }));
        return Ok(());
    }

    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Restarting server {}...", id),
    );

    let client = ApiClient::new(config);
    client
        .post::<serde_json::Value, _>(&format!("/api/servers/{}/restart", id), &())
        .await?;

    spinner.finish_and_clear();
    if context.json_output() {
        print_json(&serde_json::json!({ "status": "ok", "action": "restart", "id": id }));
    } else {
        print_success(&format!("Server {} restarted successfully", id));
    }
    Ok(())
}

pub async fn delete(context: &CommandContext, id: &str, force: bool) -> Result<()> {
    if context.dry_run() {
        print_json(&serde_json::json!({
            "dryRun": true,
            "command": "servers.delete",
            "id": id,
            "force": force || context.skip_confirmations(),
        }));
        return Ok(());
    }

    if !force && !context.skip_confirmations() {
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

    let config = context.require_auth()?;

    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Deleting server {}...", id),
    );

    let client = ApiClient::new(config);
    let path = if force || context.skip_confirmations() {
        format!("/api/servers/{}?force=true", id)
    } else {
        format!("/api/servers/{}", id)
    };
    client.delete(&path).await?;

    spinner.finish_and_clear();
    if context.json_output() {
        print_json(&serde_json::json!({ "status": "ok", "action": "delete", "id": id }));
    } else {
        print_success(&format!("Server {} deleted successfully", id));
    }
    Ok(())
}

#[cfg(test)]
#[path = "servers.tests.rs"]
mod tests;
