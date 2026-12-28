use crate::api::ApiClient;
use crate::cli::{
    CommandContext, GroupCreateArgs, GroupRolloutArgs, GroupScaleArgs, GroupUpdateArgs,
    PaginationArgs,
};
use crate::error::{CliError, Result};
use crate::types::{GroupNodeSelector, GroupScalingConfig, ServerGroup};
use crate::utils::{
    append_pagination_params, confirm_destructive, create_spinner, create_table, format_date,
    format_status, print_dry_run, print_info, print_json, print_pagination_footer, print_section,
    print_success,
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
        "/api/groups".to_string()
    } else {
        ApiClient::build_query_path("/api/groups", &params)?
    };

    let config = context.require_auth()?;
    let spinner = create_spinner(context.spinner_enabled(), "Fetching server groups...");

    let client = ApiClient::new(config);
    let result = client.get_paginated::<Vec<ServerGroup>>(&endpoint).await;
    spinner.finish_and_clear();
    let paginated = result?;
    let groups = paginated.data;
    let page_meta = paginated.pagination;

    if context.json_output() {
        print_json(&groups);
        return Ok(());
    }

    if groups.is_empty() {
        print_info("No server groups found");
        print_pagination_footer(0, page_meta.as_ref());
        return Ok(());
    }

    let count = groups.len();
    print_section(&format!("Server Groups ({})", count));

    let mut table = create_table();
    table.set_titles(row![
        "ID".cyan(),
        "Name".cyan(),
        "Type".cyan(),
        "Status".cyan(),
        "Mode".cyan(),
        "Instances".cyan(),
        "Min/Max".cyan(),
        "Template".cyan(),
    ]);

    for group in groups {
        let template_label = group
            .template
            .as_ref()
            .map(|tpl| tpl.name.clone())
            .unwrap_or_else(|| group.template_id.clone());
        table.add_row(row![
            group.id.bright_black(),
            group.name,
            group.type_,
            format_status(&group.status),
            group.mode,
            group.servers.len().to_string(),
            format!(
                "{}/{}",
                group.scaling.min_instances, group.scaling.max_instances
            ),
            template_label,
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
        format!("Fetching server group {}...", id),
    );

    let client = ApiClient::new(config);
    let result = client
        .get::<ServerGroup>(&format!("/api/groups/{}", encoded_id))
        .await;
    spinner.finish_and_clear();
    let group = result?;

    if context.json_output() {
        print_json(&group);
        return Ok(());
    }

    print_section("Server Group Details");
    println!();
    println!("  {:<18} {}", "ID:".bright_black(), group.id);
    println!("  {:<18} {}", "Name:".bright_black(), group.name.bold());
    if let Some(desc) = &group.description {
        println!("  {:<18} {}", "Description:".bright_black(), desc);
    }
    println!("  {:<18} {}", "Type:".bright_black(), group.type_);
    println!(
        "  {:<18} {}",
        "Status:".bright_black(),
        format_status(&group.status)
    );
    println!("  {:<18} {}", "Mode:".bright_black(), group.mode);
    println!(
        "  {:<18} {}",
        "Template:".bright_black(),
        group
            .template
            .as_ref()
            .map(|tpl| format!("{} ({})", tpl.name, tpl.id))
            .unwrap_or(group.template_id)
    );
    println!(
        "  {:<18} {}",
        "Autoscaling:".bright_black(),
        if group.scaling.enabled {
            "enabled"
        } else {
            "disabled"
        }
    );
    println!(
        "  {:<18} {}..{} (min non-empty: {})",
        "Scale Bounds:".bright_black(),
        group.scaling.min_instances,
        group.scaling.max_instances,
        group.scaling.min_non_empty
    );
    println!(
        "  {:<18} {} active",
        "Servers:".bright_black(),
        group.servers.len()
    );
    println!(
        "  {:<18} {}",
        "Distribution:".bright_black(),
        group.player_distribution
    );
    if let Some(memory) = group.server_config.get("memory").and_then(|v| v.as_i64()) {
        println!("  {:<18} {} MB", "Memory:".bright_black(), memory);
    }
    if let Some(max_players) = group
        .server_config
        .get("maxPlayers")
        .and_then(|v| v.as_i64())
    {
        println!("  {:<18} {}", "Max Players:".bright_black(), max_players);
    }
    println!(
        "  {:<18} {}",
        "Created:".bright_black(),
        format_date(&group.created_at)
    );
    println!();
    Ok(())
}

fn validate_proxy_role(raw: &str) -> Result<String> {
    let role = raw.trim().to_ascii_lowercase();
    if !matches!(role.as_str(), "lobby" | "backend" | "try") {
        return Err(CliError::Config(
            "--proxy-role must be one of: lobby, backend, try".to_string(),
        ));
    }
    Ok(role)
}

pub async fn create(context: &CommandContext, args: &GroupCreateArgs) -> Result<()> {
    if args.name.trim().is_empty() {
        return Err(CliError::Config("Group name cannot be empty".to_string()));
    }
    if args.template.trim().is_empty() {
        return Err(CliError::Config("Template ID cannot be empty".to_string()));
    }
    if args.min < 0 || args.max < 0 || args.min_non_empty < 0 {
        return Err(CliError::Config(
            "Scaling instance bounds cannot be negative".to_string(),
        ));
    }
    if args.min > args.max {
        return Err(CliError::Config(
            "--min cannot be greater than --max".to_string(),
        ));
    }

    let scaling = GroupScalingConfig {
        enabled: !args.disabled,
        min_instances: args.min,
        max_instances: args.max,
        min_non_empty: args.min_non_empty,
        target_players_per_server: args.target_players,
        scaling_metric: Some("utilization".to_string()),
        scale_up_threshold: Some(args.scale_up_threshold),
        scale_down_threshold: Some(args.scale_down_threshold),
        evaluation_period: Some(60),
        cooldown_period: Some(args.cooldown),
        scale_up_increment: Some(1),
        scale_down_increment: Some(1),
        heal_circuit_open: None,
        capacity_drain: None,
    };

    let mut server_config = serde_json::Map::new();
    server_config.insert("memory".to_string(), serde_json::json!(args.memory));
    server_config.insert(
        "maxPlayers".to_string(),
        serde_json::json!(args.max_players),
    );
    if let Some(proxy_id) = &args.proxy_server {
        server_config.insert("proxyServerId".to_string(), serde_json::json!(proxy_id));
    }
    if let Some(proxy_role) = &args.proxy_role {
        let role = validate_proxy_role(proxy_role)?;
        server_config.insert("proxyRole".to_string(), serde_json::json!(role));
    }

    let mut payload = serde_json::Map::new();
    payload.insert("name".to_string(), serde_json::json!(args.name));
    payload.insert("type".to_string(), serde_json::json!(args.group_type));
    payload.insert("templateId".to_string(), serde_json::json!(args.template));
    payload.insert("scaling".to_string(), serde_json::to_value(&scaling)?);
    payload.insert(
        "serverConfig".to_string(),
        serde_json::Value::Object(server_config),
    );
    payload.insert(
        "playerDistribution".to_string(),
        serde_json::json!(args.player_distribution),
    );
    if let Some(desc) = &args.description {
        payload.insert("description".to_string(), serde_json::json!(desc));
    }
    if !args.node_tags.is_empty() || !args.preferred_nodes.is_empty() {
        let selector = GroupNodeSelector {
            tags: args.node_tags.clone(),
            exclude_nodes: Vec::new(),
            preferred_nodes: args.preferred_nodes.clone(),
        };
        payload.insert("nodeSelector".to_string(), serde_json::to_value(&selector)?);
    }

    let body = serde_json::Value::Object(payload);

    if context.dry_run() {
        print_dry_run(
            context,
            &format!("Would create server group '{}'", args.name),
            &serde_json::json!({
                "dryRun": true,
                "command": "groups.create",
                "payload": body,
            }),
        );
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(context.spinner_enabled(), "Creating server group...");

    let client = ApiClient::new(config);
    let result = client.post::<ServerGroup, _>("/api/groups", &body).await;
    spinner.finish_and_clear();
    let created = result?;

    if context.json_output() {
        print_json(&created);
        return Ok(());
    }

    print_success(&format!(
        "Server group '{}' created (ID: {})",
        created.name, created.id
    ));
    Ok(())
}

pub async fn update(context: &CommandContext, args: &GroupUpdateArgs) -> Result<()> {
    let encoded_id = ApiClient::encode_path_segment(&args.id)?;

    let has_scaling_change = args.min.is_some()
        || args.max.is_some()
        || args.min_non_empty.is_some()
        || args.enabled.is_some();
    let has_server_cfg_change = args.memory.is_some()
        || args.max_players.is_some()
        || args.proxy_server.is_some()
        || args.proxy_role.is_some();
    let has_node_selector_change =
        !args.node_tags.is_empty() || !args.preferred_nodes.is_empty() || args.clear_node_selector;
    let has_top_level_change = args.name.is_some()
        || args.description.is_some()
        || args.group_type.is_some()
        || args.template.is_some()
        || args.status.is_some()
        || args.player_distribution.is_some()
        || has_node_selector_change;

    if !has_scaling_change && !has_server_cfg_change && !has_top_level_change {
        return Err(CliError::Config(
            "Provide at least one field to update".to_string(),
        ));
    }

    if args.min.is_some_and(|v| v < 0)
        || args.max.is_some_and(|v| v < 0)
        || args.min_non_empty.is_some_and(|v| v < 0)
    {
        return Err(CliError::Config(
            "Scaling instance bounds cannot be negative".to_string(),
        ));
    }

    if let (Some(min), Some(max)) = (args.min, args.max) {
        if min > max {
            return Err(CliError::Config(
                "--min cannot be greater than --max".to_string(),
            ));
        }
    }

    let validated_proxy_role = match &args.proxy_role {
        Some(role) => Some(validate_proxy_role(role)?),
        None => None,
    };

    if context.dry_run() {
        print_dry_run(
            context,
            &format!("Would update server group {}", args.id),
            &serde_json::json!({
                "dryRun": true,
                "command": "groups.update",
                "id": args.id,
                "updates": {
                    "name": args.name,
                    "description": args.description,
                    "type": args.group_type,
                    "templateId": args.template,
                    "status": args.status,
                    "playerDistribution": args.player_distribution,
                    "min": args.min,
                    "max": args.max,
                    "minNonEmpty": args.min_non_empty,
                    "enabled": args.enabled,
                    "memory": args.memory,
                    "maxPlayers": args.max_players,
                    "proxyServerId": args.proxy_server,
                    "proxyRole": validated_proxy_role,
                    "nodeTags": args.node_tags,
                    "preferredNodes": args.preferred_nodes,
                    "clearNodeSelector": args.clear_node_selector,
                },
            }),
        );
        return Ok(());
    }

    let config = context.require_auth()?;
    let client = ApiClient::new(config);
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Updating server group {}...", args.id),
    );

    let mut payload = serde_json::Map::new();
    if let Some(name) = &args.name {
        payload.insert("name".to_string(), serde_json::json!(name));
    }
    if let Some(desc) = &args.description {
        payload.insert("description".to_string(), serde_json::json!(desc));
    }
    if let Some(group_type) = &args.group_type {
        payload.insert("type".to_string(), serde_json::json!(group_type));
    }
    if let Some(template) = &args.template {
        payload.insert("templateId".to_string(), serde_json::json!(template));
    }
    if let Some(status) = &args.status {
        payload.insert("status".to_string(), serde_json::json!(status));
    }
    if let Some(pd) = &args.player_distribution {
        payload.insert("playerDistribution".to_string(), serde_json::json!(pd));
    }
    if has_scaling_change || has_server_cfg_change || has_node_selector_change {
        let existing_result = client
            .get::<ServerGroup>(&format!("/api/groups/{}", encoded_id))
            .await;
        let existing = match existing_result {
            Ok(group) => group,
            Err(err) => {
                spinner.finish_and_clear();
                return Err(err);
            }
        };

        if has_node_selector_change {
            // The API replaces the whole selector, so start from the current one.
            let mut selector = existing.node_selector.unwrap_or_default();
            if args.clear_node_selector || !args.node_tags.is_empty() {
                selector.tags = args.node_tags.clone();
            }
            if args.clear_node_selector || !args.preferred_nodes.is_empty() {
                selector.preferred_nodes = args.preferred_nodes.clone();
            }
            payload.insert(
                "nodeSelector".to_string(),
                serde_json::json!({
                    "tags": selector.tags,
                    "excludeNodes": selector.exclude_nodes,
                    "preferredNodes": selector.preferred_nodes,
                }),
            );
        }

        if has_scaling_change {
            let mut scaling = existing.scaling;
            if let Some(min) = args.min {
                scaling.min_instances = min;
            }
            if let Some(max) = args.max {
                scaling.max_instances = max;
            }
            if let Some(min_non_empty) = args.min_non_empty {
                scaling.min_non_empty = min_non_empty;
            }
            if let Some(enabled) = args.enabled {
                scaling.enabled = enabled;
            }
            if scaling.min_instances > scaling.max_instances {
                spinner.finish_and_clear();
                return Err(CliError::Config(format!(
                    "Resulting minInstances ({}) exceeds maxInstances ({})",
                    scaling.min_instances, scaling.max_instances
                )));
            }
            payload.insert("scaling".to_string(), serde_json::to_value(&scaling)?);
        }

        if has_server_cfg_change {
            let mut cfg = existing
                .server_config
                .as_object()
                .cloned()
                .unwrap_or_default();
            if let Some(memory) = args.memory {
                cfg.insert("memory".to_string(), serde_json::json!(memory));
            }
            if let Some(max_players) = args.max_players {
                cfg.insert("maxPlayers".to_string(), serde_json::json!(max_players));
            }
            if let Some(proxy_id) = &args.proxy_server {
                cfg.insert("proxyServerId".to_string(), serde_json::json!(proxy_id));
            }
            if let Some(role) = validated_proxy_role {
                cfg.insert("proxyRole".to_string(), serde_json::json!(role));
            }
            payload.insert("serverConfig".to_string(), serde_json::Value::Object(cfg));
        }
    }

    let body = serde_json::Value::Object(payload);
    let result = client
        .put::<ServerGroup, _>(&format!("/api/groups/{}", encoded_id), &body)
        .await;
    spinner.finish_and_clear();
    let updated = result?;

    if context.json_output() {
        print_json(&updated);
        return Ok(());
    }

    print_success(&format!("Server group '{}' updated", updated.name));
    Ok(())
}

pub async fn scale(context: &CommandContext, args: &GroupScaleArgs) -> Result<()> {
    let encoded_id = ApiClient::encode_path_segment(&args.id)?;

    if args.min.is_none()
        && args.max.is_none()
        && args.min_non_empty.is_none()
        && args.enabled.is_none()
    {
        return Err(CliError::Config(
            "Provide at least one of --min, --max, --min-non-empty, or --enabled".to_string(),
        ));
    }

    if args.min.is_some_and(|v| v < 0)
        || args.max.is_some_and(|v| v < 0)
        || args.min_non_empty.is_some_and(|v| v < 0)
    {
        return Err(CliError::Config(
            "Scaling instance bounds cannot be negative".to_string(),
        ));
    }

    if let (Some(min), Some(max)) = (args.min, args.max) {
        if min > max {
            return Err(CliError::Config(
                "--min cannot be greater than --max".to_string(),
            ));
        }
    }

    if context.dry_run() {
        print_dry_run(
            context,
            &format!("Would scale server group {}", args.id),
            &serde_json::json!({
                "dryRun": true,
                "command": "groups.scale",
                "id": args.id,
                "minInstances": args.min,
                "maxInstances": args.max,
                "minNonEmpty": args.min_non_empty,
                "enabled": args.enabled,
            }),
        );
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Scaling server group {}...", args.id),
    );

    let client = ApiClient::new(config);
    let existing = match client
        .get::<ServerGroup>(&format!("/api/groups/{}", encoded_id))
        .await
    {
        Ok(group) => group,
        Err(err) => {
            spinner.finish_and_clear();
            return Err(err);
        }
    };
    let mut scaling = existing.scaling;
    if let Some(min) = args.min {
        scaling.min_instances = min;
    }
    if let Some(max) = args.max {
        scaling.max_instances = max;
    }
    if let Some(min_non_empty) = args.min_non_empty {
        scaling.min_non_empty = min_non_empty;
    }
    if let Some(enabled) = args.enabled {
        scaling.enabled = enabled;
    }
    if scaling.min_instances > scaling.max_instances {
        spinner.finish_and_clear();
        return Err(CliError::Config(format!(
            "Resulting minInstances ({}) exceeds maxInstances ({})",
            scaling.min_instances, scaling.max_instances
        )));
    }

    let body = serde_json::json!({ "scaling": scaling });
    let result = client
        .put::<ServerGroup, _>(&format!("/api/groups/{}", encoded_id), &body)
        .await;
    spinner.finish_and_clear();
    let updated = result?;

    if context.json_output() {
        print_json(&updated);
        return Ok(());
    }

    print_success(&format!(
        "Group '{}' scaled to {}-{} instances (autoscaling: {})",
        updated.name,
        updated.scaling.min_instances,
        updated.scaling.max_instances,
        if updated.scaling.enabled {
            "enabled"
        } else {
            "disabled"
        }
    ));
    Ok(())
}

pub async fn rollout(context: &CommandContext, args: &GroupRolloutArgs) -> Result<()> {
    let encoded_id = ApiClient::encode_path_segment(&args.id)?;
    let mode = args.mode.trim().to_ascii_lowercase();
    if mode != "full" && mode != "gradual" {
        return Err(CliError::Config(
            "--mode must be one of: full, gradual".to_string(),
        ));
    }

    let body = serde_json::json!({ "mode": mode });
    if context.dry_run() {
        print_dry_run(
            context,
            &format!("Would start {} rollout for server group {}", mode, args.id),
            &serde_json::json!({
                "dryRun": true,
                "command": "groups.rollout",
                "id": args.id,
                "mode": mode,
                "payload": body,
            }),
        );
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!(
            "Starting {} template rollout for group {}...",
            mode, args.id
        ),
    );

    let client = ApiClient::new(config);
    let result = client
        .post_raw(
            &format!("/api/groups/{}/template-rollout", encoded_id),
            &body,
        )
        .await;
    spinner.finish_and_clear();
    let (status, value) = result?;

    let is_success_envelope = value
        .get("success")
        .and_then(|entry| entry.as_bool())
        .unwrap_or(status.is_success());

    if !is_success_envelope {
        let error_code = value
            .get("error")
            .and_then(|err| err.get("code"))
            .and_then(|code| code.as_str())
            .unwrap_or_default();
        if status.as_u16() == 400 && error_code == "NO_DRIFT" {
            let message = value
                .get("error")
                .and_then(|err| err.get("message"))
                .and_then(|msg| msg.as_str())
                .unwrap_or("Group template is already up to date");
            if context.json_output() {
                print_json(&serde_json::json!({
                    "status": "up_to_date",
                    "code": "NO_DRIFT",
                    "groupId": args.id,
                    "mode": mode,
                    "message": message,
                }));
            } else {
                print_info(&format!("Group {}: {}", args.id, message));
            }
            return Ok(());
        }
        return Err(ApiClient::into_error_from_value(status, &value));
    }

    let data = value.get("data").cloned().unwrap_or(value);
    if context.json_output() {
        print_json(&data);
        return Ok(());
    }

    let needs_sync = data
        .get("needsSync")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if needs_sync {
        let sync_job_id = data
            .get("syncJobId")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown");
        print_info(&format!(
            "Template sync queued (job: {}); {} rollout for group {} will start automatically",
            sync_job_id, mode, args.id
        ));
        return Ok(());
    }

    let group_label = data
        .get("group")
        .and_then(|g| g.get("name"))
        .and_then(|n| n.as_str())
        .unwrap_or(&args.id);
    if let Some(job_id) = data
        .get("jobId")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
    {
        print_success(&format!(
            "Full template rollout queued for group '{}' (job: {})",
            group_label, job_id
        ));
    } else {
        print_success(&format!(
            "Gradual template rollout started for group '{}'",
            group_label
        ));
    }
    Ok(())
}

pub async fn delete(context: &CommandContext, id: &str, force: bool) -> Result<()> {
    let encoded_id = ApiClient::encode_path_segment(id)?;
    if context.dry_run() {
        print_dry_run(
            context,
            &format!("Would delete server group {}", id),
            &serde_json::json!({
                "dryRun": true,
                "command": "groups.delete",
                "id": id,
            }),
        );
        return Ok(());
    }

    if !confirm_destructive(
        context,
        force,
        format!("Are you sure you want to delete server group {}?", id),
    )? {
        print_info("Deletion cancelled");
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Deleting server group {}...", id),
    );

    let client = ApiClient::new(config);
    let result = client.delete(&format!("/api/groups/{}", encoded_id)).await;
    spinner.finish_and_clear();
    result?;

    if context.json_output() {
        print_json(&serde_json::json!({ "status": "ok", "action": "delete", "id": id }));
    } else {
        print_success(&format!("Server group {} deleted", id));
    }
    Ok(())
}

pub async fn drain(context: &CommandContext, id: &str, kick_message: Option<String>) -> Result<()> {
    let encoded_id = ApiClient::encode_path_segment(id)?;
    let trimmed_msg = kick_message
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    let body = match &trimmed_msg {
        Some(msg) => serde_json::json!({ "kickMessage": msg }),
        None => serde_json::json!({}),
    };

    if context.dry_run() {
        print_dry_run(
            context,
            &format!("Would start capacity drain for server group {}", id),
            &serde_json::json!({
                "dryRun": true,
                "command": "groups.drain",
                "id": id,
                "payload": body,
            }),
        );
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Starting capacity drain for group {}...", id),
    );
    let client = ApiClient::new(config);
    let result = client
        .post::<ServerGroup, _>(&format!("/api/groups/{}/drain-capacity", encoded_id), &body)
        .await;
    spinner.finish_and_clear();
    let group = result?;

    if context.json_output() {
        print_json(&group);
    } else {
        print_success(&format!(
            "Capacity drain started for server group '{}'",
            group.name
        ));
    }
    Ok(())
}

pub async fn drain_cancel(context: &CommandContext, id: &str) -> Result<()> {
    let encoded_id = ApiClient::encode_path_segment(id)?;
    if context.dry_run() {
        print_dry_run(
            context,
            &format!("Would cancel capacity drain for server group {}", id),
            &serde_json::json!({
                "dryRun": true,
                "command": "groups.drain-cancel",
                "id": id,
            }),
        );
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Cancelling capacity drain for group {}...", id),
    );
    let client = ApiClient::new(config);
    let result = client
        .post::<ServerGroup, _>(
            &format!("/api/groups/{}/drain-capacity/cancel", encoded_id),
            &serde_json::json!({}),
        )
        .await;
    spinner.finish_and_clear();
    let group = result?;

    if context.json_output() {
        print_json(&group);
    } else {
        print_success(&format!(
            "Capacity drain cancelled for server group '{}'",
            group.name
        ));
    }
    Ok(())
}

pub async fn rollout_cancel(context: &CommandContext, id: &str) -> Result<()> {
    let encoded_id = ApiClient::encode_path_segment(id)?;
    if context.dry_run() {
        print_dry_run(
            context,
            &format!("Would cancel template rollout for server group {}", id),
            &serde_json::json!({
                "dryRun": true,
                "command": "groups.rollout-cancel",
                "id": id,
            }),
        );
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Cancelling template rollout for group {}...", id),
    );
    let client = ApiClient::new(config);
    let result = client
        .post::<ServerGroup, _>(
            &format!("/api/groups/{}/template-rollout/cancel", encoded_id),
            &serde_json::json!({}),
        )
        .await;
    spinner.finish_and_clear();
    let group = result?;

    if context.json_output() {
        print_json(&group);
    } else {
        print_success(&format!(
            "Template rollout cancelled for server group '{}'",
            group.name
        ));
    }
    Ok(())
}

pub async fn heal_reset(context: &CommandContext, id: &str) -> Result<()> {
    let encoded_id = ApiClient::encode_path_segment(id)?;
    if context.dry_run() {
        print_dry_run(
            context,
            &format!("Would reset heal circuit breaker for server group {}", id),
            &serde_json::json!({
                "dryRun": true,
                "command": "groups.heal-reset",
                "id": id,
            }),
        );
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Resetting heal circuit breaker for group {}...", id),
    );
    let client = ApiClient::new(config);
    let result = client
        .post::<ServerGroup, _>(
            &format!("/api/groups/{}/heal-circuit/reset", encoded_id),
            &serde_json::json!({}),
        )
        .await;
    spinner.finish_and_clear();
    let group = result?;

    if context.json_output() {
        print_json(&group);
    } else {
        print_success(&format!(
            "Heal circuit breaker reset for server group '{}'",
            group.name
        ));
    }
    Ok(())
}

pub async fn release_servers(context: &CommandContext, id: &str) -> Result<()> {
    let encoded_id = ApiClient::encode_path_segment(id)?;
    if context.dry_run() {
        print_dry_run(
            context,
            &format!("Would release all servers from group {}", id),
            &serde_json::json!({
                "dryRun": true,
                "command": "groups.release-servers",
                "id": id,
            }),
        );
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Releasing servers from group {}...", id),
    );
    let client = ApiClient::new(config);
    let result = client
        .post::<serde_json::Value, _>(
            &format!("/api/groups/{}/release-servers", encoded_id),
            &serde_json::json!({}),
        )
        .await;
    spinner.finish_and_clear();
    let response = result?;

    if context.json_output() {
        print_json(&response);
    } else {
        let released = response
            .get("released")
            .and_then(|v| v.as_i64())
            .unwrap_or(0);
        print_success(&format!(
            "Released {} server(s) from group {}",
            released, id
        ));
    }
    Ok(())
}

#[cfg(test)]
#[path = "groups.tests.rs"]
mod tests;
