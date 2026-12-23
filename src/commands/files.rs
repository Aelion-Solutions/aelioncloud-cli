use crate::api::ApiClient;
use crate::cli::{CommandContext, FileTargetArgs};
use crate::error::{CliError, Result};
use crate::types::{FileContentResponse, ServerFileEntry, TemplateFilesResult};
use crate::utils::{
    create_spinner, format_bytes, format_date, print_info, print_json, print_section, print_success,
};
use colored::Colorize;
use dialoguer::Confirm;
use prettytable::{row, Table};
use reqwest::multipart::{Form, Part};
use std::io::Read;
use std::path::{Path, PathBuf};

enum FileTarget<'a> {
    Server(&'a str),
    Template(&'a str),
}

fn resolve_target(target: &FileTargetArgs) -> Result<FileTarget<'_>> {
    match (target.server.as_deref(), target.template.as_deref()) {
        (Some(id), None) => Ok(FileTarget::Server(id)),
        (None, Some(id)) => Ok(FileTarget::Template(id)),
        _ => Err(CliError::Config(
            "Specify either --server <id> or --template <id>".to_string(),
        )),
    }
}

pub fn normalize_remote_path(raw: &str) -> String {
    let cleaned = raw.trim().replace('\\', "/");
    let trimmed = cleaned.trim_start_matches('/').trim_end_matches('/');
    if trimmed == "." {
        String::new()
    } else {
        trimmed.to_string()
    }
}

fn require_non_empty_path(raw: &str) -> Result<String> {
    let normalized = normalize_remote_path(raw);
    if normalized.is_empty() {
        return Err(CliError::Config(
            "Remote file path cannot be empty".to_string(),
        ));
    }
    Ok(normalized)
}

fn parse_server_file_list(value: serde_json::Value) -> Result<Vec<ServerFileEntry>> {
    if value.is_array() {
        return serde_json::from_value(value)
            .map_err(|err| CliError::Api(format!("Failed to decode file listing: {}", err)));
    }
    if let Some(entries) = value.get("entries") {
        return serde_json::from_value(entries.clone())
            .map_err(|err| CliError::Api(format!("Failed to decode file listing: {}", err)));
    }
    Ok(Vec::new())
}

pub async fn list(
    context: &CommandContext,
    target: &FileTargetArgs,
    remote_path: Option<String>,
) -> Result<()> {
    let resolved = resolve_target(target)?;
    let path = normalize_remote_path(remote_path.as_deref().unwrap_or(""));
    let config = context.require_auth()?;
    let spinner = create_spinner(context.spinner_enabled(), "Listing remote files...");
    let client = ApiClient::new(config);

    match resolved {
        FileTarget::Server(server_id) => {
            let endpoint = if path.is_empty() {
                format!("/api/servers/{}/files", server_id)
            } else {
                ApiClient::build_query_path(
                    &format!("/api/servers/{}/files", server_id),
                    &[("path", path.clone())],
                )?
            };
            let raw: serde_json::Value = client.get(&endpoint).await?;
            let entries = parse_server_file_list(raw)?;
            spinner.finish_and_clear();

            if context.json_output() {
                print_json(&entries);
                return Ok(());
            }

            if entries.is_empty() {
                print_info("Directory is empty");
                return Ok(());
            }

            let title = if path.is_empty() {
                format!("Files: {} (/)", server_id)
            } else {
                format!("Files: {} (/{})", server_id, path)
            };
            print_section(&title);

            let mut table = Table::new();
            table.add_row(row![
                "Type".cyan(),
                "Name".cyan(),
                "Size".cyan(),
                "Modified".cyan(),
            ]);

            for entry in entries {
                let kind = if entry.type_.eq_ignore_ascii_case("directory")
                    || entry.type_.eq_ignore_ascii_case("dir")
                {
                    "dir".blue().bold().to_string()
                } else {
                    "file".to_string()
                };
                let label = if entry.name.is_empty() {
                    entry.path
                } else {
                    entry.name
                };
                table.add_row(row![
                    kind,
                    label,
                    if entry.type_.eq_ignore_ascii_case("directory") {
                        "-".bright_black().to_string()
                    } else {
                        format_bytes(entry.size)
                    },
                    entry
                        .modified
                        .as_deref()
                        .map(format_date)
                        .unwrap_or_else(|| "-".bright_black().to_string()),
                ]);
            }
            table.printstd();
            Ok(())
        }
        FileTarget::Template(template_id) => {
            let listing: TemplateFilesResult = client
                .get(&format!("/api/templates/{}/files", template_id))
                .await?;
            spinner.finish_and_clear();

            let filtered: Vec<_> = if path.is_empty() {
                listing.files
            } else {
                let prefix = format!("{}/", path);
                listing
                    .files
                    .into_iter()
                    .filter(|item| item.path == path || item.path.starts_with(&prefix))
                    .collect()
            };

            if context.json_output() {
                print_json(&serde_json::json!({
                    "files": filtered,
                    "totalSize": listing.total_size,
                    "fileCount": filtered.len(),
                }));
                return Ok(());
            }

            if filtered.is_empty() {
                print_info("No template files found");
                return Ok(());
            }

            print_section(&format!(
                "Template Files: {} ({})",
                template_id,
                filtered.len()
            ));

            let mut table = Table::new();
            table.add_row(row![
                "Type".cyan(),
                "Path".cyan(),
                "Size".cyan(),
                "Updated".cyan(),
            ]);

            for file in filtered {
                table.add_row(row![
                    if file.is_directory {
                        "dir".blue().bold().to_string()
                    } else {
                        "file".to_string()
                    },
                    file.path,
                    if file.is_directory {
                        "-".bright_black().to_string()
                    } else {
                        format_bytes(file.size)
                    },
                    if file.uploaded_at.is_empty() {
                        "-".bright_black().to_string()
                    } else {
                        format_date(&file.uploaded_at)
                    },
                ]);
            }
            table.printstd();
            Ok(())
        }
    }
}

pub async fn read(
    context: &CommandContext,
    target: &FileTargetArgs,
    remote_path: &str,
) -> Result<()> {
    let resolved = resolve_target(target)?;
    let path = require_non_empty_path(remote_path)?;
    let config = context.require_auth()?;
    let spinner = create_spinner(context.spinner_enabled(), format!("Reading {}...", path));
    let client = ApiClient::new(config);

    let response: FileContentResponse = match resolved {
        FileTarget::Server(server_id) => {
            let endpoint = ApiClient::build_query_path(
                &format!("/api/servers/{}/files/content", server_id),
                &[("path", path)],
            )?;
            client.get(&endpoint).await?
        }
        FileTarget::Template(template_id) => {
            let encoded = ApiClient::encode_path_segments(&path);
            client
                .get(&format!(
                    "/api/templates/{}/files/{}/content",
                    template_id, encoded
                ))
                .await?
        }
    };

    spinner.finish_and_clear();

    if context.json_output() {
        print_json(&response);
        return Ok(());
    }

    print!("{}", response.content);
    if !response.content.ends_with('\n') {
        println!();
    }
    Ok(())
}

pub async fn write(
    context: &CommandContext,
    target: &FileTargetArgs,
    remote_path: &str,
    content: Option<String>,
    file: Option<PathBuf>,
    from_stdin: bool,
) -> Result<()> {
    let resolved = resolve_target(target)?;
    let path = require_non_empty_path(remote_path)?;

    let text = match (content, file, from_stdin) {
        (Some(value), None, false) => value,
        (None, Some(local_path), false) => std::fs::read_to_string(&local_path)?,
        (None, None, true) => {
            let mut buf = String::new();
            std::io::stdin().read_to_string(&mut buf)?;
            buf
        }
        _ => {
            return Err(CliError::Config(
                "Provide exactly one of --content <text>, --file <path>, or --stdin".to_string(),
            ));
        }
    };

    if context.dry_run() {
        print_json(&serde_json::json!({
            "dryRun": true,
            "command": "files.write",
            "path": path,
            "bytes": text.len(),
        }));
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(context.spinner_enabled(), format!("Writing {}...", path));
    let client = ApiClient::new(config);

    match resolved {
        FileTarget::Server(server_id) => {
            let body = serde_json::json!({
                "path": path,
                "content": text,
                "encoding": "utf-8",
            });
            client
                .put::<serde_json::Value, _>(
                    &format!("/api/servers/{}/files/content", server_id),
                    &body,
                )
                .await?;
        }
        FileTarget::Template(template_id) => {
            let encoded = ApiClient::encode_path_segments(&path);
            let body = serde_json::json!({ "content": text });
            client
                .put::<serde_json::Value, _>(
                    &format!("/api/templates/{}/files/{}/content", template_id, encoded),
                    &body,
                )
                .await?;
        }
    }

    spinner.finish_and_clear();

    if context.json_output() {
        print_json(&serde_json::json!({
            "status": "ok",
            "action": "write",
            "path": path,
            "bytes": text.len(),
        }));
    } else {
        print_success(&format!("Wrote {} ({} bytes)", path, text.len()));
    }
    Ok(())
}

pub async fn upload(
    context: &CommandContext,
    target: &FileTargetArgs,
    local_path: &Path,
    remote_dir: Option<String>,
) -> Result<()> {
    let resolved = resolve_target(target)?;
    if !local_path.is_file() {
        return Err(CliError::Config(format!(
            "Local file not found: {}",
            local_path.display()
        )));
    }

    let file_name = local_path
        .file_name()
        .and_then(|value| value.to_str())
        .ok_or_else(|| CliError::Config("Invalid local filename".to_string()))?
        .to_string();
    let target_dir = normalize_remote_path(remote_dir.as_deref().unwrap_or(""));

    if context.dry_run() {
        print_json(&serde_json::json!({
            "dryRun": true,
            "command": "files.upload",
            "localPath": local_path.display().to_string(),
            "targetPath": target_dir,
        }));
        return Ok(());
    }

    let config = context.require_auth()?;
    let bytes = std::fs::read(local_path)?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Uploading {}...", file_name),
    );

    let part = Part::bytes(bytes).file_name(file_name.clone());
    let mut form = Form::new().part("files", part);
    if !target_dir.is_empty() {
        form = form.text("targetPath", target_dir.clone());
    }

    let client = ApiClient::new(config);
    let endpoint = match resolved {
        FileTarget::Server(server_id) => format!("/api/servers/{}/files", server_id),
        FileTarget::Template(template_id) => format!("/api/templates/{}/files", template_id),
    };
    let response: serde_json::Value = client.post_multipart(&endpoint, form).await?;

    spinner.finish_and_clear();

    if context.json_output() {
        print_json(&response);
    } else {
        print_success(&format!(
            "Uploaded {} to {}",
            file_name,
            if target_dir.is_empty() {
                "/"
            } else {
                &target_dir
            }
        ));
    }
    Ok(())
}

pub async fn download(
    context: &CommandContext,
    target: &FileTargetArgs,
    remote_path: &str,
    output: Option<PathBuf>,
) -> Result<()> {
    let resolved = resolve_target(target)?;
    let path = require_non_empty_path(remote_path)?;
    let dest = output.unwrap_or_else(|| {
        let base = path.rsplit('/').next().unwrap_or("download.bin");
        PathBuf::from(base)
    });

    if context.dry_run() {
        print_json(&serde_json::json!({
            "dryRun": true,
            "command": "files.download",
            "path": path,
            "output": dest.display().to_string(),
        }));
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Downloading {}...", path),
    );
    let client = ApiClient::new(config);

    let bytes = match resolved {
        FileTarget::Server(server_id) => {
            let endpoint = ApiClient::build_query_path(
                &format!("/api/servers/{}/files/download", server_id),
                &[("path", path.clone())],
            )?;
            client.get_bytes(&endpoint).await?
        }
        FileTarget::Template(template_id) => {
            let encoded = ApiClient::encode_path_segments(&path);
            client
                .get_bytes(&format!("/api/templates/{}/files/{}", template_id, encoded))
                .await?
        }
    };

    if let Some(parent) = dest.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    std::fs::write(&dest, &bytes)?;

    spinner.finish_and_clear();

    if context.json_output() {
        print_json(&serde_json::json!({
            "status": "ok",
            "action": "download",
            "path": path,
            "output": dest.display().to_string(),
            "bytes": bytes.len(),
        }));
    } else {
        print_success(&format!(
            "Downloaded {} -> {} ({})",
            path,
            dest.display(),
            format_bytes(bytes.len() as i64)
        ));
    }
    Ok(())
}

pub async fn delete(
    context: &CommandContext,
    target: &FileTargetArgs,
    remote_path: &str,
    force: bool,
) -> Result<()> {
    let resolved = resolve_target(target)?;
    let path = require_non_empty_path(remote_path)?;

    if context.dry_run() {
        print_json(&serde_json::json!({
            "dryRun": true,
            "command": "files.delete",
            "path": path,
        }));
        return Ok(());
    }

    if !force && !context.skip_confirmations() {
        let confirmed = Confirm::new()
            .with_prompt(format!("Delete remote path '{}'?", path))
            .default(false)
            .interact()
            .unwrap_or(false);
        if !confirmed {
            return Ok(());
        }
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(context.spinner_enabled(), format!("Deleting {}...", path));
    let client = ApiClient::new(config);

    match resolved {
        FileTarget::Server(server_id) => {
            let endpoint = ApiClient::build_query_path(
                &format!("/api/servers/{}/files", server_id),
                &[("path", path.clone())],
            )?;
            client.delete(&endpoint).await?;
        }
        FileTarget::Template(template_id) => {
            let encoded = ApiClient::encode_path_segments(&path);
            client
                .delete(&format!("/api/templates/{}/files/{}", template_id, encoded))
                .await?;
        }
    }

    spinner.finish_and_clear();

    if context.json_output() {
        print_json(&serde_json::json!({
            "status": "ok",
            "action": "delete",
            "path": path,
        }));
    } else {
        print_success(&format!("Deleted {}", path));
    }
    Ok(())
}

pub async fn mkdir(
    context: &CommandContext,
    target: &FileTargetArgs,
    remote_path: &str,
) -> Result<()> {
    let resolved = resolve_target(target)?;
    let path = require_non_empty_path(remote_path)?;

    if context.dry_run() {
        print_json(&serde_json::json!({
            "dryRun": true,
            "command": "files.mkdir",
            "path": path,
        }));
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Creating directory {}...", path),
    );
    let client = ApiClient::new(config);
    let body = serde_json::json!({ "path": path });

    match resolved {
        FileTarget::Server(server_id) => {
            client
                .post::<serde_json::Value, _>(
                    &format!("/api/servers/{}/files/directories", server_id),
                    &body,
                )
                .await?;
        }
        FileTarget::Template(template_id) => {
            client
                .post::<serde_json::Value, _>(
                    &format!("/api/templates/{}/files/folder", template_id),
                    &body,
                )
                .await?;
        }
    }

    spinner.finish_and_clear();

    if context.json_output() {
        print_json(&serde_json::json!({
            "status": "ok",
            "action": "mkdir",
            "path": path,
        }));
    } else {
        print_success(&format!("Directory '{}' created", path));
    }
    Ok(())
}

#[cfg(test)]
#[path = "files.tests.rs"]
mod tests;
