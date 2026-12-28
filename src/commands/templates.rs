use crate::api::ApiClient;
use crate::cli::{CommandContext, PaginationArgs, TemplateCreateArgs, TemplateUpdateArgs};
use crate::commands::ignore::{collect_local_files, MAX_TOTAL_PACK_BYTES};
use crate::error::{CliError, Result};
use crate::types::{
    Server, ServerGroup, Template, TemplateFilesResult, TemplateManifestResponse,
    TemplateRolloutStaleResponse, TemplateSyncResult,
};
use crate::utils::{
    append_pagination_params, confirm_destructive, create_spinner, create_table, format_bytes,
    format_date, format_status, print_dry_run, print_info, print_json, print_pagination_footer,
    print_section, print_success, print_warn, truncate,
};
use colored::Colorize;
use prettytable::row;
use reqwest::multipart::{Form, Part};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashSet};
use std::fs::File;
use std::io::Read;
use std::path::Path;

#[cfg(test)]
pub async fn list(context: &CommandContext) -> Result<()> {
    list_paginated(context, &PaginationArgs::default()).await
}

pub async fn list_paginated(context: &CommandContext, pagination: &PaginationArgs) -> Result<()> {
    let mut params = Vec::new();
    append_pagination_params(&mut params, pagination)?;
    let endpoint = if params.is_empty() {
        "/api/templates".to_string()
    } else {
        ApiClient::build_query_path("/api/templates", &params)?
    };

    let config = context.require_auth()?;
    let spinner = create_spinner(context.spinner_enabled(), "Fetching templates...");

    let client = ApiClient::new(config);
    let result = client.get_paginated::<Vec<Template>>(&endpoint).await;
    spinner.finish_and_clear();
    let paginated = result?;
    let templates = paginated.data;
    let page_meta = paginated.pagination;

    if context.json_output() {
        print_json(&templates);
        return Ok(());
    }

    if templates.is_empty() {
        print_info("No templates found");
        print_pagination_footer(0, page_meta.as_ref());
        return Ok(());
    }

    let count = templates.len();
    print_section(&format!("Templates ({})", count));

    let mut table = create_table();
    table.set_titles(row![
        "ID".cyan(),
        "Name".cyan(),
        "Software".cyan(),
        "Version".cyan(),
        "Category".cyan(),
        "Rev".cyan(),
        "Files".cyan(),
        "Size".cyan(),
        "Entrypoint".cyan(),
    ]);

    for tpl in templates {
        table.add_row(row![
            tpl.id.bright_black(),
            tpl.name,
            tpl.server_software.unwrap_or_else(|| tpl.type_.clone()),
            tpl.minecraft_version
                .or(tpl.version)
                .unwrap_or_else(|| "N/A".to_string()),
            tpl.category.unwrap_or_else(|| "custom".to_string()),
            tpl.revision.to_string(),
            tpl.file_count.to_string(),
            format_bytes(tpl.total_size),
            tpl.entry_point_jar
                .unwrap_or_else(|| "-".bright_black().to_string()),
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
        format!("Fetching template {}...", id),
    );

    let client = ApiClient::new(config);
    let result = client
        .get::<Template>(&format!("/api/templates/{}", encoded_id))
        .await;
    spinner.finish_and_clear();
    let tpl = result?;

    if context.json_output() {
        print_json(&tpl);
        return Ok(());
    }

    print_section("Template Details");
    println!();
    println!("  {:<16} {}", "ID:".bright_black(), tpl.id);
    println!("  {:<16} {}", "Name:".bright_black(), tpl.name.bold());
    if let Some(desc) = &tpl.description {
        println!("  {:<16} {}", "Description:".bright_black(), desc);
    }
    println!(
        "  {:<16} {}",
        "Software:".bright_black(),
        tpl.server_software.as_deref().unwrap_or(&tpl.type_)
    );
    println!(
        "  {:<16} {}",
        "MC Version:".bright_black(),
        tpl.minecraft_version
            .as_deref()
            .or(tpl.version.as_deref())
            .unwrap_or("N/A")
    );
    println!(
        "  {:<16} {}",
        "Category:".bright_black(),
        tpl.category.as_deref().unwrap_or("custom")
    );
    println!("  {:<16} {}", "Revision:".bright_black(), tpl.revision);
    println!("  {:<16} {}", "Files:".bright_black(), tpl.file_count);
    println!(
        "  {:<16} {}",
        "Size:".bright_black(),
        format_bytes(tpl.total_size)
    );
    println!(
        "  {:<16} {}",
        "Entrypoint:".bright_black(),
        tpl.entry_point_jar.as_deref().unwrap_or("N/A")
    );
    if let Some(checksum) = &tpl.checksum {
        println!(
            "  {:<16} {}",
            "Checksum:".bright_black(),
            truncate(checksum, 20).bright_black()
        );
    }
    println!(
        "  {:<16} {}",
        "Created:".bright_black(),
        format_date(&tpl.created_at)
    );
    if !tpl.node_sync.is_empty() {
        println!();
        let mut table = create_table();
        table.set_titles(row![
            "Node ID".cyan(),
            "Node Name".cyan(),
            "Sync Status".cyan(),
            "Synced At".cyan(),
        ]);
        for sync in &tpl.node_sync {
            table.add_row(row![
                sync.node_id.bright_black(),
                sync.node_name,
                format_status(&sync.status),
                sync.synced_at
                    .as_deref()
                    .map(format_date)
                    .unwrap_or_else(|| "Never".bright_black().to_string()),
            ]);
        }
        table.printstd();
    }
    println!();
    Ok(())
}

pub async fn create(context: &CommandContext, args: &TemplateCreateArgs) -> Result<()> {
    if args.name.trim().is_empty() {
        return Err(CliError::Config(
            "Template name cannot be empty".to_string(),
        ));
    }
    if args.memory < 512 {
        return Err(CliError::Config(
            "Memory must be at least 512 MB".to_string(),
        ));
    }

    let mut default_config = serde_json::Map::new();
    default_config.insert("memory".to_string(), serde_json::json!(args.memory));
    if let Some(max_players) = args.max_players {
        default_config.insert("maxPlayers".to_string(), serde_json::json!(max_players));
    }
    if let Some(java_path) = &args.java_path {
        default_config.insert("javaPath".to_string(), serde_json::json!(java_path));
    }
    if !args.jvm_args.is_empty() {
        default_config.insert("jvmArgs".to_string(), serde_json::json!(args.jvm_args));
    }
    if !args.server_args.is_empty() {
        default_config.insert(
            "serverArgs".to_string(),
            serde_json::json!(args.server_args),
        );
    }

    let mut payload = serde_json::Map::new();
    payload.insert("name".to_string(), serde_json::json!(args.name));
    payload.insert(
        "defaultConfig".to_string(),
        serde_json::Value::Object(default_config),
    );
    if let Some(desc) = &args.description {
        payload.insert("description".to_string(), serde_json::json!(desc));
    }
    if let Some(software) = &args.software {
        payload.insert("serverSoftware".to_string(), serde_json::json!(software));
    }
    if let Some(mc_version) = &args.mc_version {
        payload.insert(
            "minecraftVersion".to_string(),
            serde_json::json!(mc_version),
        );
    }
    if let Some(category) = &args.category {
        payload.insert("category".to_string(), serde_json::json!(category));
    }
    if let Some(r#type) = &args.template_type {
        payload.insert("type".to_string(), serde_json::json!(r#type));
    }
    if !args.allowed_nodes.is_empty() {
        payload.insert(
            "allowedNodeIds".to_string(),
            serde_json::json!(args.allowed_nodes),
        );
    }

    let body = serde_json::Value::Object(payload);

    if context.dry_run() {
        print_dry_run(
            context,
            &format!("Would create template '{}'", args.name),
            &serde_json::json!({
                "dryRun": true,
                "command": "templates.create",
                "payload": body,
            }),
        );
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(context.spinner_enabled(), "Creating template...");

    let client = ApiClient::new(config);
    let result = client.post::<Template, _>("/api/templates", &body).await;
    spinner.finish_and_clear();
    let created = result?;

    if context.json_output() {
        print_json(&created);
        return Ok(());
    }

    print_success(&format!(
        "Template '{}' created (ID: {})",
        created.name, created.id
    ));
    Ok(())
}

pub async fn update(context: &CommandContext, args: &TemplateUpdateArgs) -> Result<()> {
    let encoded_id = ApiClient::encode_path_segment(&args.id)?;
    let has_allowed_nodes = !args.allowed_nodes.is_empty() || args.clear_allowed_nodes;
    let has_update = args.name.is_some()
        || args.description.is_some()
        || args.software.is_some()
        || args.mc_version.is_some()
        || args.category.is_some()
        || args.template_type.is_some()
        || has_allowed_nodes;

    if !has_update {
        return Err(CliError::Config(
            "Provide at least one field to update".to_string(),
        ));
    }

    let mut payload = serde_json::Map::new();
    if let Some(name) = &args.name {
        payload.insert("name".to_string(), serde_json::json!(name));
    }
    if let Some(desc) = &args.description {
        payload.insert("description".to_string(), serde_json::json!(desc));
    }
    if let Some(software) = &args.software {
        payload.insert("serverSoftware".to_string(), serde_json::json!(software));
    }
    if let Some(version) = &args.mc_version {
        payload.insert("minecraftVersion".to_string(), serde_json::json!(version));
    }
    if let Some(category) = &args.category {
        payload.insert("category".to_string(), serde_json::json!(category));
    }
    if let Some(r#type) = &args.template_type {
        payload.insert("type".to_string(), serde_json::json!(r#type));
    }
    if has_allowed_nodes {
        let nodes = if args.clear_allowed_nodes {
            Vec::new()
        } else {
            args.allowed_nodes.clone()
        };
        payload.insert("allowedNodeIds".to_string(), serde_json::json!(nodes));
    }

    let body = serde_json::Value::Object(payload);
    if context.dry_run() {
        print_dry_run(
            context,
            &format!("Would update template {}", args.id),
            &serde_json::json!({
                "dryRun": true,
                "command": "templates.update",
                "id": args.id,
                "payload": body,
            }),
        );
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Updating template {}...", args.id),
    );
    let client = ApiClient::new(config);
    let result = client
        .put::<Template, _>(&format!("/api/templates/{}", encoded_id), &body)
        .await;
    spinner.finish_and_clear();
    let updated = result?;

    if context.json_output() {
        print_json(&updated);
    } else {
        print_success(&format!(
            "Template '{}' updated (ID: {})",
            updated.name, updated.id
        ));
    }
    Ok(())
}

pub async fn delete(context: &CommandContext, id: &str, force: bool) -> Result<()> {
    let encoded_id = ApiClient::encode_path_segment(id)?;
    if context.dry_run() {
        print_dry_run(
            context,
            &format!("Would delete template {}", id),
            &serde_json::json!({
                "dryRun": true,
                "command": "templates.delete",
                "id": id,
            }),
        );
        return Ok(());
    }

    if !confirm_destructive(
        context,
        force,
        format!("Are you sure you want to delete template {}?", id),
    )? {
        print_info("Deletion cancelled");
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Deleting template {}...", id),
    );

    let client = ApiClient::new(config);
    let result = client
        .delete(&format!("/api/templates/{}", encoded_id))
        .await;
    spinner.finish_and_clear();
    result?;

    if context.json_output() {
        print_json(&serde_json::json!({ "status": "ok", "action": "delete", "id": id }));
    } else {
        print_success(&format!("Template {} deleted", id));
    }
    Ok(())
}

pub async fn upload_zip(
    context: &CommandContext,
    id: &str,
    zip_path: &Path,
    clear: bool,
) -> Result<()> {
    let encoded_id = ApiClient::encode_path_segment(id)?;
    let meta = std::fs::symlink_metadata(zip_path).map_err(|err| {
        if err.kind() == std::io::ErrorKind::NotFound {
            CliError::Config(format!("ZIP file not found: {}", zip_path.display()))
        } else {
            CliError::from(err)
        }
    })?;
    if meta.file_type().is_symlink() {
        return Err(CliError::Config(format!(
            "Refusing symlinked ZIP file: {}",
            zip_path.display()
        )));
    }
    if !meta.is_file() {
        return Err(CliError::Config(format!(
            "ZIP file not found: {}",
            zip_path.display()
        )));
    }
    if meta.len() > MAX_TOTAL_PACK_BYTES {
        return Err(CliError::Config(format!(
            "ZIP file '{}' exceeds maximum allowed upload size ({} bytes)",
            zip_path.display(),
            MAX_TOTAL_PACK_BYTES
        )));
    }

    let file_name = zip_path
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("template.zip")
        .to_string();

    if context.dry_run() {
        print_dry_run(
            context,
            &format!(
                "Would upload and extract '{}' into template {}",
                zip_path.display(),
                id
            ),
            &serde_json::json!({
                "dryRun": true,
                "command": "templates.upload-zip",
                "id": id,
                "file": zip_path.display().to_string(),
                "clearExisting": clear,
            }),
        );
        return Ok(());
    }

    let config = context.require_auth()?;
    let file = tokio::fs::File::open(zip_path).await?;
    let file_size = file.metadata().await?.len();
    if file_size == 0 {
        return Err(CliError::Config("ZIP file is empty".to_string()));
    }
    if file_size > MAX_TOTAL_PACK_BYTES {
        return Err(CliError::Config(format!(
            "ZIP file '{}' exceeds maximum allowed upload size ({} bytes)",
            zip_path.display(),
            MAX_TOTAL_PACK_BYTES
        )));
    }

    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Uploading and extracting {}...", file_name),
    );

    let part = Part::stream_with_length(file, file_size)
        .file_name(file_name)
        .mime_str("application/zip")
        .map_err(|err| CliError::Config(format!("Failed to build multipart upload: {}", err)))?;
    let mut form = Form::new().part("zipFile", part);
    if clear {
        form = form.text("clearExisting", "true");
    }

    let client = ApiClient::new(config);
    let result = client
        .post_multipart::<TemplateFilesResult>(
            &format!("/api/templates/{}/files/extract-zip", encoded_id),
            form,
        )
        .await;
    spinner.finish_and_clear();
    let files_result = result?;

    if context.json_output() {
        print_json(&files_result);
        return Ok(());
    }

    print_success(&format!(
        "Extracted {} files ({}) into template {}",
        files_result.file_count,
        format_bytes(files_result.total_size),
        id
    ));
    Ok(())
}

pub async fn entrypoint(
    context: &CommandContext,
    id: &str,
    jar: Option<String>,
    clear: bool,
) -> Result<()> {
    let encoded_id = ApiClient::encode_path_segment(id)?;
    let entry_point = if clear {
        None
    } else {
        let value = jar.ok_or_else(|| {
            CliError::Config("Provide a JAR path or pass --clear to unset entrypoint".to_string())
        })?;
        let trimmed = value.trim();
        if trimmed.is_empty() {
            return Err(CliError::Config(
                "Entrypoint JAR path cannot be empty (pass --clear to unset)".to_string(),
            ));
        }
        if trimmed
            .replace('\\', "/")
            .split('/')
            .any(|segment| segment == "..")
        {
            return Err(CliError::Config(
                "Entrypoint JAR path must not contain '..' traversal segments".to_string(),
            ));
        }
        Some(trimmed.to_string())
    };

    let body = serde_json::json!({ "entryPointJar": entry_point });

    if context.dry_run() {
        print_dry_run(
            context,
            &format!("Would update entrypoint for template {}", id),
            &serde_json::json!({
                "dryRun": true,
                "command": "templates.entrypoint",
                "id": id,
                "payload": body,
            }),
        );
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Updating entrypoint for template {}...", id),
    );

    let client = ApiClient::new(config);
    let result = client
        .put::<Template, _>(&format!("/api/templates/{}/entrypoint", encoded_id), &body)
        .await;
    spinner.finish_and_clear();
    let updated = result?;

    if context.json_output() {
        print_json(&updated);
        return Ok(());
    }

    print_success(&format!(
        "Template {} entrypoint set to {}",
        id,
        updated.entry_point_jar.as_deref().unwrap_or("(none)")
    ));
    Ok(())
}

pub async fn sync(context: &CommandContext, id: &str, all: bool, nodes: &[String]) -> Result<()> {
    let encoded_id = ApiClient::encode_path_segment(id)?;
    if !all && nodes.is_empty() {
        return Err(CliError::Config(
            "Specify --all or at least one --node <node-id>".to_string(),
        ));
    }

    let body = serde_json::json!({
        "syncAll": all,
        "nodeIds": if all { Vec::<String>::new() } else { nodes.to_vec() },
    });

    if context.dry_run() {
        print_dry_run(
            context,
            &format!("Would queue sync for template {}", id),
            &serde_json::json!({
                "dryRun": true,
                "command": "templates.sync",
                "id": id,
                "payload": body,
            }),
        );
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Queueing sync for template {}...", id),
    );

    let client = ApiClient::new(config);
    let result = client
        .post::<TemplateSyncResult, _>(&format!("/api/templates/{}/sync", encoded_id), &body)
        .await;
    spinner.finish_and_clear();
    let sync_result = result?;

    if context.json_output() {
        print_json(&sync_result);
        return Ok(());
    }

    print_success(&format!(
        "Template {} sync queued (Job ID: {})",
        id, sync_result.job_id
    ));
    Ok(())
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LocalFileDiffEntry {
    pub path: String,
    pub local_size: Option<u64>,
    pub remote_size: Option<i64>,
    pub local_sha256: Option<String>,
    pub remote_sha256: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LocalDiffSummary {
    pub added: usize,
    pub modified: usize,
    pub removed: usize,
    pub unchanged: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LocalTemplateDiffReport {
    pub mode: &'static str,
    pub template_id: String,
    pub template_name: String,
    pub revision: i64,
    pub dir: String,
    pub summary: LocalDiffSummary,
    pub added: Vec<LocalFileDiffEntry>,
    pub modified: Vec<LocalFileDiffEntry>,
    pub removed: Vec<LocalFileDiffEntry>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct FleetGroupDriftEntry {
    pub group_id: String,
    pub group_name: String,
    pub deployed_revision: Option<i64>,
    pub target_revision: i64,
    pub stale_server_count: i64,
    pub rollout_active: bool,
    pub rollout_mode: Option<String>,
    pub drifted: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct FleetStaleServerEntry {
    pub server_id: String,
    pub server_name: String,
    pub group_id: Option<String>,
    pub node_id: Option<String>,
    pub status: String,
    pub server_revision: Option<i64>,
    pub target_revision: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct FleetTemplateDriftReport {
    pub mode: &'static str,
    pub template_id: String,
    pub template_name: String,
    pub template_revision: i64,
    pub groups: Vec<FleetGroupDriftEntry>,
    pub stale_servers: Vec<FleetStaleServerEntry>,
    pub up_to_date_servers: usize,
    pub total_servers: usize,
    pub has_drift: bool,
}

pub(crate) fn compute_file_sha256(path: &Path) -> Result<String> {
    let meta = std::fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(CliError::Config(format!(
            "Refusing symlink or non-regular file: {}",
            path.display()
        )));
    }
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

fn normalize_checksum(raw: &str) -> String {
    let trimmed = raw.trim();
    trimmed
        .strip_prefix("sha256:")
        .or_else(|| trimmed.strip_prefix("SHA256:"))
        .unwrap_or(trimmed)
        .to_ascii_lowercase()
}

pub(crate) fn compute_local_diff(
    dir: &Path,
    manifest: &TemplateManifestResponse,
) -> Result<LocalTemplateDiffReport> {
    let local_entries = collect_local_files(dir)?;
    let mut local_map: BTreeMap<String, (u64, String)> = BTreeMap::new();
    for entry in local_entries {
        let hash = compute_file_sha256(&entry.full_path)?;
        local_map.insert(entry.rel_path, (entry.size, hash));
    }

    let mut remote_map: BTreeMap<String, (i64, String)> = BTreeMap::new();
    for file in &manifest.files {
        if file.is_directory {
            continue;
        }
        let normalized_path = file.path.trim_start_matches('/').to_string();
        if normalized_path.is_empty() {
            continue;
        }
        remote_map.insert(
            normalized_path,
            (file.size, normalize_checksum(&file.checksum)),
        );
    }

    let mut added = Vec::new();
    let mut modified = Vec::new();
    let mut removed = Vec::new();
    let mut unchanged = 0usize;

    for (path, (local_size, local_hash)) in &local_map {
        match remote_map.get(path) {
            None => added.push(LocalFileDiffEntry {
                path: path.clone(),
                local_size: Some(*local_size),
                remote_size: None,
                local_sha256: Some(local_hash.clone()),
                remote_sha256: None,
            }),
            Some((remote_size, remote_hash)) => {
                let same_size = *remote_size >= 0 && (*remote_size as u64) == *local_size;
                let same_hash = !remote_hash.is_empty() && remote_hash == local_hash;
                if same_size && (same_hash || remote_hash.is_empty()) {
                    unchanged += 1;
                } else {
                    modified.push(LocalFileDiffEntry {
                        path: path.clone(),
                        local_size: Some(*local_size),
                        remote_size: Some(*remote_size),
                        local_sha256: Some(local_hash.clone()),
                        remote_sha256: Some(remote_hash.clone()),
                    });
                }
            }
        }
    }

    for (path, (remote_size, remote_hash)) in &remote_map {
        if !local_map.contains_key(path) {
            removed.push(LocalFileDiffEntry {
                path: path.clone(),
                local_size: None,
                remote_size: Some(*remote_size),
                local_sha256: None,
                remote_sha256: Some(remote_hash.clone()),
            });
        }
    }

    let summary = LocalDiffSummary {
        added: added.len(),
        modified: modified.len(),
        removed: removed.len(),
        unchanged,
    };

    Ok(LocalTemplateDiffReport {
        mode: "local",
        template_id: manifest.template_id.clone(),
        template_name: manifest.template_name.clone(),
        revision: manifest.revision,
        dir: dir.display().to_string(),
        summary,
        added,
        modified,
        removed,
    })
}

pub(crate) fn compute_fleet_drift(
    template: &Template,
    groups: &[ServerGroup],
    servers: &[Server],
) -> FleetTemplateDriftReport {
    let target_rev = template.revision;
    let mut matching_group_ids: HashSet<&str> = HashSet::new();
    let mut group_entries = Vec::new();

    for group in groups {
        if group.template_id != template.id {
            continue;
        }
        matching_group_ids.insert(group.id.as_str());
        let deployed_rev = group
            .template_drift
            .as_ref()
            .map(|d| d.deployed_revision)
            .or_else(|| group.template_deploy.as_ref().map(|d| d.revision));
        let stale_count = group
            .template_drift
            .as_ref()
            .map(|d| d.stale_server_count)
            .unwrap_or(0);
        let rollout_active = group
            .template_drift
            .as_ref()
            .map(|d| d.rollout_active)
            .unwrap_or_else(|| {
                group
                    .template_deploy
                    .as_ref()
                    .and_then(|d| d.rollout.as_ref())
                    .is_some()
            });
        let rollout_mode = group
            .template_drift
            .as_ref()
            .and_then(|d| d.rollout_mode.clone())
            .or_else(|| {
                group
                    .template_deploy
                    .as_ref()
                    .and_then(|d| d.rollout.as_ref())
                    .map(|r| r.mode.clone())
            });
        let drifted = group
            .template_drift
            .as_ref()
            .map(|d| d.detected)
            .unwrap_or_else(|| deployed_rev != Some(target_rev) || stale_count > 0);
        group_entries.push(FleetGroupDriftEntry {
            group_id: group.id.clone(),
            group_name: group.name.clone(),
            deployed_revision: deployed_rev,
            target_revision: target_rev,
            stale_server_count: stale_count,
            rollout_active,
            rollout_mode,
            drifted,
        });
    }

    let mut stale_servers = Vec::new();
    let mut up_to_date_servers = 0usize;
    let mut total_servers = 0usize;

    for server in servers {
        let uses_template = server.template_id.as_deref() == Some(template.id.as_str())
            || server
                .group_id
                .as_deref()
                .is_some_and(|gid| matching_group_ids.contains(gid));
        if !uses_template {
            continue;
        }
        total_servers += 1;
        if server.template_revision == Some(target_rev) {
            up_to_date_servers += 1;
        } else {
            stale_servers.push(FleetStaleServerEntry {
                server_id: server.id.clone(),
                server_name: server.name.clone(),
                group_id: server.group_id.clone(),
                node_id: server.node_id.clone(),
                status: server.effective_status().to_string(),
                server_revision: server.template_revision,
                target_revision: target_rev,
            });
        }
    }

    let has_drift = group_entries.iter().any(|g| g.drifted) || !stale_servers.is_empty();

    FleetTemplateDriftReport {
        mode: "fleet",
        template_id: template.id.clone(),
        template_name: template.name.clone(),
        template_revision: target_rev,
        groups: group_entries,
        stale_servers,
        up_to_date_servers,
        total_servers,
        has_drift,
    }
}

pub async fn diff(context: &CommandContext, id: &str, dir: Option<&Path>) -> Result<()> {
    let encoded_id = ApiClient::encode_path_segment(id)?;
    let config = context.require_auth()?;
    let client = ApiClient::new(config);

    if let Some(local_dir) = dir {
        let spinner = create_spinner(
            context.spinner_enabled(),
            format!("Fetching manifest for template {}...", id),
        );
        let manifest_res = client
            .get::<TemplateManifestResponse>(&format!("/api/templates/{}/manifest", encoded_id))
            .await;
        spinner.finish_and_clear();
        let manifest = manifest_res?;

        let report = compute_local_diff(local_dir, &manifest)?;
        if context.json_output() {
            print_json(&report);
            return Ok(());
        }

        print_section(&format!(
            "Template Diff: {} (rev {}) vs {}",
            report.template_name, report.revision, report.dir
        ));
        println!(
            "  {} added  {} modified  {} removed  {} unchanged",
            format!("+{}", report.summary.added).green().bold(),
            format!("~{}", report.summary.modified).yellow().bold(),
            format!("-{}", report.summary.removed).red().bold(),
            format!("={}", report.summary.unchanged).bright_black(),
        );
        if report.added.is_empty() && report.modified.is_empty() && report.removed.is_empty() {
            print_success("Local directory matches remote template manifest");
            return Ok(());
        }
        println!();
        for item in &report.added {
            println!(
                "  {} {} ({})",
                "+".green().bold(),
                item.path.green(),
                format_bytes(item.local_size.unwrap_or(0) as i64)
            );
        }
        for item in &report.modified {
            println!(
                "  {} {} ({} -> {})",
                "~".yellow().bold(),
                item.path.yellow(),
                format_bytes(item.remote_size.unwrap_or(0)),
                format_bytes(item.local_size.unwrap_or(0) as i64)
            );
        }
        for item in &report.removed {
            println!(
                "  {} {} ({})",
                "-".red().bold(),
                item.path.red(),
                format_bytes(item.remote_size.unwrap_or(0))
            );
        }
        println!();
        return Ok(());
    }

    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Computing fleet drift for template {}...", id),
    );
    let tpl_res = client
        .get::<Template>(&format!("/api/templates/{}", encoded_id))
        .await;
    let groups_res = client.get::<Vec<ServerGroup>>("/api/groups").await;
    let servers_res = client.get::<Vec<Server>>("/api/servers").await;
    spinner.finish_and_clear();

    let template = tpl_res?;
    let groups = groups_res?;
    let servers = servers_res?;

    let report = compute_fleet_drift(&template, &groups, &servers);
    if context.json_output() {
        print_json(&report);
        return Ok(());
    }

    print_section(&format!(
        "Template Fleet Drift: {} (rev {})",
        report.template_name, report.template_revision
    ));

    if report.groups.is_empty() && report.total_servers == 0 {
        print_info("No groups or servers currently reference this template");
        return Ok(());
    }

    if !report.groups.is_empty() {
        let mut gtable = create_table();
        gtable.set_titles(row![
            "Group ID".cyan(),
            "Group Name".cyan(),
            "Deployed Rev".cyan(),
            "Target Rev".cyan(),
            "Stale".cyan(),
            "Rollout".cyan(),
            "Drift".cyan(),
        ]);
        for g in &report.groups {
            let rollout_label = if g.rollout_active {
                g.rollout_mode.as_deref().unwrap_or("active").to_string()
            } else {
                "-".to_string()
            };
            gtable.add_row(row![
                g.group_id.bright_black(),
                g.group_name,
                g.deployed_revision
                    .map(|r| r.to_string())
                    .unwrap_or_else(|| "-".to_string()),
                g.target_revision.to_string(),
                g.stale_server_count.to_string(),
                rollout_label,
                if g.drifted {
                    "DRIFT".yellow().bold().to_string()
                } else {
                    "IN SYNC".green().to_string()
                },
            ]);
        }
        gtable.printstd();
    }

    if !report.stale_servers.is_empty() {
        println!();
        print_warn(&format!(
            "{} stale server(s) out of {} total ({} up to date):",
            report.stale_servers.len(),
            report.total_servers,
            report.up_to_date_servers
        ));
        let mut stable = create_table();
        stable.set_titles(row![
            "Server ID".cyan(),
            "Name".cyan(),
            "Group".cyan(),
            "Node".cyan(),
            "Status".cyan(),
            "Server Rev".cyan(),
            "Target Rev".cyan(),
        ]);
        for srv in &report.stale_servers {
            stable.add_row(row![
                srv.server_id.bright_black(),
                srv.server_name,
                srv.group_id.as_deref().unwrap_or("-"),
                srv.node_id.as_deref().unwrap_or("-"),
                format_status(&srv.status),
                srv.server_revision
                    .map(|r| r.to_string())
                    .unwrap_or_else(|| "unknown".to_string()),
                srv.target_revision.to_string(),
            ]);
        }
        stable.printstd();
    } else if !report.has_drift {
        print_success(&format!(
            "All {} server(s) using template '{}' are up to date at revision {}",
            report.total_servers, report.template_name, report.template_revision
        ));
    }

    Ok(())
}

fn format_rollout_group_entry(value: &serde_json::Value) -> String {
    if let Some(s) = value.as_str() {
        return s.to_string();
    }
    if let Some(obj) = value.as_object() {
        let id = obj
            .get("groupId")
            .or_else(|| obj.get("id"))
            .and_then(|v| v.as_str())
            .unwrap_or("unknown");
        let name = obj
            .get("groupName")
            .or_else(|| obj.get("name"))
            .and_then(|v| v.as_str())
            .filter(|v| !v.is_empty());
        let reason = obj
            .get("reason")
            .and_then(|v| v.as_str())
            .filter(|v| !v.is_empty());
        let label = match name {
            Some(n) => format!("{} ({})", n, id),
            None => id.to_string(),
        };
        return match reason {
            Some(r) => format!("{} [{}]", label, r),
            None => label,
        };
    }
    value.to_string()
}

pub async fn rollout_stale(context: &CommandContext, id: &str, mode: &str) -> Result<()> {
    let encoded_id = ApiClient::encode_path_segment(id)?;
    let normalized_mode = mode.trim().to_ascii_lowercase();
    if normalized_mode != "gradual" && normalized_mode != "full" {
        return Err(CliError::Config(
            "--mode must be one of: gradual, full".to_string(),
        ));
    }

    let body = serde_json::json!({ "mode": normalized_mode });

    if context.dry_run() {
        print_dry_run(
            context,
            &format!(
                "Would trigger {} rollout across stale groups for template {}",
                normalized_mode, id
            ),
            &serde_json::json!({
                "dryRun": true,
                "command": "templates.rollout-stale",
                "id": id,
                "mode": normalized_mode,
                "payload": body,
            }),
        );
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!(
            "Triggering {} rollout for stale groups using template {}...",
            normalized_mode, id
        ),
    );
    let client = ApiClient::new(config);
    let result: Result<TemplateRolloutStaleResponse> = client
        .post(
            &format!("/api/templates/{}/rollout-stale", encoded_id),
            &body,
        )
        .await;
    spinner.finish_and_clear();
    let response = result?;

    if context.json_output() {
        print_json(&response);
        return Ok(());
    }

    if response.triggered_groups.is_empty() && response.skipped_groups.is_empty() {
        print_info(&format!("No stale groups found for template {}", id));
        return Ok(());
    }

    if !response.triggered_groups.is_empty() {
        let items: Vec<String> = response
            .triggered_groups
            .iter()
            .map(format_rollout_group_entry)
            .collect();
        print_success(&format!(
            "Triggered {} rollout for {} stale group(s): {}",
            normalized_mode,
            items.len(),
            items.join(", ")
        ));
    }
    if !response.skipped_groups.is_empty() {
        let items: Vec<String> = response
            .skipped_groups
            .iter()
            .map(format_rollout_group_entry)
            .collect();
        print_warn(&format!(
            "Skipped {} group(s): {}",
            items.len(),
            items.join(", ")
        ));
    }
    Ok(())
}

#[cfg(test)]
#[path = "templates.tests.rs"]
mod tests;
