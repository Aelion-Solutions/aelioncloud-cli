use crate::api::ApiClient;
use crate::cli::{
    CommandContext, CustomPluginAddArgs, CustomPluginProvider, CustomPluginUpdateArgs,
    PluginRollbackArgs, PluginScopeArgs,
};
use crate::error::{CliError, Result};
use crate::types::{
    AelionPluginsResponse, CustomPluginInstallResponse, CustomPluginPrefetchResponse,
    CustomPluginSource, CustomPluginSourceResponse, CustomPluginSourceUpsertRequest,
    CustomPluginSourcesResponse, PluginInventoryResponse, PluginPinRequest, PluginPrefetchResponse,
    PluginRollbackRequest, PluginScope,
};
use crate::utils::{
    confirm_destructive, create_spinner, create_table, format_bytes, print_dry_run, print_info,
    print_json, print_section, print_success, print_warn, truncate,
};
use colored::Colorize;
use prettytable::row;
use serde_json::{json, Value};
use std::collections::BTreeMap;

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
    let mut table = create_table();
    table.set_titles(row![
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
    let encoded_pkg = ApiClient::encode_path_segment(package)?;

    if context.dry_run() {
        print_dry_run(
            context,
            &format!("Would queue prefetch for plugin '{}'", package),
            &json!({
                "dryRun": true,
                "command": "plugins.prefetch",
                "packageId": package,
            }),
        );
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
    let encoded_pkg = ApiClient::encode_path_segment(package)?;
    let encoded_ver = ApiClient::encode_path_segment(version)?;

    if context.dry_run() {
        print_dry_run(
            context,
            &format!("Would delete cached plugin {}@{}", package, version),
            &json!({
                "dryRun": true,
                "command": "plugins.cache.delete",
                "packageId": package,
                "version": version,
            }),
        );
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
    let encoded_pkg = ApiClient::encode_path_segment(package)?;
    let normalized = mode.trim().to_ascii_lowercase();
    if normalized != "unused" && normalized != "all" {
        return Err(CliError::Config(
            "Invalid cache clear mode. Expected 'unused' or 'all'.".to_string(),
        ));
    }

    if context.dry_run() {
        print_dry_run(
            context,
            &format!("Would clear {} cache entries for '{}'", normalized, package),
            &json!({
                "dryRun": true,
                "command": "plugins.cache.clear",
                "packageId": package,
                "mode": normalized,
            }),
        );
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
    let mut table = create_table();
    table.set_titles(row![
        "ID".cyan(),
        "Provider".cyan(),
        "Source".cyan(),
        "Pinned".cyan(),
        "Enabled".cyan(),
        "Auto".cyan(),
        "Auth".cyan(),
        "Softwares".cyan(),
    ]);

    for src in response.sources {
        let provider = src.effective_provider().to_string();
        let target = truncate(&src.display_target(), 44);
        let pinned = src
            .pinned_version
            .as_deref()
            .filter(|v| !v.trim().is_empty())
            .unwrap_or("latest")
            .to_string();
        let auth_label = format_custom_auth_label(&src);
        table.add_row(row![
            src.id,
            provider,
            target,
            pinned,
            src.enabled,
            src.auto_install,
            auth_label,
            src.softwares.join(", "),
        ]);
    }
    table.printstd();
    Ok(())
}

fn format_custom_auth_label(src: &CustomPluginSource) -> &'static str {
    let has_env = src
        .token_env
        .as_deref()
        .is_some_and(|v| !v.trim().is_empty())
        || src
            .username_env
            .as_deref()
            .is_some_and(|v| !v.trim().is_empty());
    match (src.username_configured, src.token_configured) {
        (true, true) => "user+token",
        (false, true) => "token",
        (true, false) => "user",
        (false, false) if has_env => "env",
        (false, false) => "none",
    }
}

fn parse_kv_mappings(raw_entries: &[String], flag_name: &str) -> Result<BTreeMap<String, String>> {
    let mut map = BTreeMap::new();
    for raw in raw_entries {
        let Some((key, value)) = raw.split_once('=') else {
            return Err(CliError::Config(format!(
                "Invalid {} value '{}': expected SOFTWARE=VALUE",
                flag_name, raw
            )));
        };
        let sw = key.trim().to_ascii_uppercase();
        let val = value.trim();
        if sw.is_empty() || val.is_empty() {
            return Err(CliError::Config(format!(
                "Invalid {} value '{}': software and value must be non-empty",
                flag_name, raw
            )));
        }
        map.insert(sw, val.to_string());
    }
    Ok(map)
}

fn trim_non_empty(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_string)
}

fn validate_custom_source_request(req: &CustomPluginSourceUpsertRequest) -> Result<()> {
    let id = req.id.trim();
    if id.is_empty()
        || id.len() > 64
        || !id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        || id.starts_with('-')
    {
        return Err(CliError::Config(format!(
            "Invalid custom plugin ID '{}': expected lowercase letters, digits, and hyphens",
            req.id
        )));
    }

    match req.provider.as_str() {
        "github" => {
            if req
                .github_repo
                .as_deref()
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .is_none()
            {
                return Err(CliError::Config(
                    "--repo <owner/repo> is required for --provider github".to_string(),
                ));
            }
            if req.asset_prefixes.is_empty() {
                return Err(CliError::Config(
                    "At least one --asset-prefix SOFTWARE=PREFIX is required for --provider github"
                        .to_string(),
                ));
            }
        }
        "forgejo" => {
            let base = req
                .base_url
                .as_deref()
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .ok_or_else(|| {
                    CliError::Config(
                        "--base-url <https://...> is required for --provider forgejo".to_string(),
                    )
                })?;
            if !base.starts_with("https://") {
                return Err(CliError::Config(
                    "--base-url must use https:// for --provider forgejo".to_string(),
                ));
            }
            if req
                .repo
                .as_deref()
                .or(req.github_repo.as_deref())
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .is_none()
            {
                return Err(CliError::Config(
                    "--repo <owner/repo> is required for --provider forgejo".to_string(),
                ));
            }
            if req.asset_prefixes.is_empty() {
                return Err(CliError::Config(
                    "At least one --asset-prefix SOFTWARE=PREFIX is required for --provider forgejo"
                        .to_string(),
                ));
            }
        }
        "maven" => {
            let url = req
                .maven_repo_url
                .as_deref()
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .ok_or_else(|| {
                    CliError::Config(
                        "--maven-repo-url <https://...> is required for --provider maven"
                            .to_string(),
                    )
                })?;
            if !url.starts_with("https://") {
                return Err(CliError::Config(
                    "--maven-repo-url must use https:// for --provider maven".to_string(),
                ));
            }
            if req
                .group_id
                .as_deref()
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .is_none()
            {
                return Err(CliError::Config(
                    "--group-id <group.id> is required for --provider maven".to_string(),
                ));
            }
            if req.artifacts.is_empty() {
                return Err(CliError::Config(
                    "At least one --artifact SOFTWARE=ARTIFACT is required for --provider maven"
                        .to_string(),
                ));
            }
        }
        other => {
            return Err(CliError::Config(format!(
                "Unsupported custom plugin provider '{}': expected github, forgejo, or maven",
                other
            )));
        }
    }

    Ok(())
}

fn resolve_softwares(
    explicit: &[String],
    provider: &str,
    asset_prefixes: &BTreeMap<String, String>,
    artifacts: &BTreeMap<String, String>,
) -> Vec<String> {
    if !explicit.is_empty() {
        return explicit
            .iter()
            .map(|s| s.trim().to_ascii_uppercase())
            .filter(|s| !s.is_empty())
            .collect();
    }
    if provider == "maven" {
        artifacts.keys().cloned().collect()
    } else {
        asset_prefixes.keys().cloned().collect()
    }
}

pub async fn custom_add(context: &CommandContext, args: &CustomPluginAddArgs) -> Result<()> {
    let provider = args.provider.as_str().to_string();
    let asset_prefixes = parse_kv_mappings(&args.asset_prefixes, "--asset-prefix")?;
    let cleanup_prefix = parse_kv_mappings(&args.cleanup_prefixes, "--cleanup-prefix")?;
    let artifacts = parse_kv_mappings(&args.artifacts, "--artifact")?;
    let softwares = resolve_softwares(&args.softwares, &provider, &asset_prefixes, &artifacts);

    let id = args.id.trim().to_string();
    let display_name = trim_non_empty(args.display_name.as_deref()).unwrap_or_else(|| id.clone());
    let repo_val = trim_non_empty(args.repo.as_deref());
    let (github_repo, repo) = match args.provider {
        CustomPluginProvider::Github => (repo_val, None),
        CustomPluginProvider::Forgejo => (None, repo_val),
        CustomPluginProvider::Maven => (None, None),
    };

    let request = CustomPluginSourceUpsertRequest {
        id: id.clone(),
        display_name,
        provider: provider.clone(),
        github_repo,
        base_url: trim_non_empty(args.base_url.as_deref()),
        repo,
        maven_repo_url: trim_non_empty(args.maven_repo_url.as_deref()),
        group_id: trim_non_empty(args.group_id.as_deref()),
        artifacts,
        classifier: trim_non_empty(args.classifier.as_deref()),
        pinned_version: trim_non_empty(args.pinned_version.as_deref()),
        username_env: trim_non_empty(args.username_env.as_deref()),
        username: trim_non_empty(args.username.as_deref()),
        token_env: trim_non_empty(args.token_env.as_deref()),
        token: trim_non_empty(args.token.as_deref()),
        clear_token: None,
        clear_username: None,
        softwares,
        asset_prefixes,
        cleanup_prefix,
        enabled: !args.disabled,
        auto_install: args.auto_install,
    };

    validate_custom_source_request(&request)?;

    if context.dry_run() {
        print_dry_run(
            context,
            &format!("Would add {} custom plugin source '{}'", provider, id),
            &json!({
                "dryRun": true,
                "command": "plugins.custom.add",
                "payload": request.redacted_for_display(),
            }),
        );
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Adding custom plugin source '{}'...", id),
    );
    let client = ApiClient::new(config);
    let result: Result<CustomPluginSourceResponse> =
        client.post("/api/plugins/custom", &request).await;
    spinner.finish_and_clear();
    let created = result?;

    if context.json_output() {
        print_json(&created);
    } else {
        print_success(&format!(
            "Added {} custom plugin source '{}' ({})",
            created.source.effective_provider(),
            created.source.id,
            created.source.display_target()
        ));
    }
    Ok(())
}

pub async fn custom_update(context: &CommandContext, args: &CustomPluginUpdateArgs) -> Result<()> {
    let encoded_src = ApiClient::encode_path_segment(&args.source_id)?;
    let source_id = args.source_id.trim();

    let new_asset_prefixes = parse_kv_mappings(&args.asset_prefixes, "--asset-prefix")?;
    let new_cleanup_prefixes = parse_kv_mappings(&args.cleanup_prefixes, "--cleanup-prefix")?;
    let new_artifacts = parse_kv_mappings(&args.artifacts, "--artifact")?;

    let config = context.require_auth()?;
    let client = ApiClient::new(config);
    let list_spinner = create_spinner(
        context.spinner_enabled(),
        format!("Loading custom plugin source '{}'...", source_id),
    );
    let existing_list: Result<CustomPluginSourcesResponse> =
        client.get("/api/plugins/custom").await;
    list_spinner.finish_and_clear();
    let existing = existing_list?
        .sources
        .into_iter()
        .find(|s| s.id == source_id)
        .ok_or_else(|| {
            CliError::NotFound(format!("Custom plugin source '{}' not found", source_id))
        })?;

    let provider = args
        .provider
        .map(CustomPluginProvider::as_str)
        .unwrap_or_else(|| existing.effective_provider())
        .to_string();

    let display_name = trim_non_empty(args.display_name.as_deref()).unwrap_or_else(|| {
        if existing.display_name.is_empty() {
            existing.id.clone()
        } else {
            existing.display_name.clone()
        }
    });

    let repo_override = trim_non_empty(args.repo.as_deref());
    let (github_repo, repo) = match provider.as_str() {
        "github" => (
            repo_override.or_else(|| trim_non_empty(Some(existing.github_repo.as_str()))),
            None,
        ),
        "forgejo" => (
            None,
            repo_override
                .or_else(|| trim_non_empty(existing.repo.as_deref()))
                .or_else(|| trim_non_empty(Some(existing.github_repo.as_str()))),
        ),
        _ => (None, None),
    };

    let base_url = trim_non_empty(args.base_url.as_deref()).or(existing.base_url);
    let maven_repo_url = trim_non_empty(args.maven_repo_url.as_deref()).or(existing.maven_repo_url);
    let group_id = trim_non_empty(args.group_id.as_deref()).or(existing.group_id);
    let classifier = match args.classifier.as_deref() {
        Some(raw) => trim_non_empty(Some(raw)),
        None => existing.classifier,
    };
    let pinned_version = match args.pinned_version.as_deref() {
        Some(raw) => trim_non_empty(Some(raw)),
        None => existing.pinned_version,
    };
    let username_env = match args.username_env.as_deref() {
        Some(raw) => trim_non_empty(Some(raw)),
        None => existing.username_env,
    };
    let token_env = match args.token_env.as_deref() {
        Some(raw) => trim_non_empty(Some(raw)),
        None => existing.token_env,
    };

    let asset_prefixes = if new_asset_prefixes.is_empty() {
        existing.asset_prefixes
    } else {
        new_asset_prefixes
    };
    let cleanup_prefix = if new_cleanup_prefixes.is_empty() {
        existing.cleanup_prefix
    } else {
        new_cleanup_prefixes
    };
    let artifacts = if new_artifacts.is_empty() {
        existing.artifacts
    } else {
        new_artifacts
    };
    let softwares = if !args.softwares.is_empty() {
        resolve_softwares(&args.softwares, &provider, &asset_prefixes, &artifacts)
    } else if !existing.softwares.is_empty() {
        existing.softwares
    } else {
        resolve_softwares(&[], &provider, &asset_prefixes, &artifacts)
    };

    let request = CustomPluginSourceUpsertRequest {
        id: existing.id,
        display_name,
        provider: provider.clone(),
        github_repo,
        base_url,
        repo,
        maven_repo_url,
        group_id,
        artifacts,
        classifier,
        pinned_version,
        username_env,
        username: trim_non_empty(args.username.as_deref()),
        token_env,
        token: trim_non_empty(args.token.as_deref()),
        clear_token: args.clear_token.then_some(true),
        clear_username: args.clear_username.then_some(true),
        softwares,
        asset_prefixes,
        cleanup_prefix,
        enabled: args.enabled.unwrap_or(existing.enabled),
        auto_install: args.auto_install.unwrap_or(existing.auto_install),
    };

    validate_custom_source_request(&request)?;

    if context.dry_run() {
        print_dry_run(
            context,
            &format!("Would update custom plugin source '{}'", source_id),
            &json!({
                "dryRun": true,
                "command": "plugins.custom.update",
                "sourceId": source_id,
                "payload": request.redacted_for_display(),
            }),
        );
        return Ok(());
    }

    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Updating custom plugin source '{}'...", source_id),
    );
    let result: Result<CustomPluginSourceResponse> = client
        .put(&format!("/api/plugins/custom/{}", encoded_src), &request)
        .await;
    spinner.finish_and_clear();
    let updated = result?;

    if context.json_output() {
        print_json(&updated);
    } else {
        print_success(&format!(
            "Updated {} custom plugin source '{}' ({})",
            updated.source.effective_provider(),
            updated.source.id,
            updated.source.display_target()
        ));
    }
    Ok(())
}

pub async fn custom_delete(context: &CommandContext, source_id: &str, force: bool) -> Result<()> {
    let encoded_src = ApiClient::encode_path_segment(source_id)?;

    if context.dry_run() {
        print_dry_run(
            context,
            &format!("Would delete custom plugin source '{}'", source_id),
            &json!({
                "dryRun": true,
                "command": "plugins.custom.delete",
                "sourceId": source_id,
            }),
        );
        return Ok(());
    }

    if !confirm_destructive(
        context,
        force,
        format!("Delete custom plugin source '{}'?", source_id),
    )? {
        print_info("Deletion cancelled");
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Deleting custom plugin source '{}'...", source_id),
    );
    let client = ApiClient::new(config);
    let result = client
        .delete(&format!("/api/plugins/custom/{}", encoded_src))
        .await;
    spinner.finish_and_clear();
    result?;

    if context.json_output() {
        print_json(&json!({
            "status": "deleted",
            "sourceId": source_id,
        }));
    } else {
        print_success(&format!("Deleted custom plugin source '{}'", source_id));
    }
    Ok(())
}

pub async fn custom_prefetch(context: &CommandContext, source_id: &str) -> Result<()> {
    let encoded_src = ApiClient::encode_path_segment(source_id)?;

    if context.dry_run() {
        print_dry_run(
            context,
            &format!("Would prefetch custom plugin source '{}'", source_id),
            &json!({
                "dryRun": true,
                "command": "plugins.custom.prefetch",
                "sourceId": source_id,
            }),
        );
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
    let encoded_src = ApiClient::encode_path_segment(source_id)?;
    let encoded_srv = ApiClient::encode_path_segment(server_id)?;

    if context.dry_run() {
        print_dry_run(
            context,
            &format!(
                "Would install custom plugin '{}' onto server {}",
                source_id, server_id
            ),
            &json!({
                "dryRun": true,
                "command": "plugins.custom.install",
                "sourceId": source_id,
                "serverId": server_id,
            }),
        );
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

pub async fn pin(context: &CommandContext, id: &str, version: &str) -> Result<()> {
    let encoded_id = ApiClient::encode_path_segment(id)?;
    let trimmed = version.trim();
    if trimmed.is_empty() {
        return Err(CliError::Config(
            "Version cannot be empty (pass 'latest' to unpin)".to_string(),
        ));
    }
    let effective_version = if trimmed.eq_ignore_ascii_case("latest") {
        String::new()
    } else {
        trimmed.to_string()
    };
    let req = PluginPinRequest {
        version: effective_version.clone(),
    };

    if context.dry_run() {
        let action_desc = if effective_version.is_empty() {
            format!("Would unpin plugin '{}' to track latest", id)
        } else {
            format!("Would pin plugin '{}' to version {}", id, effective_version)
        };
        print_dry_run(
            context,
            &action_desc,
            &json!({
                "dryRun": true,
                "command": "plugins.pin",
                "packageId": id,
                "payload": req,
            }),
        );
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Updating version pin for plugin {}...", id),
    );
    let client = ApiClient::new(config);
    let result: Result<Value> = client
        .put(&format!("/api/plugins/aelion/{}/pin", encoded_id), &req)
        .await;
    spinner.finish_and_clear();
    let res = result?;

    if context.json_output() {
        print_json(&res);
    } else if effective_version.is_empty() {
        print_success(&format!("Plugin '{}' unpinned (tracking latest)", id));
    } else {
        print_success(&format!(
            "Plugin '{}' pinned to version {}",
            id, effective_version
        ));
    }
    Ok(())
}

fn clean_list(items: &[String], uppercase: bool) -> Vec<String> {
    items
        .iter()
        .map(|s| {
            let t = s.trim();
            if uppercase {
                t.to_ascii_uppercase()
            } else {
                t.to_string()
            }
        })
        .filter(|s| !s.is_empty())
        .collect()
}

pub async fn scope(context: &CommandContext, args: &PluginScopeArgs) -> Result<()> {
    let encoded_id = ApiClient::encode_path_segment(&args.id)?;
    let mode = args.mode.trim().to_ascii_lowercase();
    if !matches!(mode.as_str(), "global" | "scoped" | "manual") {
        return Err(CliError::Config(
            "--mode must be one of: global, scoped, manual".to_string(),
        ));
    }

    let payload = PluginScope {
        mode: mode.clone(),
        group_types: clean_list(&args.group_types, true),
        group_ids: clean_list(&args.group_ids, false),
        tags: clean_list(&args.tags, false),
        server_ids: clean_list(&args.server_ids, false),
        exclude_group_ids: clean_list(&args.exclude_group_ids, false),
        exclude_tags: clean_list(&args.exclude_tags, false),
    };

    if context.dry_run() {
        print_dry_run(
            context,
            &format!(
                "Would set scope for plugin '{}' to mode '{}'",
                args.id, mode
            ),
            &json!({
                "dryRun": true,
                "command": "plugins.scope",
                "packageId": args.id,
                "payload": payload,
            }),
        );
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Updating scope for plugin {}...", args.id),
    );
    let client = ApiClient::new(config);
    let result: Result<Value> = client
        .put(
            &format!("/api/plugins/aelion/{}/scope", encoded_id),
            &payload,
        )
        .await;
    spinner.finish_and_clear();
    let res = result?;

    if context.json_output() {
        print_json(&res);
    } else {
        print_success(&format!(
            "Updated scope for plugin '{}' (mode: {})",
            args.id, mode
        ));
    }
    Ok(())
}

pub async fn rollback(context: &CommandContext, args: &PluginRollbackArgs) -> Result<()> {
    let encoded_id = ApiClient::encode_path_segment(&args.id)?;
    let target_version = args
        .version
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_string);
    let req = PluginRollbackRequest {
        target_version: target_version.clone(),
        rollout_affected_groups: args.rollout,
    };

    if context.dry_run() {
        print_dry_run(
            context,
            &format!("Would roll back plugin '{}'", args.id),
            &json!({
                "dryRun": true,
                "command": "plugins.rollback",
                "id": args.id,
                "payload": req,
            }),
        );
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Rolling back plugin {}...", args.id),
    );
    let client = ApiClient::new(config);
    let result: Result<Value> = client
        .post(&format!("/api/plugins/{}/rollback", encoded_id), &req)
        .await;
    spinner.finish_and_clear();
    let res = result?;

    if context.json_output() {
        print_json(&res);
    } else {
        let rolled_ver = res
            .get("version")
            .or_else(|| res.get("targetVersion"))
            .and_then(|v| v.as_str())
            .or(target_version.as_deref())
            .unwrap_or("previous cached version");
        let rollout_note = if args.rollout {
            " (gradual rollout requested for affected groups)"
        } else {
            ""
        };
        print_success(&format!(
            "Rolled back plugin '{}' to {}{}",
            args.id, rolled_ver, rollout_note
        ));
    }
    Ok(())
}

pub async fn check_updates(context: &CommandContext) -> Result<()> {
    if context.dry_run() {
        print_dry_run(
            context,
            "Would check for plugin updates across built-in and custom sources",
            &json!({
                "dryRun": true,
                "command": "plugins.check-updates",
            }),
        );
        return Ok(());
    }

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        "Checking upstream plugin releases...",
    );
    let client = ApiClient::new(config);
    let result: Result<Value> = client.post("/api/plugins/check-updates", &json!({})).await;
    spinner.finish_and_clear();
    let res = result?;

    if context.json_output() {
        print_json(&res);
        return Ok(());
    }

    let updates_available = res
        .get("updatesAvailable")
        .and_then(|v| v.as_u64())
        .or_else(|| {
            res.get("results").and_then(|v| v.as_array()).map(|arr| {
                arr.iter()
                    .filter(|item| {
                        item.get("updateAvailable")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false)
                    })
                    .count() as u64
            })
        });

    if let Some(count) = updates_available {
        print_success(&format!(
            "Plugin update check complete ({} update(s) available)",
            count
        ));
    } else {
        print_success("Plugin update check complete");
    }
    Ok(())
}

pub async fn audit(context: &CommandContext) -> Result<()> {
    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        "Auditing installed plugin JARs across fleet...",
    );
    let client = ApiClient::new(config);
    let result: Result<PluginInventoryResponse> = client.get("/api/plugins/inventory").await;
    spinner.finish_and_clear();
    let inventory = result?;

    if context.json_output() {
        print_json(&inventory);
        return Ok(());
    }

    let total_plugins: usize = inventory.servers.iter().map(|s| s.plugins.len()).sum();
    if inventory.servers.is_empty() || total_plugins == 0 {
        print_info("No installed plugin JARs reported across the fleet");
        return Ok(());
    }

    let drifted_count: usize = inventory
        .servers
        .iter()
        .flat_map(|s| s.plugins.iter())
        .filter(|p| p.drifted)
        .count();

    print_section(&format!(
        "Plugin Inventory Audit ({} servers, {} JARs, {} drifted)",
        inventory.servers.len(),
        total_plugins,
        drifted_count
    ));

    let mut table = create_table();
    table.set_titles(row![
        "Server".cyan(),
        "Node".cyan(),
        "Plugin".cyan(),
        "Version".cyan(),
        "Expected".cyan(),
        "Status".cyan(),
        "Size".cyan(),
    ]);

    for server in &inventory.servers {
        let srv_label = if server.server_name.is_empty() {
            server.server_id.as_str()
        } else {
            server.server_name.as_str()
        };
        for plugin in &server.plugins {
            let name = plugin.name.as_deref().unwrap_or(&plugin.filename);
            let status_cell = if plugin.drifted {
                "DRIFT".yellow().bold().to_string()
            } else {
                "OK".green().to_string()
            };
            table.add_row(row![
                srv_label,
                server.node_id.bright_black(),
                truncate(name, 30),
                plugin.version.as_deref().unwrap_or("-"),
                plugin.expected_version.as_deref().unwrap_or("-"),
                status_cell,
                format_bytes(plugin.size_bytes),
            ]);
        }
    }
    table.printstd();
    if drifted_count > 0 {
        print_warn(&format!(
            "{} plugin installation(s) have version drift across the fleet",
            drifted_count
        ));
    }
    Ok(())
}

#[cfg(test)]
#[path = "plugins.tests.rs"]
mod tests;
