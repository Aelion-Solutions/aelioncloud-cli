use crate::api::{ApiClient, DEFAULT_MAX_DOWNLOAD_BYTES};
use crate::cli::{CommandContext, FileTargetArgs};
use crate::error::{CliError, Result};
use crate::types::{FileContentResponse, ServerFileEntry, TemplateFilesResult};
use crate::utils::{
    confirm_destructive, create_spinner, create_table, format_bytes, format_date, print_dry_run,
    print_info, print_json, print_section, print_success,
};
use colored::Colorize;
use prettytable::row;
use reqwest::multipart::{Form, Part};
use std::io::Read;
use std::path::{Component, Path, PathBuf};

enum FileTarget {
    Server { raw_id: String, encoded_id: String },
    Template { raw_id: String, encoded_id: String },
}

fn resolve_target(target: &FileTargetArgs) -> Result<FileTarget> {
    match (target.server.as_deref(), target.template.as_deref()) {
        (Some(id), None) => Ok(FileTarget::Server {
            raw_id: id.trim().to_string(),
            encoded_id: ApiClient::encode_path_segment(id)?,
        }),
        (None, Some(id)) => Ok(FileTarget::Template {
            raw_id: id.trim().to_string(),
            encoded_id: ApiClient::encode_path_segment(id)?,
        }),
        _ => Err(CliError::Config(
            "Specify either --server <id> or --template <id>".to_string(),
        )),
    }
}

pub fn normalize_remote_path(raw: &str) -> String {
    let cleaned = raw.trim().replace('\\', "/");
    let mut parts = Vec::new();
    for segment in cleaned.split('/') {
        if segment.is_empty() || segment == "." {
            continue;
        }
        parts.push(segment);
    }
    parts.join("/")
}

fn validate_remote_path(raw: &str, allow_empty: bool) -> Result<String> {
    if raw.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return Err(CliError::Config(
            "Remote file path contains invalid control characters".to_string(),
        ));
    }

    let cleaned = raw.trim().replace('\\', "/");
    if cleaned.len() >= 2
        && cleaned.as_bytes()[0].is_ascii_alphabetic()
        && cleaned.as_bytes()[1] == b':'
    {
        return Err(CliError::Config(
            "Remote file path must be relative and cannot contain a drive prefix".to_string(),
        ));
    }

    let normalized = normalize_remote_path(&cleaned);
    if normalized.split('/').any(|segment| segment == "..") {
        return Err(CliError::Config(
            "Remote file path must not contain '..' traversal segments".to_string(),
        ));
    }

    if !allow_empty && normalized.is_empty() {
        return Err(CliError::Config(
            "Remote file path cannot be empty".to_string(),
        ));
    }

    Ok(normalized)
}

fn encode_remote_path_segments(normalized_path: &str) -> String {
    ApiClient::encode_path_segments(normalized_path)
}

fn resolve_download_destination(remote_path: &str, output: Option<PathBuf>) -> Result<PathBuf> {
    let dest = match output {
        Some(path) => {
            if path.as_os_str().is_empty() {
                return Err(CliError::Config(
                    "Local download destination cannot be empty".to_string(),
                ));
            }
            if path
                .components()
                .any(|component| matches!(component, Component::ParentDir))
            {
                return Err(CliError::Config(
                    "Local download destination must not contain '..' path traversal segments"
                        .to_string(),
                ));
            }
            path
        }
        None => {
            let base = remote_path
                .rsplit('/')
                .next()
                .filter(|name| !name.is_empty())
                .ok_or_else(|| {
                    CliError::Config(
                        "Could not determine local filename from remote path".to_string(),
                    )
                })?;
            if base == "."
                || base == ".."
                || base.contains('\\')
                || base.contains('/')
                || base.contains(':')
                || base.bytes().any(|b| b < 0x20 || b == 0x7f)
            {
                return Err(CliError::Config(format!(
                    "Unsafe default download filename derived from remote path: '{}'",
                    base
                )));
            }
            PathBuf::from(base)
        }
    };

    if let Ok(meta) = std::fs::symlink_metadata(&dest) {
        if meta.file_type().is_symlink() {
            return Err(CliError::Config(format!(
                "Refusing to write download through symlink: {}",
                dest.display()
            )));
        }
        if meta.is_dir() {
            return Err(CliError::Config(format!(
                "Local download destination is a directory: {}",
                dest.display()
            )));
        }
    }

    Ok(dest)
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
    let path = validate_remote_path(remote_path.as_deref().unwrap_or(""), true)?;
    let config = context.require_auth()?;
    let spinner = create_spinner(context.spinner_enabled(), "Listing remote files...");
    let client = ApiClient::new(config);

    match resolved {
        FileTarget::Server { raw_id, encoded_id } => {
            let endpoint = if path.is_empty() {
                format!("/api/servers/{}/files", encoded_id)
            } else {
                ApiClient::build_query_path(
                    &format!("/api/servers/{}/files", encoded_id),
                    &[("path", path.clone())],
                )?
            };
            let result = client.get::<serde_json::Value>(&endpoint).await;
            spinner.finish_and_clear();
            let raw = result?;
            let entries = parse_server_file_list(raw)?;

            if context.json_output() {
                print_json(&entries);
                return Ok(());
            }

            if entries.is_empty() {
                print_info("Directory is empty");
                return Ok(());
            }

            let title = if path.is_empty() {
                format!("Files: {} (/)", raw_id)
            } else {
                format!("Files: {} (/{})", raw_id, path)
            };
            print_section(&title);

            let mut table = create_table();
            table.set_titles(row![
                "Type".cyan(),
                "Name".cyan(),
                "Size".cyan(),
                "Modified".cyan(),
            ]);

            for entry in entries {
                let is_dir = entry.type_.eq_ignore_ascii_case("directory")
                    || entry.type_.eq_ignore_ascii_case("dir");
                let kind = if is_dir {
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
                    if is_dir {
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
        FileTarget::Template { raw_id, encoded_id } => {
            let result = client
                .get::<TemplateFilesResult>(&format!("/api/templates/{}/files", encoded_id))
                .await;
            spinner.finish_and_clear();
            let listing = result?;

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

            print_section(&format!("Template Files: {} ({})", raw_id, filtered.len()));

            let mut table = create_table();
            table.set_titles(row![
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
    let path = validate_remote_path(remote_path, false)?;
    let config = context.require_auth()?;
    let spinner = create_spinner(context.spinner_enabled(), format!("Reading {}...", path));
    let client = ApiClient::new(config);

    let result: Result<FileContentResponse> = match resolved {
        FileTarget::Server { encoded_id, .. } => {
            let endpoint = ApiClient::build_query_path(
                &format!("/api/servers/{}/files/content", encoded_id),
                &[("path", path)],
            )?;
            client.get(&endpoint).await
        }
        FileTarget::Template { encoded_id, .. } => {
            let encoded = encode_remote_path_segments(&path);
            client
                .get(&format!(
                    "/api/templates/{}/files/{}/content",
                    encoded_id, encoded
                ))
                .await
        }
    };

    spinner.finish_and_clear();
    let response = result?;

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
    let path = validate_remote_path(remote_path, false)?;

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
        print_dry_run(
            context,
            &format!("Would write {} bytes to '{}'", text.len(), path),
            &serde_json::json!({
                "dryRun": true,
                "command": "files.write",
                "path": path,
                "bytes": text.len(),
            }),
        );
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(context.spinner_enabled(), format!("Writing {}...", path));
    let client = ApiClient::new(config);

    let result: Result<serde_json::Value> = match resolved {
        FileTarget::Server { encoded_id, .. } => {
            let body = serde_json::json!({
                "path": path,
                "content": text,
                "encoding": "utf-8",
            });
            client
                .put(&format!("/api/servers/{}/files/content", encoded_id), &body)
                .await
        }
        FileTarget::Template { encoded_id, .. } => {
            let encoded = encode_remote_path_segments(&path);
            let body = serde_json::json!({ "content": text });
            client
                .put(
                    &format!("/api/templates/{}/files/{}/content", encoded_id, encoded),
                    &body,
                )
                .await
        }
    };

    spinner.finish_and_clear();
    result?;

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
    remote_name: Option<String>,
) -> Result<()> {
    let resolved = resolve_target(target)?;
    if !local_path.is_file() {
        return Err(CliError::Config(format!(
            "Local file not found: {}",
            local_path.display()
        )));
    }

    let file_name = match remote_name {
        Some(name) => {
            let trimmed = name.trim();
            if trimmed.is_empty()
                || trimmed.contains('/')
                || trimmed.contains('\\')
                || trimmed == "."
                || trimmed == ".."
            {
                return Err(CliError::Config(
                    "Destination filename must be a plain filename without path separators"
                        .to_string(),
                ));
            }
            trimmed.to_string()
        }
        None => local_path
            .file_name()
            .and_then(|value| value.to_str())
            .ok_or_else(|| CliError::Config("Invalid local filename".to_string()))?
            .to_string(),
    };
    let target_dir = validate_remote_path(remote_dir.as_deref().unwrap_or(""), true)?;

    if context.dry_run() {
        print_dry_run(
            context,
            &format!(
                "Would upload '{}' as '{}' to '{}'",
                local_path.display(),
                file_name,
                if target_dir.is_empty() {
                    "/"
                } else {
                    &target_dir
                }
            ),
            &serde_json::json!({
                "dryRun": true,
                "command": "files.upload",
                "localPath": local_path.display().to_string(),
                "fileName": file_name,
                "targetPath": target_dir,
            }),
        );
        return Ok(());
    }

    let config = context.require_auth()?;
    let file = tokio::fs::File::open(local_path).await?;
    let file_size = file.metadata().await?.len();
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Uploading {}...", file_name),
    );

    let part = Part::stream_with_length(file, file_size).file_name(file_name.clone());
    let mut form = Form::new().part("files", part);
    if !target_dir.is_empty() {
        form = form.text("targetPath", target_dir.clone());
    }

    let client = ApiClient::new(config);
    let endpoint = match resolved {
        FileTarget::Server { encoded_id, .. } => format!("/api/servers/{}/files", encoded_id),
        FileTarget::Template { encoded_id, .. } => format!("/api/templates/{}/files", encoded_id),
    };
    let result = client
        .post_multipart::<serde_json::Value>(&endpoint, form)
        .await;
    spinner.finish_and_clear();
    let response = result?;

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

pub async fn upload_zip(
    context: &CommandContext,
    target: &FileTargetArgs,
    zip_path: &Path,
    remote_dir: Option<String>,
    clear: bool,
    force: bool,
) -> Result<()> {
    let resolved = resolve_target(target)?;
    if !zip_path.is_file() {
        return Err(CliError::Config(format!(
            "ZIP file not found: {}",
            zip_path.display()
        )));
    }
    let target_dir = validate_remote_path(remote_dir.as_deref().unwrap_or(""), true)?;
    // The template endpoint has no target directory: it always extracts into (and clears)
    // the template root.
    if matches!(resolved, FileTarget::Template { .. }) && !target_dir.is_empty() {
        return Err(CliError::Config(
            "--remote-dir is not supported for templates; the archive is always extracted into the template root"
                .to_string(),
        ));
    }
    let display_dir = if target_dir.is_empty() {
        "/"
    } else {
        target_dir.as_str()
    };
    let file_name = zip_path
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("archive.zip")
        .to_string();

    if context.dry_run() {
        print_dry_run(
            context,
            &format!(
                "Would {}upload and extract '{}' to '{}'",
                if clear {
                    "clear existing files, then "
                } else {
                    ""
                },
                zip_path.display(),
                display_dir
            ),
            &serde_json::json!({
                "dryRun": true,
                "command": "files.upload-zip",
                "file": zip_path.display().to_string(),
                "targetPath": target_dir,
                "clearExisting": clear,
            }),
        );
        return Ok(());
    }

    if clear
        && !confirm_destructive(
            context,
            force,
            format!(
                "Delete all existing files in '{}' before extracting '{}'?",
                display_dir, file_name
            ),
        )?
    {
        print_info("Upload cancelled");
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
        .file_name(file_name.clone())
        .mime_str("application/zip")
        .map_err(|err| CliError::Config(format!("Failed to build multipart upload: {}", err)))?;
    let mut form = Form::new().part("zipFile", part);
    if !target_dir.is_empty() {
        form = form.text("targetPath", target_dir.clone());
    }
    if clear {
        form = form.text("clearExisting", "true");
    }

    let client = ApiClient::new(config);
    let endpoint = match resolved {
        FileTarget::Server { encoded_id, .. } => {
            format!("/api/servers/{}/files/extract-zip", encoded_id)
        }
        FileTarget::Template { encoded_id, .. } => {
            format!("/api/templates/{}/files/extract-zip", encoded_id)
        }
    };
    let result = client
        .post_multipart::<serde_json::Value>(&endpoint, form)
        .await;
    spinner.finish_and_clear();
    let response = result?;

    if context.json_output() {
        print_json(&response);
    } else {
        print_success(&format!("Extracted {} into {}", file_name, display_dir));
    }
    Ok(())
}

pub async fn download(
    context: &CommandContext,
    target: &FileTargetArgs,
    remote_path: &str,
    output: Option<PathBuf>,
) -> Result<()> {
    download_with_limit(
        context,
        target,
        remote_path,
        output,
        DEFAULT_MAX_DOWNLOAD_BYTES,
    )
    .await
}

pub(crate) async fn download_with_limit(
    context: &CommandContext,
    target: &FileTargetArgs,
    remote_path: &str,
    output: Option<PathBuf>,
    max_bytes: u64,
) -> Result<()> {
    let resolved = resolve_target(target)?;
    let path = validate_remote_path(remote_path, false)?;
    let dest = resolve_download_destination(&path, output)?;

    if context.dry_run() {
        print_dry_run(
            context,
            &format!("Would download '{}' to '{}'", path, dest.display()),
            &serde_json::json!({
                "dryRun": true,
                "command": "files.download",
                "path": path,
                "output": dest.display().to_string(),
            }),
        );
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Downloading {}...", path),
    );
    let client = ApiClient::new(config);

    let result = match resolved {
        FileTarget::Server { encoded_id, .. } => {
            let endpoint = ApiClient::build_query_path(
                &format!("/api/servers/{}/files/download", encoded_id),
                &[("path", path.clone())],
            )?;
            client.download_to_path(&endpoint, &dest, max_bytes).await
        }
        FileTarget::Template { encoded_id, .. } => {
            let encoded = encode_remote_path_segments(&path);
            client
                .download_to_path(
                    &format!("/api/templates/{}/files/{}", encoded_id, encoded),
                    &dest,
                    max_bytes,
                )
                .await
        }
    };

    spinner.finish_and_clear();
    let written_bytes = result?;

    if context.json_output() {
        print_json(&serde_json::json!({
            "status": "ok",
            "action": "download",
            "path": path,
            "output": dest.display().to_string(),
            "bytes": written_bytes,
        }));
    } else {
        print_success(&format!(
            "Downloaded {} -> {} ({})",
            path,
            dest.display(),
            format_bytes(i64::try_from(written_bytes).unwrap_or(i64::MAX))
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
    let path = validate_remote_path(remote_path, false)?;

    if context.dry_run() {
        print_dry_run(
            context,
            &format!("Would delete remote path '{}'", path),
            &serde_json::json!({
                "dryRun": true,
                "command": "files.delete",
                "path": path,
            }),
        );
        return Ok(());
    }

    if !confirm_destructive(context, force, format!("Delete remote path '{}'?", path))? {
        print_info("Deletion cancelled");
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(context.spinner_enabled(), format!("Deleting {}...", path));
    let client = ApiClient::new(config);

    let result = match resolved {
        FileTarget::Server { encoded_id, .. } => {
            let endpoint = ApiClient::build_query_path(
                &format!("/api/servers/{}/files", encoded_id),
                &[("path", path.clone())],
            )?;
            client.delete(&endpoint).await
        }
        FileTarget::Template { encoded_id, .. } => {
            let encoded = encode_remote_path_segments(&path);
            client
                .delete(&format!("/api/templates/{}/files/{}", encoded_id, encoded))
                .await
        }
    };

    spinner.finish_and_clear();
    result?;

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
    let path = validate_remote_path(remote_path, false)?;

    if context.dry_run() {
        print_dry_run(
            context,
            &format!("Would create remote directory '{}'", path),
            &serde_json::json!({
                "dryRun": true,
                "command": "files.mkdir",
                "path": path,
            }),
        );
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Creating directory {}...", path),
    );
    let client = ApiClient::new(config);
    let body = serde_json::json!({ "path": path });

    let result: Result<serde_json::Value> = match resolved {
        FileTarget::Server { encoded_id, .. } => {
            client
                .post(
                    &format!("/api/servers/{}/files/directories", encoded_id),
                    &body,
                )
                .await
        }
        FileTarget::Template { encoded_id, .. } => {
            client
                .post(
                    &format!("/api/templates/{}/files/folder", encoded_id),
                    &body,
                )
                .await
        }
    };

    spinner.finish_and_clear();
    result?;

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
