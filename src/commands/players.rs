use crate::api::ApiClient;
use crate::cli::{CommandContext, PlayersListArgs, PlayersTransferArgs};
use crate::error::{CliError, Result};
use crate::types::{
    NetworkPlayersResponse, PlayerKickRequest, PlayerKickResponse, PlayerTransferRequest,
    PlayerTransferResponse,
};
use crate::utils::{
    create_spinner, create_table, format_date, print_dry_run, print_info, print_json,
    print_section, print_success,
};
use colored::Colorize;
use prettytable::row;
use serde_json::json;

/// Returns true if `value` is a standard 36-char hyphenated UUID (`8-4-4-4-12` hex)
/// or a compact 32-char hexadecimal UUID.
pub(crate) fn is_uuid_like(value: &str) -> bool {
    let trimmed = value.trim();
    if trimmed.len() == 32 {
        return trimmed.bytes().all(|b| b.is_ascii_hexdigit());
    }
    if trimmed.len() == 36 {
        let bytes = trimmed.as_bytes();
        return bytes.iter().enumerate().all(|(idx, &b)| {
            if matches!(idx, 8 | 13 | 18 | 23) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        });
    }
    false
}

pub(crate) fn validate_player_identifier(raw: &str) -> Result<String> {
    if raw.chars().any(char::is_control) {
        return Err(CliError::Config(
            "Player identifier must not contain control characters".to_string(),
        ));
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(CliError::Config(
            "Player UUID or username cannot be empty".to_string(),
        ));
    }
    Ok(trimmed.to_string())
}

pub(crate) fn build_players_list_endpoint(args: &PlayersListArgs) -> Result<String> {
    let mut params = Vec::new();
    if let Some(server) = args
        .server
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
    {
        params.push(("serverId", server.to_string()));
    }
    if let Some(group) = args
        .group
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
    {
        params.push(("groupId", group.to_string()));
    }
    if let Some(search) = args
        .search
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
    {
        params.push(("search", search.to_string()));
    }
    if params.is_empty() {
        Ok("/api/players".to_string())
    } else {
        ApiClient::build_query_path("/api/players", &params)
    }
}

pub(crate) async fn resolve_player_uuid(
    client: &ApiClient,
    identifier: &str,
) -> Result<(String, Option<String>)> {
    let cleaned = validate_player_identifier(identifier)?;
    if is_uuid_like(&cleaned) {
        let _ = ApiClient::encode_path_segment(&cleaned)?;
        return Ok((cleaned, None));
    }

    let endpoint = ApiClient::build_query_path("/api/players", &[("search", cleaned.clone())])?;
    let response: NetworkPlayersResponse = client.get(&endpoint).await?;

    let exact_matches: Vec<_> = response
        .players
        .iter()
        .filter(|p| p.username.eq_ignore_ascii_case(&cleaned))
        .collect();

    match exact_matches.as_slice() {
        [single] => {
            let _ = ApiClient::encode_path_segment(&single.uuid)?;
            Ok((single.uuid.clone(), Some(single.username.clone())))
        }
        [] => Err(CliError::NotFound(format!(
            "Online player '{}' not found",
            cleaned
        ))),
        _ => Err(CliError::Config(format!(
            "Multiple online players match '{}'; specify the player UUID instead",
            cleaned
        ))),
    }
}

pub async fn list(context: &CommandContext, args: &PlayersListArgs) -> Result<()> {
    let endpoint = build_players_list_endpoint(args)?;
    let config = context.require_auth()?;
    let spinner = create_spinner(context.spinner_enabled(), "Fetching online players...");
    let client = ApiClient::new(config);
    let result: Result<NetworkPlayersResponse> = client.get(&endpoint).await;
    spinner.finish_and_clear();
    let response = result?;

    if context.json_output() {
        print_json(&response);
        return Ok(());
    }

    if response.players.is_empty() {
        print_info("No online players found");
        return Ok(());
    }

    let count = response.players.len();
    let total = response.total.max(count);
    print_section(&format!("Online Players ({})", total));

    let mut table = create_table();
    table.set_titles(row![
        "Username".cyan(),
        "UUID".cyan(),
        "Server".cyan(),
        "Group".cyan(),
        "Proxy".cyan(),
        "Ping".cyan(),
        "Connected".cyan(),
    ]);

    for player in &response.players {
        let username = if player.username.is_empty() {
            "-".to_string()
        } else {
            player.username.clone()
        };
        let server_label = player
            .server_name
            .as_deref()
            .filter(|v| !v.is_empty())
            .or(player.server_id.as_deref().filter(|v| !v.is_empty()))
            .unwrap_or("-");
        let group_label = player
            .group_name
            .as_deref()
            .filter(|v| !v.is_empty())
            .or(player.group_id.as_deref().filter(|v| !v.is_empty()))
            .unwrap_or("-");
        let proxy_label = player
            .proxy_server_name
            .as_deref()
            .filter(|v| !v.is_empty())
            .or(player.proxy_server_id.as_deref().filter(|v| !v.is_empty()))
            .unwrap_or("-");
        let ping_label = match player.ping_ms {
            Some(ms) if ms >= 0 => format!("{} ms", ms),
            _ => "-".bright_black().to_string(),
        };
        let connected_label = player
            .connected_at
            .as_deref()
            .filter(|v| !v.is_empty())
            .map(format_date)
            .unwrap_or_else(|| "-".bright_black().to_string());

        table.add_row(row![
            username,
            player.uuid.bright_black(),
            server_label,
            group_label,
            proxy_label,
            ping_label,
            connected_label,
        ]);
    }
    table.printstd();
    Ok(())
}

pub async fn transfer(context: &CommandContext, args: &PlayersTransferArgs) -> Result<()> {
    let player_id = validate_player_identifier(&args.player)?;

    let target_server = args.server.as_deref().map(str::trim).map(str::to_string);
    let target_group = args.group.as_deref().map(str::trim).map(str::to_string);

    if target_server.as_deref().is_some_and(str::is_empty)
        || target_group.as_deref().is_some_and(str::is_empty)
    {
        return Err(CliError::Config(
            "Transfer target (--server or --group) cannot be empty".to_string(),
        ));
    }

    match (&target_server, &target_group) {
        (None, None) => {
            return Err(CliError::Config(
                "Specify a transfer target: either --server <id> or --group <id>".to_string(),
            ));
        }
        (Some(_), Some(_)) => {
            return Err(CliError::Config(
                "Specify only one transfer target: either --server <id> or --group <id>"
                    .to_string(),
            ));
        }
        _ => {}
    }

    let request = PlayerTransferRequest {
        target_server_id: target_server.clone(),
        target_group_id: target_group.clone(),
    };

    if context.dry_run() {
        let target_desc = target_server
            .as_deref()
            .map(|id| format!("server {}", id))
            .or_else(|| target_group.as_deref().map(|id| format!("group {}", id)))
            .unwrap_or_else(|| "target".to_string());
        print_dry_run(
            context,
            &format!("Would transfer player {} to {}", player_id, target_desc),
            &json!({
                "dryRun": true,
                "command": "players.transfer",
                "player": player_id,
                "payload": request,
            }),
        );
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Transferring player {}...", player_id),
    );
    let client = ApiClient::new(config);

    let (uuid, resolved_name) = match resolve_player_uuid(&client, &player_id).await {
        Ok(resolved) => resolved,
        Err(err) => {
            spinner.finish_and_clear();
            return Err(err);
        }
    };
    let encoded_uuid = match ApiClient::encode_path_segment(&uuid) {
        Ok(val) => val,
        Err(err) => {
            spinner.finish_and_clear();
            return Err(err);
        }
    };

    let result: Result<PlayerTransferResponse> = client
        .post(&format!("/api/players/{}/transfer", encoded_uuid), &request)
        .await;
    spinner.finish_and_clear();
    let response = result?;

    if context.json_output() {
        print_json(&response);
    } else {
        let display_player = match resolved_name {
            Some(name) => format!("{} ({})", name, uuid),
            None => uuid,
        };
        let target_label = response
            .target
            .as_deref()
            .filter(|v| !v.is_empty())
            .or(target_server.as_deref())
            .or(target_group.as_deref())
            .unwrap_or("target");
        print_success(&format!(
            "Transferred player {} to {}",
            display_player, target_label
        ));
    }
    Ok(())
}

pub async fn kick(context: &CommandContext, player: &str, reason: Option<String>) -> Result<()> {
    let player_id = validate_player_identifier(player)?;
    let trimmed_reason = reason
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_string);

    let request = PlayerKickRequest {
        reason: trimmed_reason.clone(),
    };

    if context.dry_run() {
        print_dry_run(
            context,
            &format!("Would kick player {}", player_id),
            &json!({
                "dryRun": true,
                "command": "players.kick",
                "player": player_id,
                "reason": trimmed_reason,
            }),
        );
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Kicking player {}...", player_id),
    );
    let client = ApiClient::new(config);

    let (uuid, resolved_name) = match resolve_player_uuid(&client, &player_id).await {
        Ok(resolved) => resolved,
        Err(err) => {
            spinner.finish_and_clear();
            return Err(err);
        }
    };
    let encoded_uuid = match ApiClient::encode_path_segment(&uuid) {
        Ok(val) => val,
        Err(err) => {
            spinner.finish_and_clear();
            return Err(err);
        }
    };

    let result: Result<PlayerKickResponse> = client
        .post(&format!("/api/players/{}/kick", encoded_uuid), &request)
        .await;
    spinner.finish_and_clear();
    let response = result?;

    if context.json_output() {
        print_json(&response);
    } else {
        let display_player = match resolved_name {
            Some(name) => format!("{} ({})", name, uuid),
            None => uuid,
        };
        print_success(&format!("Kicked player {}", display_player));
    }
    Ok(())
}

#[cfg(test)]
#[path = "players.tests.rs"]
mod tests;
