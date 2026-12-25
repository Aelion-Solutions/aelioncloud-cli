use crate::api::ApiClient;
use crate::cli::{AeroTransferArgs, CommandContext};
use crate::error::{CliError, Result};
use crate::types::{
    AeroPlayersResponse, AeroRotateTokensResponse, AeroTransferRequest, AeroTransferResponse,
};
use crate::utils::{create_spinner, print_info, print_json, print_section, print_success};
use colored::Colorize;
use prettytable::{row, Table};
use reqwest::Url;
use serde_json::{json, Value};

fn encode_path_segment(label: &str, value: &str) -> Result<String> {
    if value.trim().is_empty() {
        return Err(CliError::Config(format!("{} cannot be empty", label)));
    }
    if value.chars().any(char::is_control) {
        return Err(CliError::Config(format!(
            "Invalid {}: contains control characters",
            label
        )));
    }
    if value.contains('/')
        || value.contains('\\')
        || value == "."
        || value == ".."
        || value.contains("..")
    {
        return Err(CliError::Config(format!(
            "Invalid {}: must not contain path separators or traversal segments",
            label
        )));
    }

    let mut url = Url::parse("http://aelion.local/")
        .map_err(|err| CliError::Config(format!("Failed to encode {}: {}", label, err)))?;
    url.path_segments_mut()
        .map_err(|_| CliError::Config(format!("Failed to encode {}", label)))?
        .push(value);
    Ok(url.path().trim_start_matches('/').to_string())
}

fn validate_player_uuid(uuid: &str) -> Result<()> {
    if uuid.trim().is_empty() || uuid.chars().any(char::is_control) {
        return Err(CliError::Config(
            "Player UUID must not be empty or contain control characters".to_string(),
        ));
    }
    Ok(())
}

pub async fn players(context: &CommandContext, server_id: &str) -> Result<()> {
    let encoded = encode_path_segment("server ID", server_id)?;
    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Fetching Aero players on {}...", server_id),
    );
    let client = ApiClient::new(config);
    let result: Result<AeroPlayersResponse> = client
        .get(&format!("/api/servers/{}/aero/players", encoded))
        .await;
    spinner.finish_and_clear();
    let response = result?;

    if context.json_output() {
        print_json(&response);
        return Ok(());
    }

    if response.players.is_empty() {
        print_info("No players online");
        return Ok(());
    }

    print_section(&format!(
        "Aero Players on {} ({})",
        server_id,
        response.players.len()
    ));
    let mut table = Table::new();
    table.add_row(row!["Name".cyan(), "UUID".cyan()]);
    for player in response.players {
        table.add_row(row![player.name, player.uuid]);
    }
    table.printstd();
    Ok(())
}

pub async fn kick(
    context: &CommandContext,
    server_id: &str,
    uuid: &str,
    message: Option<String>,
) -> Result<()> {
    let encoded = encode_path_segment("server ID", server_id)?;
    validate_player_uuid(uuid)?;

    let body = json!({
        "uuid": uuid,
        "message": message.clone().unwrap_or_default(),
    });

    if context.dry_run() {
        print_json(&json!({
            "dryRun": true,
            "command": "aero.kick",
            "serverId": server_id,
            "uuid": uuid,
            "message": message,
        }));
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Kicking {} from {}...", uuid, server_id),
    );
    let client = ApiClient::new(config);
    let result: Result<Value> = client
        .post(
            &format!("/api/servers/{}/aero/players/kick", encoded),
            &body,
        )
        .await;
    spinner.finish_and_clear();
    let result = result?;

    if context.json_output() {
        print_json(&result);
    } else {
        print_success(&format!("Kicked player {} from {}", uuid, server_id));
    }
    Ok(())
}

pub async fn transfer(context: &CommandContext, args: &AeroTransferArgs) -> Result<()> {
    let encoded = encode_path_segment("server ID", &args.server_id)?;
    validate_player_uuid(&args.uuid)?;

    let targets = [
        args.proxy_server.as_deref(),
        args.server.as_deref(),
        args.server_name.as_deref(),
        args.group.as_deref(),
        args.group_name.as_deref(),
    ];
    if targets.iter().flatten().any(|v| v.trim().is_empty()) {
        return Err(CliError::Config(
            "Transfer target value cannot be empty".to_string(),
        ));
    }
    let target_count = targets.iter().filter(|t| t.is_some()).count();
    if target_count == 0 {
        return Err(CliError::Config(
            "Specify one transfer target: --proxy-server, --server, --server-name, --group, or --group-name."
                .to_string(),
        ));
    }
    if target_count > 1 {
        return Err(CliError::Config(
            "Specify only one transfer target (--proxy-server, --server, --server-name, --group, or --group-name)."
                .to_string(),
        ));
    }

    let body = AeroTransferRequest {
        uuid: args.uuid.clone(),
        proxy_server_name: args.proxy_server.clone(),
        server_id: args.server.clone(),
        server_name: args.server_name.clone(),
        group_id: args.group.clone(),
        group_name: args.group_name.clone(),
    };

    if context.dry_run() {
        print_json(&json!({
            "dryRun": true,
            "command": "aero.transfer",
            "serverId": args.server_id,
            "payload": body,
        }));
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Transferring {} on {}...", args.uuid, args.server_id),
    );
    let client = ApiClient::new(config);
    let result: Result<AeroTransferResponse> = client
        .post(
            &format!("/api/servers/{}/aero/players/transfer", encoded),
            &body,
        )
        .await;
    spinner.finish_and_clear();
    let result = result?;

    if context.json_output() {
        print_json(&result);
    } else {
        let target = result
            .proxy_server_name
            .unwrap_or_else(|| "target".to_string());
        print_success(&format!("Transferred player {} to {}", args.uuid, target));
    }
    Ok(())
}

pub async fn rotate_tokens(context: &CommandContext, server_id: &str) -> Result<()> {
    let encoded = encode_path_segment("server ID", server_id)?;

    if context.dry_run() {
        print_json(&json!({
            "dryRun": true,
            "command": "aero.rotate_tokens",
            "serverId": server_id,
        }));
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Rotating Aero tokens for {}...", server_id),
    );
    let client = ApiClient::new(config);
    let result: Result<AeroRotateTokensResponse> = client
        .post(
            &format!("/api/servers/{}/aero/rotate-tokens", encoded),
            &json!({}),
        )
        .await;
    spinner.finish_and_clear();
    let result = result?;

    if context.json_output() {
        print_json(&result);
    } else if result.rotated {
        let prefix = result.prefix.unwrap_or_else(|| "-".to_string());
        let port = result
            .control_port
            .map(|p| p.to_string())
            .unwrap_or_else(|| "-".to_string());
        print_success(&format!(
            "Rotated Aero tokens for {} (prefix={}, controlPort={})",
            server_id, prefix, port
        ));
    } else {
        print_info(&format!("No Aero tokens rotated for {}", server_id));
    }
    Ok(())
}

#[cfg(test)]
#[path = "aero.tests.rs"]
mod tests;
