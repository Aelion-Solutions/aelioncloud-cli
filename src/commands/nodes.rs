use crate::api::ApiClient;
use crate::cli::{CommandContext, NodeCreateArgs, NodeDrainArgs, NodeUpdateArgs, PaginationArgs};
use crate::error::{CliError, Result};
use crate::types::{
    CreateNodeRequest, CreateNodeResources, DaemonHealthResult, Node, NodeConnectionsStatus,
    NodeDrainStatus, NodeRegistrationToken,
};
use crate::utils::{
    append_pagination_params, confirm_destructive, create_spinner, create_table, format_bytes,
    format_date, format_status, print_dry_run, print_info, print_json, print_pagination_footer,
    print_section, print_success, print_warn,
};
use colored::Colorize;
use prettytable::row;
use std::time::{Duration, Instant};

fn format_mb_resource(value: f64) -> String {
    if value.is_finite() && value >= 0.0 {
        format_bytes((value * 1024.0 * 1024.0) as i64)
    } else {
        "N/A".bright_black().to_string()
    }
}

#[cfg(test)]
pub async fn list(context: &CommandContext) -> Result<()> {
    list_paginated(context, &PaginationArgs::default()).await
}

pub async fn list_paginated(context: &CommandContext, pagination: &PaginationArgs) -> Result<()> {
    let mut params = Vec::new();
    append_pagination_params(&mut params, pagination)?;
    let endpoint = if params.is_empty() {
        "/api/nodes".to_string()
    } else {
        ApiClient::build_query_path("/api/nodes", &params)?
    };

    let config = context.require_auth()?;

    let spinner = create_spinner(context.spinner_enabled(), "Fetching nodes...");

    let client = ApiClient::new(config);
    let result = client.get_paginated::<Vec<Node>>(&endpoint).await;
    spinner.finish_and_clear();
    let paginated = result?;
    let nodes = paginated.data;
    let page_meta = paginated.pagination;

    if context.json_output() {
        print_json(&nodes);
        return Ok(());
    }

    if nodes.is_empty() {
        print_info("No nodes found");
        print_pagination_footer(0, page_meta.as_ref());
        return Ok(());
    }

    let count = nodes.len();
    print_section(&format!("Nodes ({})", count));

    let mut table = create_table();
    table.set_titles(row![
        "ID".cyan(),
        "Name".cyan(),
        "Status".cyan(),
        "Host".cyan(),
        "Memory".cyan(),
        "Ports".cyan(),
        "Last Seen".cyan()
    ]);

    for node in nodes {
        let port_range = match (node.port_range_start, node.port_range_end) {
            (Some(start), Some(end)) if start > 0.0 && end > 0.0 => {
                format!("{}-{}", start as i64, end as i64)
            }
            _ => "N/A".bright_black().to_string(),
        };
        table.add_row(row![
            node.id.bright_black(),
            node.name,
            format_status(node.effective_status()),
            node.hostname
                .unwrap_or_else(|| "N/A".bright_black().to_string()),
            node.resources
                .as_ref()
                .and_then(|resources| resources.memory)
                .map(format_mb_resource)
                .unwrap_or_else(|| "N/A".bright_black().to_string()),
            port_range,
            node.last_heartbeat
                .as_ref()
                .map(|d| format_date(d))
                .unwrap_or_else(|| "Never".bright_black().to_string())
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
        format!("Fetching node {}...", id),
    );

    let client = ApiClient::new(config);
    let result = client
        .get::<Node>(&format!("/api/nodes/{}", encoded_id))
        .await;
    spinner.finish_and_clear();
    let node = result?;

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
        format_status(node.effective_status())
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
    if let (Some(start), Some(end)) = (node.port_range_start, node.port_range_end) {
        println!(
            "  {:<14} {}-{}",
            "Port Range:".bright_black(),
            start as i64,
            end as i64
        );
    } else if let Some(port) = node.port {
        println!("  {:<14} {}", "Port:".bright_black(), port as i64);
    }
    println!(
        "  {:<14} {}",
        "Connected:".bright_black(),
        node.is_connected
            .map(|connected| if connected { "Yes" } else { "No" }.to_string())
            .unwrap_or_else(|| "Unknown".to_string())
    );
    println!(
        "  {:<14} {}",
        "Draining:".bright_black(),
        if node.is_draining.unwrap_or(false) {
            "Yes".yellow().to_string()
        } else {
            "No".to_string()
        }
    );
    println!(
        "  {:<14} {}",
        "Memory:".bright_black(),
        node.resources
            .as_ref()
            .and_then(|resources| resources.memory)
            .map(format_mb_resource)
            .unwrap_or_else(|| "N/A".bright_black().to_string())
    );
    println!(
        "  {:<14} {}",
        "Disk:".bright_black(),
        node.resources
            .as_ref()
            .and_then(|resources| resources.disk)
            .map(format_mb_resource)
            .unwrap_or_else(|| "N/A".bright_black().to_string())
    );
    println!(
        "  {:<14} {}",
        "CPU Cores:".bright_black(),
        node.resources
            .as_ref()
            .and_then(|resources| resources.cpu_cores.or(resources.cpu))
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

pub async fn create(context: &CommandContext, args: &NodeCreateArgs) -> Result<()> {
    if args.name.trim().is_empty() {
        return Err(CliError::Config("Node name cannot be empty".to_string()));
    }
    if args.hostname.trim().is_empty() {
        return Err(CliError::Config(
            "Node hostname cannot be empty".to_string(),
        ));
    }
    if args.memory < 512 {
        return Err(CliError::Config(
            "Memory must be at least 512 MB".to_string(),
        ));
    }
    if args.disk < 1024 {
        return Err(CliError::Config(
            "Disk must be at least 1024 MB".to_string(),
        ));
    }

    let request = CreateNodeRequest {
        name: args.name.clone(),
        hostname: args.hostname.clone(),
        resources: CreateNodeResources {
            memory: args.memory,
            disk: args.disk,
        },
        location: args.location.clone(),
        tags: args.tags.clone(),
    };

    if context.dry_run() {
        print_dry_run(
            context,
            &format!("Would create node '{}' ({})", args.name, args.hostname),
            &serde_json::json!({
                "dryRun": true,
                "command": "nodes.create",
                "payload": request,
            }),
        );
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Creating node '{}'...", args.name),
    );

    let client = ApiClient::new(config);
    let result = client.post::<Node, _>("/api/nodes", &request).await;
    spinner.finish_and_clear();
    let created = result?;

    if context.json_output() {
        print_json(&created);
        return Ok(());
    }

    print_success(&format!(
        "Node '{}' created (ID: {})",
        created.name, created.id
    ));
    print_info(&format!(
        "Generate a registration token with: aecli nodes token {}",
        created.id
    ));
    Ok(())
}

pub async fn update(context: &CommandContext, args: &NodeUpdateArgs) -> Result<()> {
    let encoded_id = ApiClient::encode_path_segment(&args.id)?;

    if let Some(memory) = args.memory {
        if memory < 512 {
            return Err(CliError::Config(
                "Memory must be at least 512 MB".to_string(),
            ));
        }
    }
    if let Some(disk) = args.disk {
        if disk < 1024 {
            return Err(CliError::Config(
                "Disk must be at least 1024 MB".to_string(),
            ));
        }
    }
    if let Some(port_start) = args.port_start {
        if !(1024..=65535).contains(&port_start) {
            return Err(CliError::Config(
                "Port range start must be between 1024 and 65535".to_string(),
            ));
        }
    }
    if let Some(port_end) = args.port_end {
        if !(1024..=65535).contains(&port_end) {
            return Err(CliError::Config(
                "Port range end must be between 1024 and 65535".to_string(),
            ));
        }
    }
    if let (Some(port_start), Some(port_end)) = (args.port_start, args.port_end) {
        if port_start > port_end {
            return Err(CliError::Config(
                "--port-start cannot be greater than --port-end".to_string(),
            ));
        }
    }

    let mut payload = serde_json::Map::new();
    if let Some(name) = &args.name {
        payload.insert("name".to_string(), serde_json::json!(name));
    }
    if let Some(hostname) = &args.hostname {
        payload.insert("hostname".to_string(), serde_json::json!(hostname));
    }
    if let Some(location) = &args.location {
        payload.insert("location".to_string(), serde_json::json!(location));
    }
    if let Some(status) = &args.status {
        payload.insert("status".to_string(), serde_json::json!(status));
    }
    if args.memory.is_some() || args.disk.is_some() {
        let mut resources = serde_json::Map::new();
        if let Some(memory) = args.memory {
            resources.insert("memory".to_string(), serde_json::json!(memory));
        }
        if let Some(disk) = args.disk {
            resources.insert("disk".to_string(), serde_json::json!(disk));
        }
        payload.insert(
            "resources".to_string(),
            serde_json::Value::Object(resources),
        );
    }
    if let Some(port_start) = args.port_start {
        payload.insert("portRangeStart".to_string(), serde_json::json!(port_start));
    }
    if let Some(port_end) = args.port_end {
        payload.insert("portRangeEnd".to_string(), serde_json::json!(port_end));
    }
    if let Some(max_ram) = args.max_ram {
        payload.insert("maxAllocatableRam".to_string(), serde_json::json!(max_ram));
    }
    if let Some(max_disk) = args.max_disk {
        payload.insert(
            "maxAllocatableDisk".to_string(),
            serde_json::json!(max_disk),
        );
    }
    if let Some(max_cores) = args.max_cores {
        payload.insert(
            "maxAllocatableCores".to_string(),
            serde_json::json!(max_cores),
        );
    }
    if let Some(reserved_ram) = args.reserved_ram {
        payload.insert("reservedRam".to_string(), serde_json::json!(reserved_ram));
    }
    if let Some(reserved_disk) = args.reserved_disk {
        payload.insert("reservedDisk".to_string(), serde_json::json!(reserved_disk));
    }
    if let Some(reserved_cores) = args.reserved_cores {
        payload.insert(
            "reservedCores".to_string(),
            serde_json::json!(reserved_cores),
        );
    }
    if !args.tags.is_empty() {
        payload.insert("tags".to_string(), serde_json::json!(args.tags));
    }

    if payload.is_empty() {
        return Err(CliError::Config(
            "Provide at least one field to update".to_string(),
        ));
    }

    let body = serde_json::Value::Object(payload);

    if context.dry_run() {
        print_dry_run(
            context,
            &format!("Would update node {}", args.id),
            &serde_json::json!({
                "dryRun": true,
                "command": "nodes.update",
                "id": args.id,
                "payload": body,
            }),
        );
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Updating node {}...", args.id),
    );

    let client = ApiClient::new(config);
    let result = client
        .put::<Node, _>(&format!("/api/nodes/{}", encoded_id), &body)
        .await;
    spinner.finish_and_clear();
    let updated = result?;

    if context.json_output() {
        print_json(&updated);
        return Ok(());
    }

    print_success(&format!("Node '{}' updated", updated.name));
    Ok(())
}

pub async fn delete(context: &CommandContext, id: &str, force: bool) -> Result<()> {
    let encoded_id = ApiClient::encode_path_segment(id)?;
    if context.dry_run() {
        print_dry_run(
            context,
            &format!("Would delete node {}", id),
            &serde_json::json!({
                "dryRun": true,
                "command": "nodes.delete",
                "id": id,
            }),
        );
        return Ok(());
    }

    if !confirm_destructive(
        context,
        force,
        format!("Are you sure you want to delete node {}?", id),
    )? {
        print_info("Deletion cancelled");
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Deleting node {}...", id),
    );

    let client = ApiClient::new(config);
    let result = client.delete(&format!("/api/nodes/{}", encoded_id)).await;
    spinner.finish_and_clear();
    result?;

    if context.json_output() {
        print_json(&serde_json::json!({ "status": "ok", "action": "delete", "id": id }));
    } else {
        print_success(&format!("Node {} deleted", id));
    }
    Ok(())
}

pub async fn token(context: &CommandContext, id: &str) -> Result<()> {
    let encoded_id = ApiClient::encode_path_segment(id)?;
    if context.dry_run() {
        print_dry_run(
            context,
            &format!("Would generate registration token for node {}", id),
            &serde_json::json!({
                "dryRun": true,
                "command": "nodes.token",
                "id": id,
            }),
        );
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Generating registration token for node {}...", id),
    );

    let client = ApiClient::new(config);
    let result = client
        .post::<NodeRegistrationToken, _>(
            &format!("/api/nodes/{}/registration-token", encoded_id),
            &serde_json::json!({}),
        )
        .await;
    spinner.finish_and_clear();
    let token_response = result?;

    if context.json_output() {
        print_json(&token_response);
        return Ok(());
    }

    if context.quiet() {
        println!("{}", token_response.token);
        return Ok(());
    }

    print_success("Registration token generated");
    println!();
    println!(
        "  {:<14} {}",
        "Token:".bright_black(),
        token_response.token.bold()
    );
    if let Some(expires_at) = &token_response.expires_at {
        println!(
            "  {:<14} {}",
            "Expires At:".bright_black(),
            format_date(expires_at)
        );
    }
    if let Some(instructions) = &token_response.instructions {
        println!("  {:<14} {}", "Next Step:".bright_black(), instructions);
    }
    println!();
    Ok(())
}

pub async fn health(context: &CommandContext, id: &str, deep: bool) -> Result<()> {
    let encoded_id = ApiClient::encode_path_segment(id)?;
    let config = context.require_auth()?;

    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Running live daemon health check on node {}...", id),
    );

    let client = ApiClient::new(config);
    let result = client
        .post::<DaemonHealthResult, _>(
            &format!("/api/nodes/{}/daemon-health", encoded_id),
            &serde_json::json!({ "deep": deep }),
        )
        .await;
    spinner.finish_and_clear();
    let health_result = result?;

    if context.json_output() {
        print_json(&health_result);
        return Ok(());
    }

    print_section("Node Daemon Health");
    println!();
    println!(
        "  {:<14} {}",
        "Healthy:".bright_black(),
        if health_result.healthy {
            "HEALTHY".green().bold().to_string()
        } else {
            "UNHEALTHY".red().bold().to_string()
        }
    );
    if let Some(checks) = health_result.checks.as_object() {
        for (name, value) in checks {
            println!("  {:<14} {}", format!("{}:", name).bright_black(), value);
        }
    }
    println!();
    Ok(())
}

pub async fn connections(context: &CommandContext) -> Result<()> {
    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        "Fetching node connection status...",
    );

    let client = ApiClient::new(config);
    let result = client
        .get::<NodeConnectionsStatus>("/api/nodes/connections/status")
        .await;
    spinner.finish_and_clear();
    let status = result?;

    if context.json_output() {
        print_json(&status);
        return Ok(());
    }

    print_section(&format!("Connected Nodes ({})", status.total_connected));

    if status.connections.is_empty() {
        print_info("No daemons currently connected");
        return Ok(());
    }

    let mut table = create_table();
    table.set_titles(row!["Node ID".cyan(), "Last Heartbeat".cyan()]);
    for entry in status.connections {
        table.add_row(row![entry.node_id, format_date(&entry.last_heartbeat)]);
    }
    table.printstd();
    Ok(())
}

pub async fn cordon(context: &CommandContext, id: &str, reason: Option<String>) -> Result<()> {
    let encoded_id = ApiClient::encode_path_segment(id)?;
    let trimmed_reason = reason
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    let body = match &trimmed_reason {
        Some(r) => serde_json::json!({ "reason": r }),
        None => serde_json::json!({}),
    };

    if context.dry_run() {
        print_dry_run(
            context,
            &format!("Would cordon node {}", id),
            &serde_json::json!({
                "dryRun": true,
                "command": "nodes.cordon",
                "id": id,
                "payload": body,
            }),
        );
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Cordoning node {}...", id),
    );
    let client = ApiClient::new(config);
    let result = client
        .post::<serde_json::Value, _>(&format!("/api/nodes/{}/cordon", encoded_id), &body)
        .await;
    spinner.finish_and_clear();
    let response = result?;

    if context.json_output() {
        print_json(&response);
    } else {
        print_success(&format!("Node {} cordoned (new placements blocked)", id));
    }
    Ok(())
}

pub(crate) fn is_terminal_drain_phase(status: &NodeDrainStatus) -> bool {
    let phase = status.phase.trim().to_ascii_lowercase();
    matches!(
        phase.as_str(),
        "drained" | "completed" | "complete" | "blocked" | "failed" | "cancelled" | "idle"
    ) || (!phase.is_empty()
        && !matches!(
            phase.as_str(),
            "draining" | "evacuating" | "starting" | "pending"
        )
        && status.remaining_servers <= 0)
}

pub async fn drain(context: &CommandContext, args: &NodeDrainArgs) -> Result<()> {
    drain_with_poll_interval(context, args, Duration::from_secs(2)).await
}

pub(crate) async fn drain_with_poll_interval(
    context: &CommandContext,
    args: &NodeDrainArgs,
    poll_interval: Duration,
) -> Result<()> {
    let encoded_id = ApiClient::encode_path_segment(&args.id)?;
    if args.timeout == 0 {
        return Err(CliError::Config(
            "--timeout must be at least 1 second".to_string(),
        ));
    }

    let trimmed_reason = args
        .reason
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    let mut payload = serde_json::Map::new();
    if let Some(reason) = &trimmed_reason {
        payload.insert("reason".to_string(), serde_json::json!(reason));
    }
    payload.insert(
        "stopStandalone".to_string(),
        serde_json::json!(args.stop_standalone),
    );
    payload.insert(
        "graceTimeoutSeconds".to_string(),
        serde_json::json!(args.timeout),
    );
    let body = serde_json::Value::Object(payload);

    if context.dry_run() {
        print_dry_run(
            context,
            &format!("Would drain node {}", args.id),
            &serde_json::json!({
                "dryRun": true,
                "command": "nodes.drain",
                "id": args.id,
                "watch": args.watch,
                "payload": body,
            }),
        );
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Starting drain on node {}...", args.id),
    );
    let client = ApiClient::new(config);
    let initial = client
        .post::<NodeDrainStatus, _>(&format!("/api/nodes/{}/drain", encoded_id), &body)
        .await;
    spinner.finish_and_clear();
    let mut status = initial?;

    if args.watch && !is_terminal_drain_phase(&status) {
        let deadline = Instant::now() + Duration::from_secs(args.timeout);
        let watch_spinner = create_spinner(
            context.spinner_enabled(),
            format!(
                "Draining node {} (phase: {}, remaining servers: {}, players: {})...",
                args.id, status.phase, status.remaining_servers, status.remaining_players
            ),
        );
        loop {
            if Instant::now() >= deadline {
                watch_spinner.finish_and_clear();
                return Err(CliError::Api(format!(
                    "Timed out after {}s waiting for node {} to finish draining (phase: {}, remaining servers: {})",
                    args.timeout, args.id, status.phase, status.remaining_servers
                )));
            }
            tokio::time::sleep(poll_interval).await;
            let polled = client
                .get::<NodeDrainStatus>(&format!("/api/nodes/{}/drain-status", encoded_id))
                .await;
            match polled {
                Ok(next) => {
                    status = next;
                    watch_spinner.set_message(format!(
                        "Draining node {} (phase: {}, remaining servers: {}, players: {})...",
                        args.id, status.phase, status.remaining_servers, status.remaining_players
                    ));
                    if is_terminal_drain_phase(&status) {
                        break;
                    }
                }
                Err(err) => {
                    watch_spinner.finish_and_clear();
                    return Err(err);
                }
            }
        }
        watch_spinner.finish_and_clear();
    }

    if context.json_output() {
        print_json(&status);
        return Ok(());
    }

    render_drain_status(&args.id, &status);
    Ok(())
}

fn render_drain_status(node_id: &str, status: &NodeDrainStatus) {
    let phase = if status.phase.is_empty() {
        "draining"
    } else {
        status.phase.as_str()
    };
    let label = if status.node_name.is_empty() {
        node_id
    } else {
        status.node_name.as_str()
    };
    if phase.eq_ignore_ascii_case("failed") {
        print_warn(&format!(
            "Node '{}' drain failed: {}",
            label,
            status.error.as_deref().unwrap_or("unknown error")
        ));
    } else if !status.blocking_standalone.is_empty() {
        print_warn(&format!(
            "Node '{}' drain phase: {} ({} remaining server(s), {} player(s), {} blocking standalone)",
            label,
            phase,
            status.remaining_servers,
            status.remaining_players,
            status.blocking_standalone.len()
        ));
        let mut table = create_table();
        table.set_titles(row![
            "Standalone Server ID".cyan(),
            "Name".cyan(),
            "Status".cyan(),
            "Players".cyan(),
        ]);
        for srv in &status.blocking_standalone {
            table.add_row(row![
                srv.server_id.bright_black(),
                srv.server_name,
                format_status(&srv.status),
                srv.current_players.to_string(),
            ]);
        }
        table.printstd();
    } else {
        print_success(&format!(
            "Node '{}' drain phase: {} ({} remaining server(s), {} player(s))",
            label, phase, status.remaining_servers, status.remaining_players
        ));
    }
}

pub async fn undrain(context: &CommandContext, id: &str) -> Result<()> {
    let encoded_id = ApiClient::encode_path_segment(id)?;
    if context.dry_run() {
        print_dry_run(
            context,
            &format!("Would undrain node {}", id),
            &serde_json::json!({
                "dryRun": true,
                "command": "nodes.undrain",
                "id": id,
            }),
        );
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Undraining node {}...", id),
    );
    let client = ApiClient::new(config);
    let result = client
        .post::<serde_json::Value, _>(
            &format!("/api/nodes/{}/drain/stop", encoded_id),
            &serde_json::json!({}),
        )
        .await;
    spinner.finish_and_clear();
    let response = result?;

    if context.json_output() {
        print_json(&response);
    } else {
        print_success(&format!(
            "Node {} undrained and returned to active scheduling",
            id
        ));
    }
    Ok(())
}

#[cfg(test)]
#[path = "nodes.tests.rs"]
mod tests;
