use crate::api::ApiClient;
use crate::cli::{BackupCreateArgs, BackupRestoreArgs, CommandContext};
use crate::error::{CliError, Result};
use crate::types::ServerBackup;
use crate::utils::{
    create_spinner, format_bytes, format_date, format_status, print_info, print_json,
    print_section, print_success, truncate,
};
use colored::Colorize;
use dialoguer::Confirm;
use prettytable::{row, Table};
use reqwest::Url;
use serde_json::Value;
use std::fs;
use std::io::Write;
use std::path::Path;
use tempfile::NamedTempFile;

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

fn write_export_atomically(path: &Path, content: &str) -> Result<()> {
    let parent = match path.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir,
        _ => Path::new("."),
    };
    fs::create_dir_all(parent)?;

    let mut staged = NamedTempFile::new_in(parent)?;
    staged.write_all(content.as_bytes())?;
    staged.flush()?;
    staged.as_file().sync_all()?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(staged.path(), fs::Permissions::from_mode(0o600))?;
    }

    staged.persist(path).map_err(|err| {
        CliError::Config(format!(
            "Failed to write panel backup export to '{}': {}",
            path.display(),
            err.error
        ))
    })?;
    Ok(())
}

pub async fn list(context: &CommandContext, server_id: &str) -> Result<()> {
    let encoded_server = encode_path_segment("server ID", server_id)?;
    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Fetching backups for server {}...", server_id),
    );

    let client = ApiClient::new(config);
    let result: Result<Vec<ServerBackup>> = client
        .get(&format!("/api/servers/{}/backups", encoded_server))
        .await;
    spinner.finish_and_clear();
    let backups = result?;

    if context.json_output() {
        print_json(&backups);
        return Ok(());
    }

    if backups.is_empty() {
        print_info("No backups found");
        return Ok(());
    }

    print_section(&format!("Backups for {} ({})", server_id, backups.len()));

    let mut table = Table::new();
    table.add_row(row![
        "Snapshot ID".cyan(),
        "Status".cyan(),
        "Size".cyan(),
        "Compressed".cyan(),
        "Created".cyan(),
    ]);

    for backup in backups {
        let snap_id = backup.snapshot_id.as_deref().unwrap_or(&backup.id);
        table.add_row(row![
            truncate(snap_id, 24),
            format_status(backup.status.as_deref().unwrap_or("completed")),
            backup
                .size
                .map(format_bytes)
                .unwrap_or_else(|| "N/A".bright_black().to_string()),
            if backup.compressed { "yes" } else { "no" },
            backup
                .timestamp
                .as_deref()
                .or(backup.created_at.as_deref())
                .map(format_date)
                .unwrap_or_else(|| "N/A".bright_black().to_string()),
        ]);
    }

    table.printstd();
    Ok(())
}

pub async fn create(context: &CommandContext, args: &BackupCreateArgs) -> Result<()> {
    let encoded_server = encode_path_segment("server ID", &args.server)?;
    let body = serde_json::json!({
        "options": {
            "includeWorlds": !args.no_worlds,
            "includeLogs": args.include_logs,
            "includeCache": args.include_cache,
            "compress": !args.no_compress,
        }
    });

    if context.dry_run() {
        print_json(&serde_json::json!({
            "dryRun": true,
            "command": "backups.create",
            "serverId": args.server,
            "payload": body,
        }));
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Creating backup for server {}...", args.server),
    );

    let client = ApiClient::new(config);
    let result: Result<Value> = client
        .post(&format!("/api/servers/{}/backups", encoded_server), &body)
        .await;
    spinner.finish_and_clear();
    let result = result?;

    if context.json_output() {
        print_json(&result);
        return Ok(());
    }

    let snapshot_id = result
        .get("id")
        .and_then(|v| v.as_str())
        .unwrap_or("created");
    print_success(&format!(
        "Backup created for server {} ({})",
        args.server, snapshot_id
    ));
    Ok(())
}

pub async fn restore(context: &CommandContext, args: &BackupRestoreArgs) -> Result<()> {
    let encoded_server = encode_path_segment("server ID", &args.server)?;
    let encoded_snapshot = encode_path_segment("snapshot ID", &args.snapshot_id)?;
    let body = serde_json::json!({
        "options": {
            "createSnapshot": !args.no_pre_snapshot,
            "autoStart": !args.no_auto_start,
        }
    });

    if context.dry_run() {
        print_json(&serde_json::json!({
            "dryRun": true,
            "command": "backups.restore",
            "serverId": args.server,
            "snapshotId": args.snapshot_id,
            "payload": body,
        }));
        return Ok(());
    }

    if !args.force && !context.skip_confirmations() {
        let confirmed = Confirm::new()
            .with_prompt(format!(
                "Restore snapshot {} onto server {}?",
                args.snapshot_id, args.server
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
        format!(
            "Restoring snapshot {} onto server {}...",
            args.snapshot_id, args.server
        ),
    );

    let client = ApiClient::new(config);
    let result: Result<Value> = client
        .post(
            &format!(
                "/api/servers/{}/backups/{}/restore",
                encoded_server, encoded_snapshot
            ),
            &body,
        )
        .await;
    spinner.finish_and_clear();
    let _result = result?;

    if context.json_output() {
        print_json(&serde_json::json!({
            "status": "ok",
            "action": "restore",
            "serverId": args.server,
            "snapshotId": args.snapshot_id,
        }));
    } else {
        print_success(&format!(
            "Snapshot {} restored onto server {}",
            args.snapshot_id, args.server
        ));
    }
    Ok(())
}

pub async fn delete(
    context: &CommandContext,
    server_id: &str,
    snapshot_id: &str,
    force: bool,
) -> Result<()> {
    let encoded_server = encode_path_segment("server ID", server_id)?;
    let encoded_snapshot = encode_path_segment("snapshot ID", snapshot_id)?;

    if context.dry_run() {
        print_json(&serde_json::json!({
            "dryRun": true,
            "command": "backups.delete",
            "serverId": server_id,
            "snapshotId": snapshot_id,
        }));
        return Ok(());
    }

    if !force && !context.skip_confirmations() {
        let confirmed = Confirm::new()
            .with_prompt(format!(
                "Delete snapshot {} from server {}?",
                snapshot_id, server_id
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
        format!("Deleting snapshot {}...", snapshot_id),
    );

    let client = ApiClient::new(config);
    let result = client
        .delete(&format!(
            "/api/servers/{}/backups/{}",
            encoded_server, encoded_snapshot
        ))
        .await;
    spinner.finish_and_clear();
    result?;

    if context.json_output() {
        print_json(&serde_json::json!({
            "status": "ok",
            "action": "delete",
            "serverId": server_id,
            "snapshotId": snapshot_id,
        }));
    } else {
        print_success(&format!(
            "Snapshot {} deleted from server {}",
            snapshot_id, server_id
        ));
    }
    Ok(())
}

pub async fn panel_export(context: &CommandContext, output: Option<&Path>) -> Result<()> {
    let config = context.require_auth()?;
    let spinner = create_spinner(context.spinner_enabled(), "Exporting full panel backup...");

    let client = ApiClient::new(config);
    let result: Result<Value> = client.get("/api/backup/full").await;
    spinner.finish_and_clear();
    let data = result?;

    if let Some(path) = output {
        let serialized = serde_json::to_string_pretty(&data)?;
        write_export_atomically(path, &serialized)?;
        if context.json_output() {
            print_json(&serde_json::json!({
                "status": "ok",
                "output": path.display().to_string(),
            }));
        } else {
            print_success(&format!("Panel backup exported to {}", path.display()));
        }
        return Ok(());
    }

    print_json(&data);
    Ok(())
}

#[cfg(test)]
#[path = "backups.tests.rs"]
mod tests;
