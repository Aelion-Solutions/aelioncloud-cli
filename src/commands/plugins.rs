use crate::api::ApiClient;
use crate::cli::CommandContext;
use crate::error::{CliError, Result};
use crate::types::{
    AelionPluginsResponse, CustomPluginInstallResponse, CustomPluginPrefetchResponse,
    CustomPluginSourcesResponse, PluginPrefetchResponse,
};
use crate::utils::{create_spinner, print_info, print_json, print_section, print_success};
use colored::Colorize;
use prettytable::{row, Table};
use reqwest::Url;
use serde_json::{json, Value};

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

pub async fn list(context: &CommandContext) -> Result<()> {
    let config = context.require_auth()?;
    let spinner = create_spinner(context.spinner_enabled(), "Fetching plugin catalog...");
    let client = ApiClient::new(config);
    let result: Result<AelionPluginsResponse> = client.get("/api/plugins/aelion").await;
    spinner.finish_and_clear();
    let response = result?;

    if context.json_output() {
        print_json(&response);
        return Ok(());
    }

    if response.packages.is_empty() {
        print_info("No plugin packages found");
        return Ok(());
    }

    print_section(&format!("Plugin Catalog ({})", response.packages.len()));
    let mut table = Table::new();
    table.add_row(row![
        "ID".cyan(),
        "Name".cyan(),
        "Availability".cyan(),
        "Selected".cyan(),
        "Latest".cyan(),
        "Cached".cyan(),
        "Repo".cyan(),
    ]);

    for pkg in response.packages {
        let (selected, latest, cached) = match pkg.status {
            Some(status) => (
                if status.selected_version.is_empty() {
                    "-".to_string()
                } else {
                    status.selected_version
                },
                status
                    .latest_remote_version
                    .unwrap_or_else(|| "-".to_string()),
                status.cached_versions.len().to_string(),
            ),
            None => ("-".to_string(), "-".to_string(), "0".to_string()),
        };
        table.add_row(row![
            pkg.id,
            pkg.display_name,
            pkg.availability,
            selected,
            latest,
            cached,
            pkg.default_github_repo,
        ]);
    }
    table.printstd();
    Ok(())
}

pub async fn prefetch(context: &CommandContext, package: &str) -> Result<()> {
    let encoded_pkg = encode_path_segment("plugin package ID", package)?;

    if context.dry_run() {
        print_json(&json!({
            "dryRun": true,
            "command": "plugins.prefetch",
            "packageId": package,
        }));
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Queueing prefetch for plugin {}...", package),
    );
    let client = ApiClient::new(config);
    let result: Result<PluginPrefetchResponse> = client
        .post(
            &format!("/api/plugins/aelion/{}/prefetch", encoded_pkg),
            &json!({}),
        )
        .await;
    spinner.finish_and_clear();
    let result = result?;

    if context.json_output() {
        print_json(&result);
    } else {
        print_success(&format!(
            "Queued prefetch job {} for plugin {}",
            result.job_id, package
        ));
    }
    Ok(())
}

pub async fn cache_delete(context: &CommandContext, package: &str, version: &str) -> Result<()> {
    let encoded_pkg = encode_path_segment("plugin package ID", package)?;
    let encoded_ver = encode_path_segment("plugin version", version)?;

    if context.dry_run() {
        print_json(&json!({
            "dryRun": true,
            "command": "plugins.cache.delete",
            "packageId": package,
            "version": version,
        }));
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Deleting cached {}@{}...", package, version),
    );
    let client = ApiClient::new(config);
    let result: Result<Value> = client
        .delete_json(&format!(
            "/api/plugins/aelion/{}/cache/{}",
            encoded_pkg, encoded_ver
        ))
        .await;
    spinner.finish_and_clear();
    let result = result?;

    if context.json_output() {
        print_json(&result);
    } else {
        print_success(&format!(
            "Deleted cached version {} for {}",
            version, package
        ));
    }
    Ok(())
}

pub async fn cache_clear(context: &CommandContext, package: &str, mode: &str) -> Result<()> {
    let encoded_pkg = encode_path_segment("plugin package ID", package)?;
    let normalized = mode.trim().to_ascii_lowercase();
    if normalized != "unused" && normalized != "all" {
        return Err(CliError::Config(
            "Invalid cache clear mode. Expected 'unused' or 'all'.".to_string(),
        ));
    }

    if context.dry_run() {
        print_json(&json!({
            "dryRun": true,
            "command": "plugins.cache.clear",
            "packageId": package,
            "mode": normalized,
        }));
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Clearing {} cache entries for {}...", normalized, package),
    );
    let client = ApiClient::new(config);
    let endpoint = ApiClient::build_query_path(
        &format!("/api/plugins/aelion/{}/cache", encoded_pkg),
        &[("mode", normalized.clone())],
    )?;
    let result: Result<Value> = client.delete_json(&endpoint).await;
    spinner.finish_and_clear();
    let result = result?;

    if context.json_output() {
        print_json(&result);
    } else {
        print_success(&format!(
            "Cleared {} cache entries for {}",
            normalized, package
        ));
    }
    Ok(())
}

pub async fn custom_list(context: &CommandContext) -> Result<()> {
    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        "Fetching custom plugin sources...",
    );
    let client = ApiClient::new(config);
    let result: Result<CustomPluginSourcesResponse> = client.get("/api/plugins/custom").await;
    spinner.finish_and_clear();
    let response = result?;

    if context.json_output() {
        print_json(&response);
        return Ok(());
    }

    if response.sources.is_empty() {
        print_info("No custom plugin sources configured");
        return Ok(());
    }

    print_section(&format!(
        "Custom Plugin Sources ({})",
        response.sources.len()
    ));
    let mut table = Table::new();
    table.add_row(row![
        "ID".cyan(),
        "Repo".cyan(),
        "Pinned".cyan(),
        "Enabled".cyan(),
        "Auto".cyan(),
        "Token".cyan(),
        "Softwares".cyan(),
    ]);

    for src in response.sources {
        let pinned = src.pinned_version.unwrap_or_else(|| "latest".to_string());
        let token = if src.token_configured {
            "configured"
        } else if src
            .token_env
            .as_deref()
            .map(|v| !v.is_empty())
            .unwrap_or(false)
        {
            "env"
        } else {
            "none"
        };
        table.add_row(row![
            src.id,
            src.github_repo,
            pinned,
            src.enabled,
            src.auto_install,
            token,
            src.softwares.join(", "),
        ]);
    }
    table.printstd();
    Ok(())
}

pub async fn custom_prefetch(context: &CommandContext, source_id: &str) -> Result<()> {
    let encoded_src = encode_path_segment("custom plugin source ID", source_id)?;

    if context.dry_run() {
        print_json(&json!({
            "dryRun": true,
            "command": "plugins.custom.prefetch",
            "sourceId": source_id,
        }));
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Prefetching custom plugin {}...", source_id),
    );
    let client = ApiClient::new(config);
    let result: Result<CustomPluginPrefetchResponse> = client
        .post(
            &format!("/api/plugins/custom/{}/prefetch", encoded_src),
            &json!({}),
        )
        .await;
    spinner.finish_and_clear();
    let result = result?;

    if context.json_output() {
        print_json(&result);
    } else {
        print_success(&format!(
            "Prefetched custom plugin source {}",
            result.source_id
        ));
    }
    Ok(())
}

pub async fn custom_install(
    context: &CommandContext,
    source_id: &str,
    server_id: &str,
) -> Result<()> {
    let encoded_src = encode_path_segment("custom plugin source ID", source_id)?;
    let encoded_srv = encode_path_segment("server ID", server_id)?;

    if context.dry_run() {
        print_json(&json!({
            "dryRun": true,
            "command": "plugins.custom.install",
            "sourceId": source_id,
            "serverId": server_id,
        }));
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Installing {} on server {}...", source_id, server_id),
    );
    let client = ApiClient::new(config);
    let result: Result<CustomPluginInstallResponse> = client
        .post(
            &format!(
                "/api/plugins/custom/{}/install/{}",
                encoded_src, encoded_srv
            ),
            &json!({}),
        )
        .await;
    spinner.finish_and_clear();
    let result = result?;

    if context.json_output() {
        print_json(&result);
    } else if result.written {
        print_success(&format!(
            "Installed {} ({}) on {} as {}",
            result.source_id, result.version, result.server_id, result.filename
        ));
    } else {
        print_info(&format!(
            "Skipped {} on {} (not applicable or already up to date)",
            result.source_id, result.server_id
        ));
    }
    Ok(())
}

#[cfg(test)]
#[path = "plugins.tests.rs"]
mod tests;
