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
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

enum FileTarget {
    Server { raw_id: String, encoded_id: String },
    Template { raw_id: String, encoded_id: String },
}

/// Validates and percent-encodes a single URL path segment (e.g. a resource ID).
/// Rejects empty/whitespace-only IDs, dot traversal segments (`.` and `..`), and
/// ASCII control characters, then percent-encodes every non-unreserved byte
/// (RFC 3986: `A-Za-z0-9-._~`) so `/`, `?`, `#`, `%`, and spaces cannot alter the
/// endpoint path or inject query/fragment components.
pub(crate) fn encode_path_segment(raw: &str, label: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(CliError::Config(format!("{} cannot be empty", label)));
    }
    if trimmed == "." || trimmed == ".." {
        return Err(CliError::Config(format!("{} cannot be '.' or '..'", label)));
    }
    if trimmed.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return Err(CliError::Config(format!(
            "{} contains invalid control characters",
            label
        )));
    }

    Ok(percent_encode_segment(trimmed))
}

fn percent_encode_segment(segment: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut encoded = String::with_capacity(segment.len());
    for byte in segment.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            encoded.push(byte as char);
        } else {
            encoded.push('%');
            encoded.push(HEX[(byte >> 4) as usize] as char);
            encoded.push(HEX[(byte & 0x0f) as usize] as char);
        }
    }
    encoded
}

fn resolve_target(target: &FileTargetArgs) -> Result<FileTarget> {
    match (target.server.as_deref(), target.template.as_deref()) {
        (Some(id), None) => Ok(FileTarget::Server {
            raw_id: id.trim().to_string(),
            encoded_id: encode_path_segment(id, "Server ID")?,
        }),
        (None, Some(id)) => Ok(FileTarget::Template {
            raw_id: id.trim().to_string(),
            encoded_id: encode_path_segment(id, "Template ID")?,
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
    normalized_path
        .split('/')
        .filter(|segment| !segment.is_empty())
        .map(percent_encode_segment)
        .collect::<Vec<_>>()
        .join("/")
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

fn atomic_write_bytes(dest: &Path, bytes: &[u8]) -> Result<()> {
    let parent = match dest.parent() {
        Some(p) if !p.as_os_str().is_empty() => {
            std::fs::create_dir_all(p)?;
            p
        }
        _ => Path::new("."),
    };

    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    temp.write_all(bytes)?;
    temp.flush()?;
    temp.persist(dest).map_err(|err| {
        CliError::Config(format!(
            "Failed to finalize download to '{}': {}",
            dest.display(),
            err.error
        ))
    })?;
    Ok(())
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

            let mut table = Table::new();
            table.add_row(row![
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
    let target_dir = validate_remote_path(remote_dir.as_deref().unwrap_or(""), true)?;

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

pub async fn download(
    context: &CommandContext,
    target: &FileTargetArgs,
    remote_path: &str,
    output: Option<PathBuf>,
) -> Result<()> {
    let resolved = resolve_target(target)?;
    let path = validate_remote_path(remote_path, false)?;
    let dest = resolve_download_destination(&path, output)?;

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

    let result = match resolved {
        FileTarget::Server { encoded_id, .. } => {
            let endpoint = ApiClient::build_query_path(
                &format!("/api/servers/{}/files/download", encoded_id),
                &[("path", path.clone())],
            )?;
            client.get_bytes(&endpoint).await
        }
        FileTarget::Template { encoded_id, .. } => {
            let encoded = encode_remote_path_segments(&path);
            client
                .get_bytes(&format!("/api/templates/{}/files/{}", encoded_id, encoded))
                .await
        }
    };

    spinner.finish_and_clear();
    let bytes = result?;
    atomic_write_bytes(&dest, &bytes)?;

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
    let path = validate_remote_path(remote_path, false)?;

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
