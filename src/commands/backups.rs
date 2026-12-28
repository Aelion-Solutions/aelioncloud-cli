use crate::api::{ApiClient, DEFAULT_MAX_DOWNLOAD_BYTES, MAX_PANEL_EXPORT_BYTES};
use crate::cli::{BackupCreateArgs, BackupDownloadArgs, BackupRestoreArgs, CommandContext};
use crate::error::{CliError, Result};
use crate::types::ServerBackup;
use crate::utils::{
    confirm_destructive, create_spinner, create_table, format_bytes, format_date, format_status,
    print_dry_run, print_info, print_json, print_section, print_success,
};
use colored::Colorize;
use prettytable::row;
use reqwest::StatusCode;
use serde::de::{DeserializeSeed, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde_json::ser::{Formatter, PrettyFormatter};
use serde_json::Value;
use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Seek, SeekFrom, Write};
use std::path::Path;
use tempfile::{NamedTempFile, TempDir};

struct StreamPrettySeed<'a, W: Write> {
    writer: &'a mut W,
    formatter: &'a mut PrettyFormatter<'static>,
}

struct SeqElemSeed<'a, W: Write> {
    writer: &'a mut W,
    formatter: &'a mut PrettyFormatter<'static>,
    first: &'a mut bool,
}

impl<'de, W: Write> DeserializeSeed<'de> for SeqElemSeed<'_, W> {
    type Value = ();

    fn deserialize<D>(self, deserializer: D) -> std::result::Result<(), D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        self.formatter
            .begin_array_value(self.writer, *self.first)
            .map_err(serde::de::Error::custom)?;
        *self.first = false;
        StreamPrettySeed {
            writer: self.writer,
            formatter: self.formatter,
        }
        .deserialize(deserializer)
    }
}

impl<'de, W: Write> DeserializeSeed<'de> for StreamPrettySeed<'_, W> {
    type Value = ();

    fn deserialize<D>(self, deserializer: D) -> std::result::Result<(), D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        deserializer.deserialize_any(self)
    }
}

impl<'de, W: Write> Visitor<'de> for StreamPrettySeed<'_, W> {
    type Value = ();

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("valid JSON value")
    }

    fn visit_bool<E: serde::de::Error>(self, v: bool) -> std::result::Result<(), E> {
        self.formatter.write_bool(self.writer, v).map_err(E::custom)
    }

    fn visit_i64<E: serde::de::Error>(self, v: i64) -> std::result::Result<(), E> {
        self.formatter.write_i64(self.writer, v).map_err(E::custom)
    }

    fn visit_u64<E: serde::de::Error>(self, v: u64) -> std::result::Result<(), E> {
        self.formatter.write_u64(self.writer, v).map_err(E::custom)
    }

    fn visit_f64<E: serde::de::Error>(self, v: f64) -> std::result::Result<(), E> {
        self.formatter.write_f64(self.writer, v).map_err(E::custom)
    }

    fn visit_str<E: serde::de::Error>(self, v: &str) -> std::result::Result<(), E> {
        serde_json::to_writer(&mut *self.writer, v).map_err(E::custom)
    }

    fn visit_unit<E: serde::de::Error>(self) -> std::result::Result<(), E> {
        self.formatter.write_null(self.writer).map_err(E::custom)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> std::result::Result<(), A::Error> {
        self.formatter
            .begin_array(self.writer)
            .map_err(serde::de::Error::custom)?;
        let mut first = true;
        while seq
            .next_element_seed(SeqElemSeed {
                writer: self.writer,
                formatter: self.formatter,
                first: &mut first,
            })?
            .is_some()
        {
            self.formatter
                .end_array_value(self.writer)
                .map_err(serde::de::Error::custom)?;
        }
        self.formatter
            .end_array(self.writer)
            .map_err(serde::de::Error::custom)
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> std::result::Result<(), A::Error> {
        self.formatter
            .begin_object(self.writer)
            .map_err(serde::de::Error::custom)?;
        let mut first = true;
        while let Some(key) = map.next_key::<String>()? {
            self.formatter
                .begin_object_key(self.writer, first)
                .map_err(serde::de::Error::custom)?;
            first = false;
            serde_json::to_writer(&mut *self.writer, &key).map_err(serde::de::Error::custom)?;
            self.formatter
                .end_object_key(self.writer)
                .map_err(serde::de::Error::custom)?;
            self.formatter
                .begin_object_value(self.writer)
                .map_err(serde::de::Error::custom)?;
            map.next_value_seed(StreamPrettySeed {
                writer: self.writer,
                formatter: self.formatter,
            })?;
            self.formatter
                .end_object_value(self.writer)
                .map_err(serde::de::Error::custom)?;
        }
        self.formatter
            .end_object(self.writer)
            .map_err(serde::de::Error::custom)
    }
}

struct EnvelopeOutcome {
    success: Option<bool>,
    saw_data: bool,
    error: Option<Value>,
    message: Option<String>,
}

struct EnvelopeUnwrapSeed<'a, W: Write> {
    writer: &'a mut W,
}

impl<'de, W: Write> DeserializeSeed<'de> for EnvelopeUnwrapSeed<'_, W> {
    type Value = EnvelopeOutcome;

    fn deserialize<D>(self, deserializer: D) -> std::result::Result<Self::Value, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        deserializer.deserialize_map(self)
    }
}

impl<'de, W: Write> Visitor<'de> for EnvelopeUnwrapSeed<'_, W> {
    type Value = EnvelopeOutcome;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("JSON object")
    }

    fn visit_map<A: MapAccess<'de>>(
        self,
        mut map: A,
    ) -> std::result::Result<Self::Value, A::Error> {
        let mut outcome = EnvelopeOutcome {
            success: None,
            saw_data: false,
            error: None,
            message: None,
        };
        let mut formatter = PrettyFormatter::new();

        while let Some(key) = map.next_key::<String>()? {
            match key.as_str() {
                "success" => {
                    outcome.success = Some(map.next_value::<bool>()?);
                }
                "data" => {
                    outcome.saw_data = true;
                    map.next_value_seed(StreamPrettySeed {
                        writer: self.writer,
                        formatter: &mut formatter,
                    })?;
                }
                "error" => {
                    outcome.error = Some(map.next_value::<Value>()?);
                }
                "message" => {
                    outcome.message = map.next_value::<Option<String>>()?;
                }
                _ => {
                    let _ = map.next_value::<IgnoredAny>()?;
                }
            }
        }

        Ok(outcome)
    }
}

fn stream_format_backup_file(raw_file: &mut File, out_file: &mut File) -> Result<()> {
    raw_file.seek(SeekFrom::Start(0))?;
    let outcome = {
        let reader = BufReader::new(&mut *raw_file);
        let mut writer = BufWriter::new(&mut *out_file);
        let mut de = serde_json::Deserializer::from_reader(reader);
        let outcome = EnvelopeUnwrapSeed {
            writer: &mut writer,
        }
        .deserialize(&mut de)
        .map_err(|err| CliError::Api(format!("Failed to parse panel backup JSON: {}", err)))?;
        de.end()
            .map_err(|err| CliError::Api(format!("Failed to parse panel backup JSON: {}", err)))?;
        writer.flush()?;
        outcome
    };

    match outcome.success {
        Some(true) => {
            if !outcome.saw_data {
                out_file.write_all(b"null")?;
            }
            out_file.flush()?;
            Ok(())
        }
        Some(false) => {
            let mut err_obj = serde_json::Map::new();
            err_obj.insert("success".to_string(), Value::Bool(false));
            if let Some(error) = outcome.error {
                err_obj.insert("error".to_string(), error);
            }
            if let Some(message) = outcome.message {
                err_obj.insert("message".to_string(), Value::String(message));
            }
            Err(ApiClient::into_error_from_value(
                StatusCode::OK,
                &Value::Object(err_obj),
            ))
        }
        None => {
            out_file.seek(SeekFrom::Start(0))?;
            out_file.set_len(0)?;
            raw_file.seek(SeekFrom::Start(0))?;
            let reader = BufReader::new(&mut *raw_file);
            let mut writer = BufWriter::new(&mut *out_file);
            let mut formatter = PrettyFormatter::new();
            let mut de = serde_json::Deserializer::from_reader(reader);
            StreamPrettySeed {
                writer: &mut writer,
                formatter: &mut formatter,
            }
            .deserialize(&mut de)
            .map_err(|err| CliError::Api(format!("Failed to parse panel backup JSON: {}", err)))?;
            de.end().map_err(|err| {
                CliError::Api(format!("Failed to parse panel backup JSON: {}", err))
            })?;
            writer.flush()?;
            Ok(())
        }
    }
}

fn create_private_backup_tempdir() -> Result<TempDir> {
    let dir = tempfile::Builder::new().prefix("aecli-backup-").tempdir()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700))?;
    }
    Ok(dir)
}

fn validate_export_destination(path: &Path) -> Result<()> {
    if path.as_os_str().is_empty() {
        return Err(CliError::Config(
            "Panel backup export path cannot be empty".to_string(),
        ));
    }
    if let Ok(meta) = fs::symlink_metadata(path) {
        if meta.file_type().is_symlink() {
            return Err(CliError::Config(format!(
                "Refusing to write panel backup export through symlink: {}",
                path.display()
            )));
        }
        if meta.is_dir() {
            return Err(CliError::Config(format!(
                "Panel backup export destination is a directory: {}",
                path.display()
            )));
        }
    }
    Ok(())
}

pub async fn list(context: &CommandContext, server_id: &str) -> Result<()> {
    let encoded_server = ApiClient::encode_path_segment(server_id)?;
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

    let mut table = create_table();
    table.set_titles(row![
        "Snapshot ID".cyan(),
        "Status".cyan(),
        "Size".cyan(),
        "Compressed".cyan(),
        "Created".cyan(),
    ]);

    for backup in backups {
        let snap_id = backup.snapshot_id.as_deref().unwrap_or(&backup.id);
        table.add_row(row![
            snap_id,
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
    let encoded_server = ApiClient::encode_path_segment(&args.server)?;
    let body = serde_json::json!({
        "options": {
            "includeWorlds": !args.no_worlds,
            "includeLogs": args.include_logs,
            "includeCache": args.include_cache,
            "compress": !args.no_compress,
        }
    });

    if context.dry_run() {
        print_dry_run(
            context,
            &format!("Would create backup snapshot for server {}", args.server),
            &serde_json::json!({
                "dryRun": true,
                "command": "backups.create",
                "serverId": args.server,
                "payload": body,
            }),
        );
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
    let encoded_server = ApiClient::encode_path_segment(&args.server)?;
    let encoded_snapshot = ApiClient::encode_path_segment(&args.snapshot_id)?;
    let body = serde_json::json!({
        "options": {
            "createSnapshot": !args.no_pre_snapshot,
            "autoStart": !args.no_auto_start,
        }
    });

    if context.dry_run() {
        print_dry_run(
            context,
            &format!(
                "Would restore snapshot {} onto server {}",
                args.snapshot_id, args.server
            ),
            &serde_json::json!({
                "dryRun": true,
                "command": "backups.restore",
                "serverId": args.server,
                "snapshotId": args.snapshot_id,
                "payload": body,
            }),
        );
        return Ok(());
    }

    if !confirm_destructive(
        context,
        args.force,
        format!(
            "Restore snapshot {} onto server {}?",
            args.snapshot_id, args.server
        ),
    )? {
        print_info("Restore cancelled");
        return Ok(());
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

pub async fn download(context: &CommandContext, args: &BackupDownloadArgs) -> Result<()> {
    download_with_limit(context, args, DEFAULT_MAX_DOWNLOAD_BYTES).await
}

pub(crate) async fn download_with_limit(
    context: &CommandContext,
    args: &BackupDownloadArgs,
    max_bytes: u64,
) -> Result<()> {
    let encoded_server = ApiClient::encode_path_segment(&args.server)?;
    let encoded_snapshot = ApiClient::encode_path_segment(&args.snapshot_id)?;
    validate_export_destination(&args.output)?;

    if context.dry_run() {
        print_dry_run(
            context,
            &format!(
                "Would download snapshot {} from server {} to {}",
                args.snapshot_id,
                args.server,
                args.output.display()
            ),
            &serde_json::json!({
                "dryRun": true,
                "command": "backups.download",
                "serverId": args.server,
                "snapshotId": args.snapshot_id,
                "output": args.output.display().to_string(),
            }),
        );
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!(
            "Downloading snapshot {} from server {}...",
            args.snapshot_id, args.server
        ),
    );
    let client = ApiClient::new(config);
    let endpoint = format!(
        "/api/servers/{}/backups/{}/download",
        encoded_server, encoded_snapshot
    );
    let result = client
        .download_to_path(&endpoint, &args.output, max_bytes)
        .await;
    spinner.finish_and_clear();
    let bytes = result?;

    if context.json_output() {
        print_json(&serde_json::json!({
            "status": "ok",
            "action": "download",
            "serverId": args.server,
            "snapshotId": args.snapshot_id,
            "output": args.output.display().to_string(),
            "bytes": bytes,
        }));
    } else {
        print_success(&format!(
            "Downloaded snapshot {} ({}) to {}",
            args.snapshot_id,
            format_bytes(bytes as i64),
            args.output.display()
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
    let encoded_server = ApiClient::encode_path_segment(server_id)?;
    let encoded_snapshot = ApiClient::encode_path_segment(snapshot_id)?;

    if context.dry_run() {
        print_dry_run(
            context,
            &format!(
                "Would delete snapshot {} from server {}",
                snapshot_id, server_id
            ),
            &serde_json::json!({
                "dryRun": true,
                "command": "backups.delete",
                "serverId": server_id,
                "snapshotId": snapshot_id,
            }),
        );
        return Ok(());
    }

    if !confirm_destructive(
        context,
        force,
        format!("Delete snapshot {} from server {}?", snapshot_id, server_id),
    )? {
        print_info("Deletion cancelled");
        return Ok(());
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
    panel_export_with_limit(context, output, MAX_PANEL_EXPORT_BYTES).await
}

pub(crate) async fn panel_export_with_limit(
    context: &CommandContext,
    output: Option<&Path>,
    max_bytes: u64,
) -> Result<()> {
    if let Some(path) = output {
        validate_export_destination(path)?;
    }
    let config = context.require_auth()?;
    let spinner = create_spinner(context.spinner_enabled(), "Exporting full panel backup...");

    let client = ApiClient::new(config);
    let private_dir = create_private_backup_tempdir()?;
    let result = client
        .download_to_open_temp_file("/api/backup/full", private_dir.path(), max_bytes)
        .await;
    spinner.finish_and_clear();
    let (mut raw_temp, _) = result?;

    if let Some(path) = output {
        let parent = match path.parent() {
            Some(dir) if !dir.as_os_str().is_empty() => dir,
            _ => Path::new("."),
        };
        fs::create_dir_all(parent)?;

        let mut staged = NamedTempFile::new_in(parent)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(staged.path(), fs::Permissions::from_mode(0o600))?;
        }
        stream_format_backup_file(raw_temp.as_file_mut(), staged.as_file_mut())?;
        drop(raw_temp);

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

    let mut staged = NamedTempFile::new_in(private_dir.path())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(staged.path(), fs::Permissions::from_mode(0o600))?;
    }
    stream_format_backup_file(raw_temp.as_file_mut(), staged.as_file_mut())?;
    drop(raw_temp);

    staged.as_file_mut().seek(SeekFrom::Start(0))?;
    let mut reader = BufReader::new(staged.as_file());
    let mut stdout = std::io::stdout().lock();
    std::io::copy(&mut reader, &mut stdout)?;
    stdout.write_all(b"\n")?;
    stdout.flush()?;
    Ok(())
}

#[cfg(test)]
#[path = "backups.tests.rs"]
mod tests;
