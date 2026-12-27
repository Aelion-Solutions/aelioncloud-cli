use crate::api::ApiClient;
use crate::cli::{CommandContext, DeployArgs};
use crate::commands::ignore::{collect_local_files, MAX_TOTAL_PACK_BYTES};
use crate::error::{CliError, Result};
use crate::types::{
    PanelEvent, PanelSubscribeRequest, ServerGroup, TemplateFilesResult, TemplateNodeSync,
    TemplateSyncResult,
};
use crate::utils::{
    create_spinner, format_bytes, print_dry_run, print_info, print_json, print_success,
};
use reqwest::multipart::{Form, Part};
use serde::Serialize;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::Path;
use std::time::{Duration, Instant};
use tempfile::NamedTempFile;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

const PANEL_SUBSCRIBE_PROCEDURE: &str = "/rpc/aelion.cloud.v2.PanelService/Subscribe";
const DEFAULT_SYNC_TIMEOUT: Duration = Duration::from_secs(300);
const DEFAULT_ROLLOUT_TIMEOUT: Duration = Duration::from_secs(600);

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct DeployReport {
    status: String,
    group_id: String,
    group_name: String,
    template_id: String,
    mode: String,
    files_packed: usize,
    archive_bytes: u64,
    uploaded_files: i64,
    sync_job_id: String,
    rollout_started: bool,
    rollout_watched: bool,
    rollout_completed: bool,
}

pub(crate) fn pack_directory_to_zip(dir: &Path) -> Result<(NamedTempFile, usize, u64)> {
    pack_directory_to_zip_with_limit(dir, MAX_TOTAL_PACK_BYTES)
}

pub(crate) fn pack_directory_to_zip_with_limit(
    dir: &Path,
    max_total_bytes: u64,
) -> Result<(NamedTempFile, usize, u64)> {
    let entries = collect_local_files(dir)?;
    if entries.is_empty() {
        return Err(CliError::Config(format!(
            "No deployable files found in '{}' (after applying .aelionignore and skipping .git)",
            dir.display()
        )));
    }

    let mut temp_zip = NamedTempFile::new()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(temp_zip.path(), fs::Permissions::from_mode(0o600))?;
    }
    {
        let mut writer = ZipWriter::new(temp_zip.as_file_mut());
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        let mut total_uncompressed: u64 = 0;
        let mut buf = [0u8; 64 * 1024];
        for entry in &entries {
            let meta = fs::symlink_metadata(&entry.full_path)?;
            if meta.file_type().is_symlink() || !meta.is_file() {
                return Err(CliError::Config(format!(
                    "Refusing symlink or non-regular file '{}' during archive packing",
                    entry.rel_path
                )));
            }
            writer.start_file(&entry.rel_path, options).map_err(|err| {
                CliError::Config(format!(
                    "Failed to add '{}' to deployment archive: {}",
                    entry.rel_path, err
                ))
            })?;
            let mut src = File::open(&entry.full_path)?;
            loop {
                let n = src.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                total_uncompressed = total_uncompressed.saturating_add(n as u64);
                if total_uncompressed > max_total_bytes {
                    return Err(CliError::Config(format!(
                        "Deployment archive input exceeds maximum allowed size ({} bytes)",
                        max_total_bytes
                    )));
                }
                writer.write_all(&buf[..n])?;
            }
        }
        let finished = writer.finish().map_err(|err| {
            CliError::Config(format!("Failed to finalize deployment archive: {}", err))
        })?;
        finished.flush()?;
    }

    let archive_bytes = temp_zip.as_file().metadata()?.len();
    if archive_bytes > max_total_bytes {
        return Err(CliError::Config(format!(
            "Packed deployment archive ({} bytes) exceeds maximum allowed size ({} bytes)",
            archive_bytes, max_total_bytes
        )));
    }
    Ok((temp_zip, entries.len(), archive_bytes))
}

pub(crate) fn evaluate_sync_statuses(statuses: &[TemplateNodeSync]) -> Result<bool> {
    if statuses.is_empty() {
        return Ok(true);
    }
    let mut all_synced = true;
    for entry in statuses {
        let st = entry.status.trim().to_ascii_lowercase();
        if st == "error" || st == "failed" {
            return Err(CliError::Api(format!(
                "Template sync failed on node {} ({})",
                entry.node_name, entry.node_id
            )));
        }
        if st != "synced" {
            all_synced = false;
        }
    }
    Ok(all_synced)
}

pub(crate) fn is_rollout_complete(group: &ServerGroup) -> bool {
    if let Some(drift) = &group.template_drift {
        if drift.rollout_active {
            return false;
        }
    }
    if let Some(deploy) = &group.template_deploy {
        if deploy.rollout.is_some() || deploy.pending_rollout.is_some() {
            return false;
        }
    }
    true
}

pub async fn run(context: &CommandContext, args: &DeployArgs) -> Result<()> {
    run_with_intervals(
        context,
        args,
        Duration::from_secs(1),
        DEFAULT_SYNC_TIMEOUT,
        DEFAULT_ROLLOUT_TIMEOUT,
    )
    .await
}

pub(crate) async fn run_with_intervals(
    context: &CommandContext,
    args: &DeployArgs,
    poll_interval: Duration,
    sync_timeout: Duration,
    rollout_timeout: Duration,
) -> Result<()> {
    let encoded_group = ApiClient::encode_path_segment(&args.group_id)?;
    let mode = args.mode.trim().to_ascii_lowercase();
    if mode != "gradual" && mode != "full" {
        return Err(CliError::Config(
            "--mode must be one of: gradual, full".to_string(),
        ));
    }

    let (temp_zip, file_count, archive_bytes) = pack_directory_to_zip(&args.dir)?;

    if context.dry_run() {
        print_dry_run(
            context,
            &format!(
                "Would deploy {} file(s) ({}) from '{}' to group {} (mode: {})",
                file_count,
                format_bytes(archive_bytes as i64),
                args.dir.display(),
                args.group_id,
                mode
            ),
            &serde_json::json!({
                "dryRun": true,
                "command": "deploy",
                "groupId": args.group_id,
                "dir": args.dir.display().to_string(),
                "mode": mode,
                "clear": args.clear,
                "watch": args.watch,
                "filesPacked": file_count,
                "archiveBytes": archive_bytes,
            }),
        );
        return Ok(());
    }

    let config = context.require_auth()?;
    let client = ApiClient::new(config);

    // Step 1: Resolve group & template ID
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Resolving group {}...", args.group_id),
    );
    let group_res = client
        .get::<ServerGroup>(&format!("/api/groups/{}", encoded_group))
        .await;
    spinner.finish_and_clear();
    let group = group_res?;

    let template_id = group.template_id.trim().to_string();
    if template_id.is_empty() {
        return Err(CliError::Api(format!(
            "Group '{}' has no associated template ID",
            group.name
        )));
    }
    let encoded_tpl = ApiClient::encode_path_segment(&template_id)?;

    // Step 2: Upload packed ZIP archive to template
    let upload_spinner = create_spinner(
        context.spinner_enabled(),
        format!(
            "Uploading {} file(s) ({}) to template {}...",
            file_count,
            format_bytes(archive_bytes as i64),
            template_id
        ),
    );
    let async_file = tokio::fs::File::open(temp_zip.path()).await?;
    let part = Part::stream_with_length(async_file, archive_bytes)
        .file_name("deploy.zip")
        .mime_str("application/zip")
        .map_err(|err| CliError::Config(format!("Failed to build multipart upload: {}", err)))?;
    let mut form = Form::new().part("zipFile", part);
    if args.clear {
        form = form.text("clearExisting", "true");
    }
    let upload_res = client
        .post_multipart::<TemplateFilesResult>(
            &format!("/api/templates/{}/files/extract-zip", encoded_tpl),
            form,
        )
        .await;
    upload_spinner.finish_and_clear();
    let uploaded = upload_res?;
    drop(temp_zip);

    // Step 3: Trigger template sync across nodes
    let sync_spinner = create_spinner(
        context.spinner_enabled(),
        format!("Syncing template {} across nodes...", template_id),
    );
    let sync_trigger = client
        .post::<TemplateSyncResult, _>(
            &format!("/api/templates/{}/sync", encoded_tpl),
            &serde_json::json!({ "syncAll": true, "nodeIds": [] }),
        )
        .await;
    let sync_result = match sync_trigger {
        Ok(res) => res,
        Err(err) => {
            sync_spinner.finish_and_clear();
            return Err(err);
        }
    };

    // Step 4: Watch sync progress via Connect-RPC stream (best-effort) + sync-status polling
    let sync_wait = wait_for_template_sync(
        &client,
        &template_id,
        &encoded_tpl,
        poll_interval,
        sync_timeout,
        &sync_spinner,
    )
    .await;
    sync_spinner.finish_and_clear();
    sync_wait?;

    // Step 5: Initiate rollout
    let rollout_spinner = create_spinner(
        context.spinner_enabled(),
        format!("Starting {} rollout for group '{}'...", mode, group.name),
    );
    let rollout_res = client
        .post_raw(
            &format!("/api/groups/{}/template-rollout", encoded_group),
            &serde_json::json!({ "mode": mode }),
        )
        .await;
    rollout_spinner.finish_and_clear();
    let (status, value) = rollout_res?;

    let is_success_envelope = value
        .get("success")
        .and_then(|v| v.as_bool())
        .unwrap_or(status.is_success());

    let mut rollout_started = true;
    if !is_success_envelope {
        let error_code = value
            .get("error")
            .and_then(|e| e.get("code"))
            .and_then(|c| c.as_str())
            .unwrap_or_default();
        if status.as_u16() == 400 && error_code == "NO_DRIFT" {
            rollout_started = false;
        } else {
            return Err(ApiClient::into_error_from_value(status, &value));
        }
    }

    // Step 6: Optionally watch rollout until complete
    let mut rollout_completed = !rollout_started;
    if args.watch && rollout_started {
        let watch_spinner = create_spinner(
            context.spinner_enabled(),
            format!("Watching {} rollout for group '{}'...", mode, group.name),
        );
        let watch_res = wait_for_group_rollout(
            &client,
            &encoded_group,
            &group.name,
            poll_interval,
            rollout_timeout,
            &watch_spinner,
        )
        .await;
        watch_spinner.finish_and_clear();
        watch_res?;
        rollout_completed = true;
    }

    let report = DeployReport {
        status: if rollout_completed {
            "completed".to_string()
        } else {
            "rollout_started".to_string()
        },
        group_id: group.id.clone(),
        group_name: group.name.clone(),
        template_id,
        mode: mode.clone(),
        files_packed: file_count,
        archive_bytes,
        uploaded_files: uploaded.file_count,
        sync_job_id: sync_result.job_id,
        rollout_started,
        rollout_watched: args.watch,
        rollout_completed,
    };

    if context.json_output() {
        print_json(&report);
        return Ok(());
    }

    if !rollout_started {
        print_info(&format!(
            "Uploaded {} file(s) and synced template {}; group '{}' is already up to date",
            file_count, report.template_id, report.group_name
        ));
    } else if rollout_completed {
        print_success(&format!(
            "Deployed {} file(s) to group '{}' ({} rollout completed)",
            file_count, report.group_name, mode
        ));
    } else {
        print_success(&format!(
            "Deployed {} file(s) to group '{}' ({} rollout started; pass --watch to wait for completion)",
            file_count, report.group_name, mode
        ));
    }

    Ok(())
}

async fn wait_for_template_sync(
    client: &ApiClient,
    template_id: &str,
    encoded_tpl: &str,
    poll_interval: Duration,
    timeout: Duration,
    spinner: &crate::utils::Spinner,
) -> Result<()> {
    let deadline = Instant::now() + timeout;
    let status_endpoint = format!("/api/templates/{}/sync-status", encoded_tpl);

    let mut stream = client
        .open_connect_stream(
            PANEL_SUBSCRIBE_PROCEDURE,
            &PanelSubscribeRequest {
                server_ids: Vec::new(),
                node_ids: Vec::new(),
                include_jobs: true,
                include_all_jobs: false,
            },
        )
        .await
        .ok();

    loop {
        let statuses = client
            .get::<Vec<TemplateNodeSync>>(&status_endpoint)
            .await?;
        if evaluate_sync_statuses(&statuses)? {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(CliError::Api(format!(
                "Timed out waiting for template {} to sync across nodes",
                template_id
            )));
        }

        if let Some(active_stream) = stream.as_mut() {
            tokio::select! {
                ev = active_stream.next_message::<PanelEvent>() => {
                    match ev {
                        Ok(Some(panel_event)) => {
                            if let Some(progress) = panel_event.template_sync_progress {
                                if progress.template_id == template_id {
                                    spinner.set_message(format!(
                                        "Syncing template {} on node {}: {}% ({})...",
                                        template_id,
                                        progress.node_id,
                                        progress.progress,
                                        progress.stage.as_deref().unwrap_or("syncing")
                                    ));
                                }
                            }
                        }
                        Ok(None) | Err(_) => {
                            stream = None;
                        }
                    }
                }
                _ = tokio::time::sleep(poll_interval) => {}
            }
        } else {
            tokio::time::sleep(poll_interval).await;
        }
    }
}

async fn wait_for_group_rollout(
    client: &ApiClient,
    encoded_group: &str,
    group_name: &str,
    poll_interval: Duration,
    timeout: Duration,
    spinner: &crate::utils::Spinner,
) -> Result<()> {
    let deadline = Instant::now() + timeout;
    let endpoint = format!("/api/groups/{}", encoded_group);
    loop {
        let group = client.get::<ServerGroup>(&endpoint).await?;
        if is_rollout_complete(&group) {
            return Ok(());
        }
        let stale = group
            .template_drift
            .as_ref()
            .map(|d| d.stale_server_count)
            .unwrap_or(0);
        spinner.set_message(format!(
            "Rollout in progress for group '{}' ({} stale server(s) remaining)...",
            group_name, stale
        ));
        if Instant::now() >= deadline {
            return Err(CliError::Api(format!(
                "Timed out waiting for rollout on group '{}' to complete",
                group_name
            )));
        }
        tokio::time::sleep(poll_interval).await;
    }
}

#[cfg(test)]
#[path = "deploy.tests.rs"]
mod tests;
