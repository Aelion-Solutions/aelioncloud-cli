use crate::api::ApiClient;
use crate::cli::{CommandContext, ServerCreateArgs, ServerListArgs};
use crate::error::{CliError, Result};
use crate::types::{
    AttachProxyChildRequest, ConsoleCommandRequest, ConsoleCommandResult, CreateServerRequest,
    ProxyChildrenResponse, ProxySyncResult, RestConsoleCommandRequest, RestConsoleCommandResponse,
    Server,
};
use crate::utils::{
    create_spinner, format_date, format_status, print_error, print_info, print_json, print_section,
    print_success, truncate,
};
use colored::Colorize;
use dialoguer::Confirm;
use prettytable::{row, Table};

pub async fn create(context: &CommandContext, args: &ServerCreateArgs) -> Result<()> {
    let request = CreateServerRequest {
        name: args.name.clone(),
        node_id: args.node.clone(),
        software: args.software.clone(),
        version: args.version.clone(),
        port: args.port,
        memory: args.memory,
        disk: args.disk,
        cores: args.cores,
        max_players: args.max_players,
        template_id: args.template.clone(),
        proxy_mode: args.proxy_mode.then_some(true),
        java_path: args.java_path.clone(),
        jvm_args: args.jvm_args.clone(),
        server_args: args.server_args.clone(),
        auto_start: args.auto_start.then_some(true),
        auto_start_on_boot: args.auto_start_on_boot.then_some(true),
        restart_on_crash: args.restart_on_crash.then_some(true),
    };

    if context.dry_run() {
        print_json(&serde_json::json!({
            "dryRun": true,
            "command": "servers.create",
            "payload": request,
        }));
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Creating server '{}'...", args.name),
    );

    let client = ApiClient::new(config);
    let created: Server = client.post("/api/servers", &request).await?;

    spinner.finish_and_clear();

    if context.json_output() {
        print_json(&created);
        return Ok(());
    }

    print_success(&format!(
        "Server '{}' created (ID: {}, Node: {}, Port: {})",
        created.name,
        created.id,
        created.node_id.as_deref().unwrap_or("N/A"),
        created
            .port
            .map(|p| (p as i64).to_string())
            .unwrap_or_else(|| "N/A".to_string())
    ));
    Ok(())
}

#[cfg(test)]
pub async fn list(context: &CommandContext) -> Result<()> {
    list_filtered(context, &ServerListArgs::default()).await
}

pub async fn list_filtered(context: &CommandContext, filters: &ServerListArgs) -> Result<()> {
    let config = context.require_auth()?;

    let spinner = create_spinner(context.spinner_enabled(), "Fetching servers...");

    let mut params = Vec::new();
    if let Some(node) = &filters.node {
        params.push(("nodeId", node.clone()));
    }
    if let Some(group) = &filters.group {
        params.push(("groupId", group.clone()));
    }
    if let Some(server_type) = &filters.server_type {
        params.push(("type", server_type.clone()));
    }
    if let Some(status) = &filters.status {
        params.push(("status", status.clone()));
    }

    let endpoint = if params.is_empty() {
        "/api/servers".to_string()
    } else {
        ApiClient::build_query_path("/api/servers", &params)?
    };

    let client = ApiClient::new(config);
    let servers: Vec<Server> = client.get(&endpoint).await?;

    spinner.finish_and_clear();

    if context.json_output() {
        print_json(&servers);
        return Ok(());
    }

    if servers.is_empty() {
        print_info("No servers found");
        return Ok(());
    }

    print_section(&format!("Servers ({})", servers.len()));

    let mut table = Table::new();
    table.add_row(row![
        "ID".cyan(),
        "Name".cyan(),
        "Status".cyan(),
        "Node".cyan(),
        "Software".cyan(),
        "Port".cyan(),
        "Players".cyan(),
        "Created".cyan()
    ]);

    for server in servers {
        let software_label = match (&server.software, &server.version) {
            (Some(sw), Some(ver)) if !ver.is_empty() => format!("{} {}", sw, ver),
            (Some(sw), _) => sw.clone(),
            _ => server.type_.clone(),
        };
        table.add_row(row![
            truncate(&server.id, 10).bright_black(),
            server.name,
            format_status(server.effective_status()),
            server
                .node_id
                .as_ref()
                .map(|value| truncate(value, 10))
                .unwrap_or_else(|| "N/A".to_string())
                .bright_black(),
            software_label,
            server
                .port
                .map(|p| (p as i64).to_string())
                .unwrap_or_else(|| "N/A".bright_black().to_string()),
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
    println!("  {:<14} {}", "ID:".bright_black(), server.id);
    println!("  {:<14} {}", "Name:".bright_black(), server.name.bold());
    println!(
        "  {:<14} {}",
        "Status:".bright_black(),
        format_status(server.effective_status())
    );
    println!(
        "  {:<14} {}",
        "Node:".bright_black(),
        server.node_id.as_deref().unwrap_or("N/A").bright_black()
    );
    println!("  {:<14} {}", "Type:".bright_black(), server.type_);
    if let Some(software) = &server.software {
        println!(
            "  {:<14} {} {}",
            "Software:".bright_black(),
            software,
            server.version.as_deref().unwrap_or("")
        );
    }
    println!(
        "  {:<14} {}",
        "Managed:".bright_black(),
        server
            .management_type
            .unwrap_or_else(|| "N/A".bright_black().to_string())
    );
    println!(
        "  {:<14} {}",
        "Players:".bright_black(),
        match (server.current_players, server.max_players) {
            (Some(current), Some(max)) => format!("{}/{}", current as i64, max as i64),
            _ => "N/A".bright_black().to_string(),
        }
    );
    println!(
        "  {:<14} {}",
        "Memory:".bright_black(),
        server
            .memory
            .map(|m| format!("{} MB", m as i64))
            .unwrap_or_else(|| "N/A".bright_black().to_string())
    );
    println!(
        "  {:<14} {}",
        "Port:".bright_black(),
        server
            .port
            .map(|p: f64| (p as i64).to_string())
            .unwrap_or_else(|| "N/A".bright_black().to_string())
    );
    println!(
        "  {:<14} {}",
        "Group:".bright_black(),
        server
            .group
            .as_ref()
            .map(|group| group.name.clone())
            .or(server.group_id)
            .unwrap_or_else(|| "N/A".bright_black().to_string())
    );
    println!(
        "  {:<14} {}",
        "Created:".bright_black(),
        format_date(&server.created_at)
    );
    println!();
    Ok(())
}

async fn lifecycle_action(
    context: &CommandContext,
    id: &str,
    action: &str,
    verb: &str,
) -> Result<()> {
    if context.dry_run() {
        print_json(&serde_json::json!({
            "dryRun": true,
            "command": format!("servers.{}", action),
            "id": id,
        }));
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("{} server {}...", verb, id),
    );

    let client = ApiClient::new(config);
    client
        .post::<serde_json::Value, _>(
            &format!("/api/servers/{}/{}", id, action),
            &serde_json::json!({}),
        )
        .await?;

    spinner.finish_and_clear();
    if context.json_output() {
        print_json(&serde_json::json!({ "status": "ok", "action": action, "id": id }));
    } else {
        print_success(&format!("Server {} {} command accepted", id, action));
    }
    Ok(())
}

pub async fn start(context: &CommandContext, id: &str) -> Result<()> {
    lifecycle_action(context, id, "start", "Starting").await
}

pub async fn stop(context: &CommandContext, id: &str) -> Result<()> {
    lifecycle_action(context, id, "stop", "Stopping").await
}

pub async fn restart(context: &CommandContext, id: &str) -> Result<()> {
    lifecycle_action(context, id, "restart", "Restarting").await
}

pub async fn kill(context: &CommandContext, id: &str) -> Result<()> {
    lifecycle_action(context, id, "kill", "Killing").await
}

pub async fn command(context: &CommandContext, id: &str, command_tokens: &[String]) -> Result<()> {
    let command_text = command_tokens.join(" ").trim().to_string();
    if command_text.is_empty() {
        return Err(CliError::Config("Command cannot be empty".to_string()));
    }

    if context.dry_run() {
        print_json(&serde_json::json!({
            "dryRun": true,
            "command": "servers.command",
            "serverId": id,
            "consoleCommand": command_text,
        }));
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Sending command to server {}...", id),
    );

    let client = ApiClient::new(config.clone());
    if config.is_api_key_auth() {
        let encoded_id = ApiClient::encode_path_segments(id);
        let request = RestConsoleCommandRequest {
            command: command_text.clone(),
        };
        let result: RestConsoleCommandResponse = client
            .post(&format!("/api/servers/{}/command", encoded_id), &request)
            .await?;
        spinner.finish_and_clear();
        if !result.success {
            return Err(CliError::Api(
                result
                    .error
                    .unwrap_or_else(|| "Console command failed".to_string()),
            ));
        }
    } else {
        let request = ConsoleCommandRequest {
            server_id: id.to_string(),
            command: command_text.clone(),
        };
        let result: ConsoleCommandResult = client
            .post_connect_json(
                "/rpc/aelion.cloud.v2.PanelService/SendConsoleCommand",
                &request,
            )
            .await?;
        spinner.finish_and_clear();
        if !result.success {
            return Err(CliError::Api(
                result
                    .error
                    .unwrap_or_else(|| "Console command failed".to_string()),
            ));
        }
    }

    if context.json_output() {
        print_json(&serde_json::json!({
            "status": "ok",
            "serverId": id,
            "command": command_text,
            "success": true,
        }));
    } else {
        print_success(&format!("Command sent to server {}: {}", id, command_text));
    }
    Ok(())
}

pub async fn proxy_children_list(context: &CommandContext, proxy_id: &str) -> Result<()> {
    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Fetching proxy children for {}...", proxy_id),
    );

    let client = ApiClient::new(config);
    let response: ProxyChildrenResponse = client
        .get(&format!("/api/servers/{}/proxy-children", proxy_id))
        .await?;

    spinner.finish_and_clear();

    if context.json_output() {
        print_json(&response);
        return Ok(());
    }

    if response.children.is_empty() {
        print_info("No backend servers attached to this proxy");
        return Ok(());
    }

    print_section(&format!(
        "Proxy Children for {} ({})",
        proxy_id,
        response.children.len()
    ));

    let mut table = Table::new();
    table.add_row(row![
        "Child ID".cyan(),
        "Name".cyan(),
        "Registry Name".cyan(),
        "Role".cyan(),
        "Address".cyan(),
        "Status".cyan(),
    ]);

    for child in response.children {
        table.add_row(row![
            truncate(&child.child_id, 10).bright_black(),
            child.child_name,
            child.registry_name,
            child.role,
            child.address,
            format_status(&child.child_status),
        ]);
    }

    table.printstd();
    Ok(())
}

pub async fn proxy_children_attach(
    context: &CommandContext,
    proxy_id: &str,
    child_id: &str,
    role: Option<String>,
    config_name: Option<String>,
) -> Result<()> {
    if let Some(r) = &role {
        if !matches!(r.as_str(), "backend" | "lobby" | "try") {
            return Err(CliError::Config(
                "Invalid role. Allowed values: backend, lobby, try".to_string(),
            ));
        }
    }

    let request = AttachProxyChildRequest {
        child_id: child_id.to_string(),
        role,
        config_name,
    };

    if context.dry_run() {
        print_json(&serde_json::json!({
            "dryRun": true,
            "command": "servers.proxy-children.attach",
            "proxyId": proxy_id,
            "payload": request,
        }));
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Attaching {} to proxy {}...", child_id, proxy_id),
    );

    let client = ApiClient::new(config);
    let result: ProxySyncResult = client
        .post(
            &format!("/api/servers/{}/proxy-children", proxy_id),
            &request,
        )
        .await?;

    spinner.finish_and_clear();

    if context.json_output() {
        print_json(&result);
    } else {
        print_success(&format!(
            "Attached {} to proxy {} (active backends: {}, aero applied: {})",
            child_id, proxy_id, result.active_count, result.aero_applied
        ));
    }
    Ok(())
}

pub async fn proxy_children_detach(
    context: &CommandContext,
    proxy_id: &str,
    child_id: &str,
    force: bool,
) -> Result<()> {
    if context.dry_run() {
        print_json(&serde_json::json!({
            "dryRun": true,
            "command": "servers.proxy-children.detach",
            "proxyId": proxy_id,
            "childId": child_id,
        }));
        return Ok(());
    }

    if !force && !context.skip_confirmations() {
        let confirmed = Confirm::new()
            .with_prompt(format!(
                "Detach backend {} from proxy {}?",
                child_id, proxy_id
            ))
            .default(false)
            .interact()
            .unwrap_or(false);
        if !confirmed {
            return Ok(());
        }
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Detaching {} from proxy {}...", child_id, proxy_id),
    );

    let client = ApiClient::new(config);
    let result: ProxySyncResult = client
        .delete_json(&format!(
            "/api/servers/{}/proxy-children/{}",
            proxy_id, child_id
        ))
        .await?;

    spinner.finish_and_clear();

    if context.json_output() {
        print_json(&result);
    } else {
        print_success(&format!(
            "Detached {} from proxy {} (remaining backends: {})",
            child_id, proxy_id, result.count
        ));
    }
    Ok(())
}

pub async fn proxy_children_resync(context: &CommandContext, proxy_id: &str) -> Result<()> {
    if context.dry_run() {
        print_json(&serde_json::json!({
            "dryRun": true,
            "command": "servers.proxy-children.resync",
            "proxyId": proxy_id,
        }));
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Resyncing backends for proxy {}...", proxy_id),
    );

    let client = ApiClient::new(config);
    let result: ProxySyncResult = client
        .post(
            &format!("/api/servers/{}/proxy-resync", proxy_id),
            &serde_json::json!({}),
        )
        .await?;

    spinner.finish_and_clear();

    if context.json_output() {
        print_json(&result);
    } else {
        print_success(&format!(
            "Resynced proxy {} (active backends: {}, aero applied: {})",
            proxy_id, result.active_count, result.aero_applied
        ));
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
