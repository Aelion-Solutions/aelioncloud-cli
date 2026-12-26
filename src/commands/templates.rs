use crate::api::ApiClient;
use crate::cli::{CommandContext, PaginationArgs, TemplateCreateArgs};
use crate::error::{CliError, Result};
use crate::types::{Template, TemplateFilesResult, TemplateSyncResult};
use crate::utils::{
    append_pagination_params, confirm_destructive, create_spinner, create_table, format_bytes,
    format_date, format_status, print_dry_run, print_info, print_json, print_pagination_footer,
    print_section, print_success, truncate,
};
use colored::Colorize;
use prettytable::row;
use reqwest::multipart::{Form, Part};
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
    if !zip_path.is_file() {
        return Err(CliError::Config(format!(
            "ZIP file not found: {}",
            zip_path.display()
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

#[cfg(test)]
#[path = "templates.tests.rs"]
mod tests;
