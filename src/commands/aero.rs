use crate::api::ApiClient;
use crate::cli::{AeroTransferArgs, CommandContext};
use crate::error::{CliError, Result};
use crate::types::{
    AeroPlayersResponse, AeroRotateTokensResponse, AeroTransferRequest, AeroTransferResponse,
};
use crate::utils::{create_spinner, print_info, print_json, print_section, print_success};
use colored::Colorize;
use prettytable::{row, Table};
use serde_json::{json, Value};

pub async fn players(context: &CommandContext, server_id: &str) -> Result<()> {
    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Fetching Aero players on {}...", server_id),
    );
    let client = ApiClient::new(config);
    let encoded = ApiClient::encode_path_segments(server_id);
    let response: AeroPlayersResponse = client
        .get(&format!("/api/servers/{}/aero/players", encoded))
        .await?;
    spinner.finish_and_clear();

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
    let encoded = ApiClient::encode_path_segments(server_id);
    let result: Value = client
        .post(
            &format!("/api/servers/{}/aero/players/kick", encoded),
            &body,
        )
        .await?;
    spinner.finish_and_clear();

    if context.json_output() {
        print_json(&result);
    } else {
        print_success(&format!("Kicked player {} from {}", uuid, server_id));
    }
    Ok(())
}

pub async fn transfer(context: &CommandContext, args: &AeroTransferArgs) -> Result<()> {
    let has_target = args.proxy_server.is_some()
        || args.server.is_some()
        || args.server_name.is_some()
        || args.group.is_some()
        || args.group_name.is_some();
    if !has_target {
        return Err(CliError::Config(
            "Specify one transfer target: --proxy-server, --server, --server-name, --group, or --group-name."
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
    let encoded = ApiClient::encode_path_segments(&args.server_id);
    let result: AeroTransferResponse = client
        .post(
            &format!("/api/servers/{}/aero/players/transfer", encoded),
            &body,
        )
        .await?;
    spinner.finish_and_clear();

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
    let encoded = ApiClient::encode_path_segments(server_id);
    let result: AeroRotateTokensResponse = client
        .post(
            &format!("/api/servers/{}/aero/rotate-tokens", encoded),
            &json!({}),
        )
        .await?;
    spinner.finish_and_clear();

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
