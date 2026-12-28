use crate::api::ApiClient;
use crate::cli::{
    CommandContext, ServerBroadcastArgs, ServerCreateArgs, ServerListArgs, ServerPowerDrainArgs,
    ServerUpdateArgs,
};
use crate::error::{CliError, Result};
use crate::types::{
    AttachProxyChildRequest, ConsoleCommandRequest, ConsoleCommandResult, CreateServerRequest,
    ProxyChildrenResponse, ProxySyncResult, RestConsoleCommandRequest, RestConsoleCommandResponse,
    Server, ServerBroadcastRequest, ServerLifecycleRequest, UpdateServerRequest,
};
use crate::utils::{
    append_pagination_params, confirm_destructive, create_spinner, create_table, format_date,
    format_status, print_dry_run, print_error, print_info, print_json, print_pagination_footer,
    print_section, print_success,
};
use colored::Colorize;
use prettytable::row;
use std::collections::BTreeMap;

pub async fn create(context: &CommandContext, args: &ServerCreateArgs) -> Result<()> {
    if args.name.trim().is_empty() {
        return Err(CliError::Config("Server name cannot be empty".to_string()));
    }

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
        print_dry_run(
            context,
            &format!("Would create server '{}'", args.name),
            &serde_json::json!({
                "dryRun": true,
                "command": "servers.create",
                "payload": request,
            }),
        );
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Creating server '{}'...", args.name),
    );

    let client = ApiClient::new(config);
    let result = client.post::<Server, _>("/api/servers", &request).await;
    spinner.finish_and_clear();
    let created = result?;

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

pub(crate) fn parse_env_pairs(entries: &[String]) -> Result<BTreeMap<String, String>> {
    let mut env = BTreeMap::new();
    for entry in entries {
        let Some((raw_key, value)) = entry.split_once('=') else {
            return Err(CliError::Config(format!(
                "Invalid --env entry '{}': expected KEY=VALUE",
                entry
            )));
        };
        let key = raw_key.trim();
        if key.is_empty() {
            return Err(CliError::Config(
                "Invalid --env entry: key cannot be empty".to_string(),
            ));
        }
        if key.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err(CliError::Config(format!(
                "Invalid --env key '{}': must not contain whitespace or control characters",
                key
            )));
        }
        if value.contains('\0') {
            return Err(CliError::Config(format!(
                "Invalid --env value for '{}': must not contain NUL bytes",
                key
            )));
        }
        env.insert(key.to_string(), value.to_string());
    }
    Ok(env)
}

pub(crate) fn build_update_request(args: &ServerUpdateArgs) -> Result<UpdateServerRequest> {
    let name = match &args.name {
        Some(raw) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Err(CliError::Config("Server name cannot be empty".to_string()));
            }
            Some(trimmed.to_string())
        }
        None => None,
    };

    if let Some(memory) = args.memory {
        if memory < 512 {
            return Err(CliError::Config(
                "Memory must be at least 512 MB".to_string(),
            ));
        }
    }

    if let Some(disk) = args.disk {
        if disk <= 0 {
            return Err(CliError::Config(
                "Disk must be greater than 0 MB".to_string(),
            ));
        }
    }

    if let Some(cores) = args.cores {
        if !cores.is_finite() || cores <= 0.0 {
            return Err(CliError::Config(
                "CPU cores must be greater than 0".to_string(),
            ));
        }
    }

    if let Some(max_players) = args.max_players {
        if max_players < 1 {
            return Err(CliError::Config(
                "Max players must be at least 1".to_string(),
            ));
        }
    }

    if let Some(max_restarts) = args.max_restarts {
        if max_restarts < 0 {
            return Err(CliError::Config(
                "Max restarts cannot be negative".to_string(),
            ));
        }
    }

    let environment = if args.env.is_empty() {
        None
    } else {
        Some(parse_env_pairs(&args.env)?)
    };

    let request = UpdateServerRequest {
        name,
        proxy_mode: args.proxy_mode,
        memory: args.memory,
        disk: args.disk,
        cores: args.cores,
        max_players: args.max_players,
        auto_start: args.auto_start,
        auto_start_on_boot: args.auto_start_on_boot,
        restart_on_crash: args.restart_on_crash,
        max_restarts: args.max_restarts,
        jvm_args: (!args.jvm_args.is_empty()).then(|| args.jvm_args.clone()),
        server_args: (!args.server_args.is_empty()).then(|| args.server_args.clone()),
        environment,
    };

    if request.is_empty() {
        return Err(CliError::Config(
            "Provide at least one field to update".to_string(),
        ));
    }

    Ok(request)
}

pub(crate) fn build_update_restart_payload(
    args: &ServerUpdateArgs,
) -> Result<Option<serde_json::Value>> {
    if !args.restart {
        if args.drain || args.transfer_group.is_some() || args.message.is_some() {
            return Err(CliError::Config(
                "--drain, --transfer-group, and --message require --restart".to_string(),
            ));
        }
        return Ok(None);
    }

    let drain_args = ServerPowerDrainArgs {
        id: args.id.clone(),
        drain: args.drain,
        countdown: args.countdown,
        transfer_group: args.transfer_group.clone(),
        message: args.message.clone(),
    };
    build_drain_payload(&drain_args).map(Some)
}

pub(crate) fn format_cores(cores: f64) -> String {
    if (cores.fract()).abs() < f64::EPSILON {
        format!("{}", cores as i64)
    } else {
        format!("{:.2}", cores)
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_string()
    }
}

pub(crate) fn format_server_update_summary(
    server: &Server,
    restarted: bool,
    graceful_drain: bool,
) -> String {
    let mut details = vec![format!("ID: {}", server.id)];
    if let Some(memory) = server.memory {
        details.push(format!("Memory: {} MB", memory as i64));
    }
    if let Some(cores) = server.cores {
        details.push(format!("Cores: {}", format_cores(cores)));
    }
    if let Some(disk) = server.disk {
        details.push(format!("Disk: {} MB", disk as i64));
    }

    let action = if restarted && graceful_drain {
        "updated and graceful drain + restart command accepted"
    } else if restarted {
        "updated and restart command accepted"
    } else {
        "updated"
    };

    format!(
        "Server '{}' {} ({})",
        server.name,
        action,
        details.join(", ")
    )
}

pub async fn update(context: &CommandContext, args: &ServerUpdateArgs) -> Result<()> {
    let encoded_id = ApiClient::encode_path_segment(&args.id)?;
    let request = build_update_request(args)?;
    let restart_payload = build_update_restart_payload(args)?;

    if context.dry_run() {
        let summary = match (&restart_payload, args.drain) {
            (Some(_), true) => {
                format!(
                    "Would update server {} and gracefully drain + restart",
                    args.id
                )
            }
            (Some(_), false) => format!("Would update server {} and restart", args.id),
            (None, _) => format!("Would update server {}", args.id),
        };
        let mut dry_payload = serde_json::json!({
            "dryRun": true,
            "command": "servers.update",
            "id": args.id,
            "payload": request,
        });
        if let Some(ref restart_body) = restart_payload {
            dry_payload["restart"] = serde_json::json!(true);
            dry_payload["gracefulDrain"] = serde_json::json!(args.drain);
            dry_payload["restartPayload"] = restart_body.clone();
        }
        print_dry_run(context, &summary, &dry_payload);
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Updating server {}...", args.id),
    );

    let client = ApiClient::new(config);
    let result = client
        .put::<Server, _>(&format!("/api/servers/{}", encoded_id), &request)
        .await;
    spinner.finish_and_clear();
    let updated = result?;

    if let Some(restart_body) = restart_payload {
        let restart_spinner_msg = if args.drain {
            format!("Gracefully draining and restarting server {}...", args.id)
        } else {
            format!("Restarting server {}...", args.id)
        };
        let restart_spinner = create_spinner(context.spinner_enabled(), restart_spinner_msg);
        let restart_result = client
            .post::<serde_json::Value, _>(
                &format!("/api/servers/{}/restart", encoded_id),
                &restart_body,
            )
            .await;
        restart_spinner.finish_and_clear();
        let restart_response = restart_result?;

        if context.json_output() {
            print_json(&serde_json::json!({
                "server": updated,
                "restarted": true,
                "gracefulDrain": args.drain,
                "restartResponse": restart_response,
            }));
        } else {
            print_success(&format_server_update_summary(&updated, true, args.drain));
        }
        return Ok(());
    }

    if context.json_output() {
        print_json(&updated);
        return Ok(());
    }

    print_success(&format_server_update_summary(&updated, false, false));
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
    if let Err(err) = append_pagination_params(&mut params, &filters.pagination) {
        spinner.finish_and_clear();
        return Err(err);
    }

    let endpoint = if params.is_empty() {
        "/api/servers".to_string()
    } else {
        match ApiClient::build_query_path("/api/servers", &params) {
            Ok(path) => path,
            Err(err) => {
                spinner.finish_and_clear();
                return Err(err);
            }
        }
    };

    let client = ApiClient::new(config);
    let result = client.get_paginated::<Vec<Server>>(&endpoint).await;
    spinner.finish_and_clear();
    let paginated = result?;
    let servers = paginated.data;
    let pagination = paginated.pagination;

    if context.json_output() {
        print_json(&servers);
        return Ok(());
    }

    if servers.is_empty() {
        print_info("No servers found");
        print_pagination_footer(0, pagination.as_ref());
        return Ok(());
    }

    let count = servers.len();
    print_section(&format!("Servers ({})", count));

    let mut table = create_table();
    table.set_titles(row![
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
            server.id.bright_black(),
            server.name,
            format_status(server.effective_status()),
            server.node_id.as_deref().unwrap_or("N/A").bright_black(),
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
    print_pagination_footer(count, pagination.as_ref());
    Ok(())
}

pub async fn get(context: &CommandContext, id: &str) -> Result<()> {
    let encoded_id = ApiClient::encode_path_segment(id)?;
    let config = context.require_auth()?;

    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Fetching server {}...", id),
    );

    let client = ApiClient::new(config);
    let result = client
        .get::<Server>(&format!("/api/servers/{}", encoded_id))
        .await;
    spinner.finish_and_clear();
    let server = result?;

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
    if let Some(cores) = server.cores {
        println!("  {:<14} {}", "Cores:".bright_black(), format_cores(cores));
    }
    if let Some(disk) = server.disk {
        println!("  {:<14} {} MB", "Disk:".bright_black(), disk as i64);
    }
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

async fn lifecycle_action_with_payload(
    context: &CommandContext,
    id: &str,
    action: &str,
    verb: &str,
    payload: serde_json::Value,
    graceful_drain: bool,
) -> Result<()> {
    let encoded_id = ApiClient::encode_path_segment(id)?;
    if context.dry_run() {
        let summary = if graceful_drain {
            format!("Would gracefully drain and {} server {}", action, id)
        } else {
            format!("Would {} server {}", action, id)
        };
        print_dry_run(
            context,
            &summary,
            &serde_json::json!({
                "dryRun": true,
                "command": format!("servers.{}", action),
                "id": id,
                "payload": payload,
            }),
        );
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner_msg = if graceful_drain {
        format!(
            "Gracefully draining and {} server {}...",
            verb.to_lowercase(),
            id
        )
    } else {
        format!("{} server {}...", verb, id)
    };
    let spinner = create_spinner(context.spinner_enabled(), spinner_msg);

    let client = ApiClient::new(config);
    let result = client
        .post::<serde_json::Value, _>(&format!("/api/servers/{}/{}", encoded_id, action), &payload)
        .await;
    spinner.finish_and_clear();
    let response = result?;

    if context.json_output() {
        print_json(&serde_json::json!({
            "status": "ok",
            "action": action,
            "id": id,
            "gracefulDrain": graceful_drain,
            "response": response,
        }));
    } else if graceful_drain {
        print_success(&format!(
            "Server {} graceful drain + {} command accepted",
            id, action
        ));
    } else {
        print_success(&format!("Server {} {} command accepted", id, action));
    }
    Ok(())
}

fn build_drain_payload(args: &ServerPowerDrainArgs) -> Result<serde_json::Value> {
    if !args.drain {
        if args.transfer_group.is_some() || args.message.is_some() {
            return Err(CliError::Config(
                "--transfer-group and --message require --drain".to_string(),
            ));
        }
        return Ok(serde_json::json!({}));
    }

    if args.countdown == 0 {
        return Err(CliError::Config(
            "--countdown must be at least 1 second when --drain is enabled".to_string(),
        ));
    }

    let transfer_group_id = args
        .transfer_group
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_string);
    let message = args
        .message
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_string);

    let req = ServerLifecycleRequest {
        graceful_drain: true,
        countdown_seconds: Some(args.countdown),
        transfer_group_id,
        message,
    };
    Ok(serde_json::to_value(req)?)
}

pub async fn start(context: &CommandContext, id: &str) -> Result<()> {
    lifecycle_action_with_payload(
        context,
        id,
        "start",
        "Starting",
        serde_json::json!({}),
        false,
    )
    .await
}

#[cfg(test)]
pub async fn stop(context: &CommandContext, id: &str) -> Result<()> {
    stop_with_options(
        context,
        &ServerPowerDrainArgs {
            id: id.to_string(),
            countdown: 30,
            ..Default::default()
        },
    )
    .await
}

pub async fn stop_with_options(
    context: &CommandContext,
    args: &ServerPowerDrainArgs,
) -> Result<()> {
    let payload = build_drain_payload(args)?;
    lifecycle_action_with_payload(context, &args.id, "stop", "Stopping", payload, args.drain).await
}

#[cfg(test)]
pub async fn restart(context: &CommandContext, id: &str) -> Result<()> {
    restart_with_options(
        context,
        &ServerPowerDrainArgs {
            id: id.to_string(),
            countdown: 30,
            ..Default::default()
        },
    )
    .await
}

pub async fn restart_with_options(
    context: &CommandContext,
    args: &ServerPowerDrainArgs,
) -> Result<()> {
    let payload = build_drain_payload(args)?;
    lifecycle_action_with_payload(
        context,
        &args.id,
        "restart",
        "Restarting",
        payload,
        args.drain,
    )
    .await
}

pub async fn kill(context: &CommandContext, id: &str) -> Result<()> {
    lifecycle_action_with_payload(context, id, "kill", "Killing", serde_json::json!({}), false)
        .await
}

pub async fn command(context: &CommandContext, id: &str, command_tokens: &[String]) -> Result<()> {
    let encoded_id = ApiClient::encode_path_segment(id)?;
    let command_text = command_tokens.join(" ").trim().to_string();
    if command_text.is_empty() {
        return Err(CliError::Config("Command cannot be empty".to_string()));
    }

    if context.dry_run() {
        print_dry_run(
            context,
            &format!(
                "Would send console command '{}' to server {}",
                command_text, id
            ),
            &serde_json::json!({
                "dryRun": true,
                "command": "servers.command",
                "serverId": id,
                "consoleCommand": command_text,
            }),
        );
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Sending command to server {}...", id),
    );

    let client = ApiClient::new(config.clone());
    if config.is_api_key_auth() {
        let request = RestConsoleCommandRequest {
            command: command_text.clone(),
        };
        let result = client
            .post::<RestConsoleCommandResponse, _>(
                &format!("/api/servers/{}/command", encoded_id),
                &request,
            )
            .await;
        spinner.finish_and_clear();
        let response = result?;
        if !response.success {
            return Err(CliError::Api(
                response
                    .error
                    .unwrap_or_else(|| "Console command failed".to_string()),
            ));
        }
    } else {
        let request = ConsoleCommandRequest {
            server_id: id.trim().to_string(),
            command: command_text.clone(),
        };
        let result = client
            .post_connect_json::<ConsoleCommandResult, _>(
                "/rpc/aelion.cloud.v2.PanelService/SendConsoleCommand",
                &request,
            )
            .await;
        spinner.finish_and_clear();
        let response = result?;
        if !response.success {
            return Err(CliError::Api(
                response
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
    let encoded_proxy_id = ApiClient::encode_path_segment(proxy_id)?;
    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Fetching proxy children for {}...", proxy_id),
    );

    let client = ApiClient::new(config);
    let result = client
        .get::<ProxyChildrenResponse>(&format!("/api/servers/{}/proxy-children", encoded_proxy_id))
        .await;
    spinner.finish_and_clear();
    let response = result?;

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

    let mut table = create_table();
    table.set_titles(row![
        "Child ID".cyan(),
        "Name".cyan(),
        "Registry Name".cyan(),
        "Role".cyan(),
        "Address".cyan(),
        "Status".cyan(),
    ]);

    for child in response.children {
        table.add_row(row![
            child.child_id.bright_black(),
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
    let encoded_proxy_id = ApiClient::encode_path_segment(proxy_id)?;
    let _ = ApiClient::encode_path_segment(child_id)?;

    if let Some(r) = &role {
        if !matches!(r.as_str(), "backend" | "lobby" | "try") {
            return Err(CliError::Config(
                "Invalid role. Allowed values: backend, lobby, try".to_string(),
            ));
        }
    }

    let request = AttachProxyChildRequest {
        child_id: child_id.trim().to_string(),
        role,
        config_name,
    };

    if context.dry_run() {
        print_dry_run(
            context,
            &format!("Would attach backend {} to proxy {}", child_id, proxy_id),
            &serde_json::json!({
                "dryRun": true,
                "command": "servers.proxy-children.attach",
                "proxyId": proxy_id,
                "payload": request,
            }),
        );
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Attaching {} to proxy {}...", child_id, proxy_id),
    );

    let client = ApiClient::new(config);
    let result = client
        .post::<ProxySyncResult, _>(
            &format!("/api/servers/{}/proxy-children", encoded_proxy_id),
            &request,
        )
        .await;
    spinner.finish_and_clear();
    let sync_result = result?;

    if context.json_output() {
        print_json(&sync_result);
    } else {
        print_success(&format!(
            "Attached {} to proxy {} (active backends: {}, aero applied: {})",
            child_id, proxy_id, sync_result.active_count, sync_result.aero_applied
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
    let encoded_proxy_id = ApiClient::encode_path_segment(proxy_id)?;
    let encoded_child_id = ApiClient::encode_path_segment(child_id)?;

    if context.dry_run() {
        print_dry_run(
            context,
            &format!("Would detach backend {} from proxy {}", child_id, proxy_id),
            &serde_json::json!({
                "dryRun": true,
                "command": "servers.proxy-children.detach",
                "proxyId": proxy_id,
                "childId": child_id,
            }),
        );
        return Ok(());
    }

    if !confirm_destructive(
        context,
        force,
        format!("Detach backend {} from proxy {}?", child_id, proxy_id),
    )? {
        print_info("Detach cancelled");
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Detaching {} from proxy {}...", child_id, proxy_id),
    );

    let client = ApiClient::new(config);
    let result = client
        .delete_json::<ProxySyncResult>(&format!(
            "/api/servers/{}/proxy-children/{}",
            encoded_proxy_id, encoded_child_id
        ))
        .await;
    spinner.finish_and_clear();
    let sync_result = result?;

    if context.json_output() {
        print_json(&sync_result);
    } else {
        print_success(&format!(
            "Detached {} from proxy {} (remaining backends: {})",
            child_id, proxy_id, sync_result.count
        ));
    }
    Ok(())
}

pub async fn proxy_children_resync(context: &CommandContext, proxy_id: &str) -> Result<()> {
    let encoded_proxy_id = ApiClient::encode_path_segment(proxy_id)?;
    if context.dry_run() {
        print_dry_run(
            context,
            &format!("Would resync proxy {}", proxy_id),
            &serde_json::json!({
                "dryRun": true,
                "command": "servers.proxy-children.resync",
                "proxyId": proxy_id,
            }),
        );
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Resyncing backends for proxy {}...", proxy_id),
    );

    let client = ApiClient::new(config);
    let result = client
        .post::<ProxySyncResult, _>(
            &format!("/api/servers/{}/proxy-resync", encoded_proxy_id),
            &serde_json::json!({}),
        )
        .await;
    spinner.finish_and_clear();
    let sync_result = result?;

    if context.json_output() {
        print_json(&sync_result);
    } else {
        print_success(&format!(
            "Resynced proxy {} (active backends: {}, aero applied: {})",
            proxy_id, sync_result.active_count, sync_result.aero_applied
        ));
    }
    Ok(())
}

pub async fn delete(context: &CommandContext, id: &str, force: bool) -> Result<()> {
    delete_with_confirm(context, id, force, || {
        confirm_destructive(
            context,
            false,
            format!("Are you sure you want to delete server {}?", id),
        )
    })
    .await
}

async fn delete_with_confirm<F>(
    context: &CommandContext,
    id: &str,
    force: bool,
    confirm_fn: F,
) -> Result<()>
where
    F: FnOnce() -> Result<bool>,
{
    let encoded_id = ApiClient::encode_path_segment(id)?;
    if context.dry_run() {
        print_dry_run(
            context,
            &format!("Would delete server {}", id),
            &serde_json::json!({
                "dryRun": true,
                "command": "servers.delete",
                "id": id,
                "force": force || context.skip_confirmations(),
            }),
        );
        return Ok(());
    }

    if !force && !context.skip_confirmations() {
        let confirm = confirm_fn()?;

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
        format!("/api/servers/{}?force=true", encoded_id)
    } else {
        format!("/api/servers/{}", encoded_id)
    };
    let result = client.delete(&path).await;
    spinner.finish_and_clear();
    result?;

    if context.json_output() {
        print_json(&serde_json::json!({ "status": "ok", "action": "delete", "id": id }));
    } else {
        print_success(&format!("Server {} deleted successfully", id));
    }
    Ok(())
}

pub async fn broadcast(context: &CommandContext, args: &ServerBroadcastArgs) -> Result<()> {
    let encoded_id = ApiClient::encode_path_segment(&args.id)?;
    let message = args.message.trim();
    if message.is_empty() {
        return Err(CliError::Config(
            "Broadcast message cannot be empty".to_string(),
        ));
    }
    let broadcast_type = args.broadcast_type.trim().to_ascii_lowercase();
    if !matches!(broadcast_type.as_str(), "chat" | "title" | "actionbar") {
        return Err(CliError::Config(
            "--type must be one of: chat, title, actionbar".to_string(),
        ));
    }
    let subtitle = args
        .subtitle
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_string);
    if subtitle.is_some() && broadcast_type != "title" {
        return Err(CliError::Config(
            "--subtitle can only be used with --type title".to_string(),
        ));
    }

    let request = ServerBroadcastRequest {
        broadcast_type: broadcast_type.clone(),
        message: message.to_string(),
        subtitle,
    };

    if context.dry_run() {
        print_dry_run(
            context,
            &format!(
                "Would send {} broadcast to server {}: {}",
                broadcast_type, args.id, message
            ),
            &serde_json::json!({
                "dryRun": true,
                "command": "servers.broadcast",
                "serverId": args.id,
                "payload": request,
            }),
        );
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!(
            "Sending {} broadcast to server {}...",
            broadcast_type, args.id
        ),
    );
    let client = ApiClient::new(config);
    let result: Result<serde_json::Value> = client
        .post(&format!("/api/servers/{}/broadcast", encoded_id), &request)
        .await;
    spinner.finish_and_clear();
    let response = result?;

    if context.json_output() {
        print_json(&response);
    } else {
        print_success(&format!(
            "Broadcast ({}) sent to server {}",
            broadcast_type, args.id
        ));
    }
    Ok(())
}

pub async fn release(context: &CommandContext, id: &str) -> Result<()> {
    let encoded_id = ApiClient::encode_path_segment(id)?;
    if context.dry_run() {
        print_dry_run(
            context,
            &format!("Would release server {} from its group", id),
            &serde_json::json!({
                "dryRun": true,
                "command": "servers.release",
                "id": id,
            }),
        );
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Releasing server {} from group...", id),
    );
    let client = ApiClient::new(config);
    let result = client
        .post::<Server, _>(
            &format!("/api/servers/{}/release", encoded_id),
            &serde_json::json!({}),
        )
        .await;
    spinner.finish_and_clear();
    let released = result?;

    if context.json_output() {
        print_json(&released);
    } else {
        print_success(&format!(
            "Server '{}' ({}) released from its group",
            released.name, released.id
        ));
    }
    Ok(())
}

#[cfg(test)]
#[path = "servers.tests.rs"]
mod tests;
