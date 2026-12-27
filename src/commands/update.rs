use crate::api::ApiClient;
use crate::cli::{CommandContext, UpdateArgs};
use crate::error::{CliError, Result};
use crate::signal::{global_shield, SignalShield};
use crate::types::{Node, SystemUpdateStatusResponse, TriggerUpdateRequest};
use crate::utils::{
    confirm_action, create_spinner, create_table, format_bytes, format_status, output_options,
    print_dry_run, print_info, print_json, print_section, print_success, print_warn,
};
use base64::Engine;
use colored::Colorize;
use ed25519_dalek::{Signature, VerifyingKey};
use flate2::read::GzDecoder;
use prettytable::row;
use reqwest::{Client, StatusCode, Url};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::cmp::Ordering;
use std::fmt;
use std::fs;
use std::io::{BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tar::Archive;
#[cfg(test)]
use tempfile::TempPath;
use tempfile::{NamedTempFile, TempDir};
use tokio::io::AsyncWriteExt;
use zip::ZipArchive;

pub(crate) const DEFAULT_UPDATE_BASE_URL: &str =
    "https://api.github.com/repos/Aelion-Solutions/aelioncloud-cli";
pub(crate) const UPDATE_BASE_URL_ENV: &str = "AECLI_UPDATE_BASE_URL";
pub(crate) const EMBEDDED_RELEASE_PUBKEY: &str = env!("AELION_RELEASE_PUBKEY");
const UNCONFIGURED_PUBKEY_MARKER: &str = "UNCONFIGURED";
const CHECKSUMS_ASSET_NAME: &str = "SHA256SUMS.txt";
const CHECKSUMS_SIG_ASSET_NAME: &str = "SHA256SUMS.txt.sig";
const DEFAULT_UPDATE_CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const DEFAULT_UPDATE_REQUEST_TIMEOUT: Duration = Duration::from_secs(120);
const DEFAULT_UPDATE_POOL_IDLE_TIMEOUT: Duration = Duration::from_secs(60);
const DEFAULT_UPDATE_TCP_KEEPALIVE: Duration = Duration::from_secs(30);
const STREAM_COPY_BUFFER_BYTES: usize = 64 * 1024;
const MAX_RELEASE_METADATA_BYTES: usize = 4 * 1024 * 1024;
const MAX_UPDATE_ERROR_BODY_BYTES: usize = 64 * 1024;
const MAX_CHECKSUMS_BYTES: u64 = 1024 * 1024;
const MAX_SIGNATURE_BYTES: u64 = 16 * 1024;
const MAX_EXTRACTED_BINARY_BYTES: u64 = 256 * 1024 * 1024;
const MAX_ARCHIVE_DOWNLOAD_BYTES: u64 = MAX_EXTRACTED_BINARY_BYTES;
const MAX_DECOMPRESSED_ARCHIVE_BYTES: u64 = MAX_EXTRACTED_BINARY_BYTES + 16 * 1024 * 1024;
const MAX_ARCHIVE_ENTRIES: usize = 1024;
const MAX_HTTP_REDIRECTS: usize = 10;
const ED25519_SPKI_PREFIX: [u8; 12] = [
    0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00,
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PreReleaseIdent {
    Numeric(u64),
    AlphaNumeric(String),
}

impl Ord for PreReleaseIdent {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Numeric(a), Self::Numeric(b)) => a.cmp(b),
            (Self::Numeric(_), Self::AlphaNumeric(_)) => Ordering::Less,
            (Self::AlphaNumeric(_), Self::Numeric(_)) => Ordering::Greater,
            (Self::AlphaNumeric(a), Self::AlphaNumeric(b)) => a.cmp(b),
        }
    }
}

impl PartialOrd for PreReleaseIdent {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SemVer {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub pre: Vec<PreReleaseIdent>,
}

impl SemVer {
    pub(crate) fn parse(raw: &str) -> Result<Self> {
        let trimmed = raw.trim();
        let without_v = trimmed
            .strip_prefix('v')
            .or_else(|| trimmed.strip_prefix('V'))
            .unwrap_or(trimmed);

        let without_build = without_v.split('+').next().unwrap_or("");
        let (core, pre_str) = match without_build.split_once('-') {
            Some((core, pre)) => (core, Some(pre)),
            None => (without_build, None),
        };

        let mut parts = core.split('.');
        let parse_part = |part: Option<&str>| -> Result<u64> {
            let value = part.ok_or_else(|| {
                CliError::Config(format!(
                    "Invalid semantic version '{}': expected MAJOR.MINOR.PATCH",
                    raw
                ))
            })?;
            if value.is_empty() || !value.chars().all(|c| c.is_ascii_digit()) {
                return Err(CliError::Config(format!(
                    "Invalid semantic version '{}': non-numeric component '{}'",
                    raw, value
                )));
            }
            value.parse::<u64>().map_err(|_| {
                CliError::Config(format!(
                    "Invalid semantic version '{}': numeric overflow in '{}'",
                    raw, value
                ))
            })
        };

        let major = parse_part(parts.next())?;
        let minor = parse_part(parts.next())?;
        let patch = parse_part(parts.next())?;
        if parts.next().is_some() {
            return Err(CliError::Config(format!(
                "Invalid semantic version '{}': too many dot-separated components",
                raw
            )));
        }

        let mut pre = Vec::new();
        if let Some(pre_raw) = pre_str {
            if pre_raw.is_empty() {
                return Err(CliError::Config(format!(
                    "Invalid semantic version '{}': empty prerelease identifier",
                    raw
                )));
            }
            for ident in pre_raw.split('.') {
                if ident.is_empty() || !ident.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
                {
                    return Err(CliError::Config(format!(
                        "Invalid semantic version '{}': invalid prerelease identifier '{}'",
                        raw, ident
                    )));
                }
                if ident.chars().all(|c| c.is_ascii_digit()) {
                    let num = ident.parse::<u64>().map_err(|_| {
                        CliError::Config(format!(
                            "Invalid semantic version '{}': numeric overflow in prerelease '{}'",
                            raw, ident
                        ))
                    })?;
                    pre.push(PreReleaseIdent::Numeric(num));
                } else {
                    pre.push(PreReleaseIdent::AlphaNumeric(ident.to_string()));
                }
            }
        }

        Ok(Self {
            major,
            minor,
            patch,
            pre,
        })
    }
}

impl Ord for SemVer {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| match (self.pre.is_empty(), other.pre.is_empty()) {
                (true, true) => Ordering::Equal,
                (true, false) => Ordering::Greater,
                (false, true) => Ordering::Less,
                (false, false) => self.pre.cmp(&other.pre),
            })
    }
}

impl PartialOrd for SemVer {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for SemVer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        if !self.pre.is_empty() {
            write!(f, "-")?;
            for (idx, ident) in self.pre.iter().enumerate() {
                if idx > 0 {
                    write!(f, ".")?;
                }
                match ident {
                    PreReleaseIdent::Numeric(n) => write!(f, "{}", n)?,
                    PreReleaseIdent::AlphaNumeric(s) => write!(f, "{}", s)?,
                }
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TargetPlatform {
    pub slug: &'static str,
    pub archive_ext: &'static str,
    pub binary_name: &'static str,
}

impl TargetPlatform {
    pub(crate) fn from_os_arch(os: &str, arch: &str) -> Result<Self> {
        match (os, arch) {
            ("linux", "x86_64") => Ok(Self {
                slug: "linux-x64",
                archive_ext: "tar.gz",
                binary_name: "aecli",
            }),
            ("linux", "aarch64") => Ok(Self {
                slug: "linux-arm64",
                archive_ext: "tar.gz",
                binary_name: "aecli",
            }),
            ("windows", "x86_64") => Ok(Self {
                slug: "windows-x64",
                archive_ext: "zip",
                binary_name: "aecli.exe",
            }),
            ("macos", "aarch64") => Ok(Self {
                slug: "macos-arm64",
                archive_ext: "tar.gz",
                binary_name: "aecli",
            }),
            ("macos", "x86_64") => Ok(Self {
                slug: "macos-x64",
                archive_ext: "tar.gz",
                binary_name: "aecli",
            }),
            _ => Err(CliError::Config(format!(
                "Unsupported platform for self-update: {} {} (supported: linux-x64, linux-arm64, windows-x64, macos-arm64, macos-x64)",
                os, arch
            ))),
        }
    }

    pub(crate) fn current() -> Result<Self> {
        Self::from_os_arch(std::env::consts::OS, std::env::consts::ARCH)
    }

    pub(crate) fn archive_name(&self, tag: &str) -> String {
        format!("aecli-{}-{}.{}", tag, self.slug, self.archive_ext)
    }
}

#[derive(Debug, Clone)]
pub(crate) struct UpdateRuntime {
    pub base_url: String,
    pub allow_http: bool,
    pub current_version: String,
    pub release_pubkey: String,
    pub platform: TargetPlatform,
    pub target_binary_path: PathBuf,
}

impl UpdateRuntime {
    pub(crate) fn from_env() -> Result<Self> {
        let (base_url, allow_http) = resolve_update_base_url()?;
        let platform = TargetPlatform::current()?;
        let target_binary_path = resolve_current_exe_path()?;
        Ok(Self {
            base_url,
            allow_http,
            current_version: crate::VERSION.to_string(),
            release_pubkey: EMBEDDED_RELEASE_PUBKEY.to_string(),
            platform,
            target_binary_path,
        })
    }
}

#[derive(Debug, Deserialize)]
struct GitHubRelease {
    tag_name: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    html_url: Option<String>,
    #[serde(default)]
    published_at: Option<String>,
    #[serde(default)]
    assets: Vec<GitHubReleaseAsset>,
}

#[derive(Debug, Deserialize)]
struct GitHubReleaseAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: Option<u64>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct UpdateCheckReport {
    status: &'static str,
    current_version: String,
    target_version: String,
    tag: String,
    release_name: Option<String>,
    release_url: Option<String>,
    published_at: Option<String>,
    platform: &'static str,
    asset_name: String,
    asset_available: bool,
    asset_size: Option<u64>,
    checksums_available: bool,
    signature_available: bool,
    pubkey_configured: bool,
    update_available: bool,
    up_to_date: bool,
    version_pinned: bool,
}

pub async fn run(context: &CommandContext, args: &UpdateArgs) -> Result<()> {
    if args.check_all {
        return run_check_all(context, args).await;
    }
    if let Some(node_id) = args.node.as_deref() {
        return run_update_node(context, args, node_id).await;
    }
    if args.all_nodes {
        return run_update_all_nodes(
            context,
            args,
            Duration::from_secs(2),
            Duration::from_secs(180),
        )
        .await;
    }
    if args.panel {
        return run_update_panel(context, args).await;
    }
    if args.drain || args.rolling || args.channel.is_some() {
        return Err(CliError::Config(
            "--drain, --rolling, and --channel apply to fleet update flags (--check-all, --node, --all-nodes, --panel)".to_string(),
        ));
    }

    let runtime = UpdateRuntime::from_env()?;
    run_with_runtime(context, args, &runtime).await
}

fn validate_fleet_channel(raw: Option<&str>) -> Result<Option<String>> {
    let Some(val) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let lower = val.to_ascii_lowercase();
    if matches!(lower.as_str(), "stable" | "rc" | "nightly") {
        Ok(Some(lower))
    } else {
        Err(CliError::Config(
            "--channel must be one of: stable, rc, nightly".to_string(),
        ))
    }
}

pub(crate) async fn run_check_all(context: &CommandContext, args: &UpdateArgs) -> Result<()> {
    let channel = validate_fleet_channel(args.channel.as_deref())?;
    let endpoint = match &channel {
        Some(ch) => {
            ApiClient::build_query_path("/api/system/update-status", &[("channel", ch.clone())])?
        }
        None => "/api/system/update-status".to_string(),
    };

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        "Fetching CLI, Panel, and Node version matrix...",
    );
    let client = ApiClient::new(config);
    let res = client.get::<SystemUpdateStatusResponse>(&endpoint).await;
    spinner.finish_and_clear();
    let status = res?;

    if context.json_output() {
        print_json(&serde_json::json!({
            "cli": {
                "currentVersion": crate::VERSION,
            },
            "panel": {
                "currentVersion": status.current_version,
                "latestVersion": status.latest_version,
                "updateAvailable": status.update_available,
                "channel": status.channel.as_deref().or(channel.as_deref()),
            },
            "nodes": status.nodes,
        }));
        return Ok(());
    }

    print_section("Aelion Cloud Fleet Version Matrix");
    let mut table = create_table();
    table.set_titles(row![
        "Component".cyan(),
        "Status".cyan(),
        "Current".cyan(),
        "Latest".cyan(),
        "Update".cyan(),
    ]);

    table.add_row(row![
        "aecli (local)",
        format_status("online"),
        crate::VERSION,
        "-",
        "run 'aecli update --check'",
    ]);

    let panel_update = if status.update_available {
        "AVAILABLE".yellow().bold().to_string()
    } else {
        "UP TO DATE".green().to_string()
    };
    table.add_row(row![
        "aelion-panel",
        format_status("online"),
        status.current_version.as_deref().unwrap_or("unknown"),
        status.latest_version.as_deref().unwrap_or("-"),
        panel_update,
    ]);

    for node in &status.nodes {
        let label = if node.node_name.is_empty() {
            format!("node:{}", node.node_id)
        } else {
            format!("{} ({})", node.node_name, node.node_id)
        };
        let upd = if node.update_available {
            "AVAILABLE".yellow().bold().to_string()
        } else {
            "UP TO DATE".green().to_string()
        };
        table.add_row(row![
            label,
            format_status(if node.status.is_empty() {
                "unknown"
            } else {
                &node.status
            }),
            node.current_version.as_deref().unwrap_or("unknown"),
            node.latest_version.as_deref().unwrap_or("-"),
            upd,
        ]);
    }
    table.printstd();
    Ok(())
}

pub(crate) async fn run_update_node(
    context: &CommandContext,
    args: &UpdateArgs,
    node_id: &str,
) -> Result<()> {
    let encoded_id = ApiClient::encode_path_segment(node_id)?;
    let channel = validate_fleet_channel(args.channel.as_deref())?;
    let target_version = args
        .version
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_string);

    let req = TriggerUpdateRequest {
        channel,
        target_version,
        drain_first: args.drain.then_some(true),
        dry_run: context.dry_run().then_some(true),
    };

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        if context.dry_run() {
            format!("Running update dry-run on node {}...", node_id)
        } else {
            format!("Triggering daemon update on node {}...", node_id)
        },
    );
    let client = ApiClient::new(config);
    let result = client
        .post::<serde_json::Value, _>(&format!("/api/nodes/{}/update", encoded_id), &req)
        .await;
    spinner.finish_and_clear();
    let res = result?;

    if context.json_output() {
        print_json(&res);
    } else if context.dry_run() {
        print_info(&format!("Dry-run complete for node {} update", node_id));
    } else {
        let drain_note = if args.drain {
            " (drain-first enabled)"
        } else {
            ""
        };
        print_success(&format!(
            "Triggered daemon update on node {}{}",
            node_id, drain_note
        ));
    }
    Ok(())
}

pub(crate) async fn run_update_panel(context: &CommandContext, args: &UpdateArgs) -> Result<()> {
    let channel = validate_fleet_channel(args.channel.as_deref())?;
    let target_version = args
        .version
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_string);

    let req = TriggerUpdateRequest {
        channel,
        target_version,
        drain_first: None,
        dry_run: context.dry_run().then_some(true),
    };

    let config = context.require_auth()?;
    let spinner = create_spinner(
        context.spinner_enabled(),
        if context.dry_run() {
            "Running Panel update dry-run..."
        } else {
            "Triggering Panel self-upgrade..."
        },
    );
    let client = ApiClient::new(config);
    let result = client
        .post::<serde_json::Value, _>("/api/system/update", &req)
        .await;
    spinner.finish_and_clear();
    let res = result?;

    if context.json_output() {
        print_json(&res);
    } else if context.dry_run() {
        print_info("Panel update dry-run succeeded");
    } else {
        print_success("Triggered remote Panel self-upgrade");
    }
    Ok(())
}

pub(crate) async fn run_update_all_nodes(
    context: &CommandContext,
    args: &UpdateArgs,
    poll_interval: Duration,
    reconnect_timeout: Duration,
) -> Result<()> {
    if !args.rolling {
        return Err(CliError::Config(
            "Pass --rolling with --all-nodes to upgrade daemons safely one node at a time"
                .to_string(),
        ));
    }
    let channel = validate_fleet_channel(args.channel.as_deref())?;
    let target_version = args
        .version
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_string);

    let config = context.require_auth()?;
    let client = ApiClient::new(config);

    let status_endpoint = match &channel {
        Some(ch) => {
            ApiClient::build_query_path("/api/system/update-status", &[("channel", ch.clone())])?
        }
        None => "/api/system/update-status".to_string(),
    };
    let status = client
        .get::<SystemUpdateStatusResponse>(&status_endpoint)
        .await?;

    let mut targets: Vec<(String, String)> = status
        .nodes
        .iter()
        .filter(|n| !n.node_id.is_empty() && !n.status.eq_ignore_ascii_case("offline"))
        .map(|n| {
            let name = if n.node_name.is_empty() {
                n.node_id.clone()
            } else {
                n.node_name.clone()
            };
            (n.node_id.clone(), name)
        })
        .collect();

    if targets.is_empty() {
        let all_nodes = client.get::<Vec<Node>>("/api/nodes").await?;
        targets = all_nodes
            .into_iter()
            .filter(|n| {
                n.is_connected.unwrap_or(false)
                    || n.effective_status().eq_ignore_ascii_case("online")
            })
            .map(|n| (n.id, n.name))
            .collect();
    }

    if targets.is_empty() {
        if context.json_output() {
            print_json(&serde_json::json!({
                "status": "no_nodes",
                "rolling": true,
                "results": [],
            }));
        } else {
            print_info("No connected nodes eligible for rolling update");
        }
        return Ok(());
    }

    let mut results = Vec::new();
    for (idx, (node_id, node_name)) in targets.iter().enumerate() {
        let encoded_id = ApiClient::encode_path_segment(node_id)?;
        let req = TriggerUpdateRequest {
            channel: channel.clone(),
            target_version: target_version.clone(),
            drain_first: args.drain.then_some(true),
            dry_run: context.dry_run().then_some(true),
        };
        let spinner = create_spinner(
            context.spinner_enabled(),
            format!(
                "[{}/{}] Updating node '{}' ({})...",
                idx + 1,
                targets.len(),
                node_name,
                node_id
            ),
        );
        let resp = client
            .post::<serde_json::Value, _>(&format!("/api/nodes/{}/update", encoded_id), &req)
            .await;
        match resp {
            Ok(val) => {
                if !context.dry_run() {
                    spinner.set_message(format!(
                        "[{}/{}] Waiting for node '{}' to reconnect...",
                        idx + 1,
                        targets.len(),
                        node_name
                    ));
                    wait_for_node_reconnect(
                        &client,
                        &encoded_id,
                        node_name,
                        poll_interval,
                        reconnect_timeout,
                    )
                    .await?;
                }
                spinner.finish_and_clear();
                results.push(serde_json::json!({
                    "nodeId": node_id,
                    "nodeName": node_name,
                    "status": if context.dry_run() { "dry_run" } else { "updated" },
                    "response": val,
                }));
            }
            Err(err) => {
                spinner.finish_and_clear();
                print_warn(&format!(
                    "Rolling update halted on node '{}' ({}): {}",
                    node_name, node_id, err
                ));
                return Err(err);
            }
        }
    }

    if context.json_output() {
        print_json(&serde_json::json!({
            "status": if context.dry_run() { "dry_run" } else { "completed" },
            "rolling": true,
            "drainFirst": args.drain,
            "nodesUpdated": results.len(),
            "results": results,
        }));
    } else {
        print_success(&format!(
            "Rolling update finished for {} node(s)",
            results.len()
        ));
    }
    Ok(())
}

async fn wait_for_node_reconnect(
    client: &ApiClient,
    encoded_id: &str,
    node_name: &str,
    poll_interval: Duration,
    timeout: Duration,
) -> Result<()> {
    let deadline = std::time::Instant::now() + timeout;
    let endpoint = format!("/api/nodes/{}", encoded_id);
    loop {
        if let Ok(node) = client.get::<Node>(&endpoint).await {
            if node.is_connected.unwrap_or(false)
                || node.effective_status().eq_ignore_ascii_case("online")
            {
                return Ok(());
            }
        }
        if std::time::Instant::now() >= deadline {
            return Err(CliError::Api(format!(
                "Timed out waiting for node '{}' to reconnect after daemon update",
                node_name
            )));
        }
        tokio::time::sleep(poll_interval).await;
    }
}

pub(crate) async fn run_with_runtime(
    context: &CommandContext,
    args: &UpdateArgs,
    runtime: &UpdateRuntime,
) -> Result<()> {
    let current_semver = SemVer::parse(&runtime.current_version)?;
    let release_url = build_release_url(&runtime.base_url, args.version.as_deref())?;
    validate_download_url(&release_url, runtime.allow_http)?;
    let client = build_http_client(&runtime.current_version, runtime.allow_http)?;

    let spinner = create_spinner(
        context.spinner_enabled(),
        match &args.version {
            Some(tag) => format!("Fetching release {}...", normalize_tag(tag)?),
            None => "Checking for aecli updates...".to_string(),
        },
    );
    let release = match fetch_release(&client, &release_url).await {
        Ok(release) => release,
        Err(err) => {
            spinner.finish_and_clear();
            return Err(err);
        }
    };
    spinner.finish_and_clear();

    let target_semver = SemVer::parse(&release.tag_name)?;
    let update_available = target_semver > current_semver;
    let up_to_date = target_semver <= current_semver;
    let version_pinned = args.version.is_some();

    let archive_name = runtime.platform.archive_name(&release.tag_name);
    let archive_asset = release.assets.iter().find(|a| a.name == archive_name);
    let checksums_asset = release
        .assets
        .iter()
        .find(|a| a.name == CHECKSUMS_ASSET_NAME);
    let signature_asset = release
        .assets
        .iter()
        .find(|a| a.name == CHECKSUMS_SIG_ASSET_NAME);
    let pubkey_configured = parse_verifying_key(&runtime.release_pubkey).is_ok();

    if args.check {
        let report = UpdateCheckReport {
            status: if update_available {
                "update_available"
            } else {
                "up_to_date"
            },
            current_version: current_semver.to_string(),
            target_version: target_semver.to_string(),
            tag: release.tag_name.clone(),
            release_name: release.name.clone(),
            release_url: release.html_url.clone(),
            published_at: release.published_at.clone(),
            platform: runtime.platform.slug,
            asset_name: archive_name,
            asset_available: archive_asset.is_some(),
            asset_size: archive_asset.and_then(|a| a.size),
            checksums_available: checksums_asset.is_some(),
            signature_available: signature_asset.is_some(),
            pubkey_configured,
            update_available,
            up_to_date,
            version_pinned,
        };

        if context.json_output() {
            print_json(&report);
            return Ok(());
        }

        if !context.quiet() {
            print_check_summary(&report);
        }
        return Ok(());
    }

    if !version_pinned && up_to_date {
        if context.dry_run() {
            print_dry_run(
                context,
                &format!(
                    "aecli is already up to date (current: v{}, latest: {})",
                    current_semver, release.tag_name
                ),
                &serde_json::json!({
                    "dryRun": true,
                    "command": "update",
                    "status": "up_to_date",
                    "currentVersion": current_semver.to_string(),
                    "targetVersion": target_semver.to_string(),
                    "tag": release.tag_name,
                    "platform": runtime.platform.slug,
                    "updateAvailable": false,
                    "upToDate": true,
                    "wouldUpdate": false,
                    "installPath": runtime.target_binary_path.display().to_string(),
                }),
            );
            return Ok(());
        }

        if context.json_output() {
            print_json(&serde_json::json!({
                "status": "up_to_date",
                "updated": false,
                "upToDate": true,
                "updateAvailable": false,
                "currentVersion": current_semver.to_string(),
                "targetVersion": target_semver.to_string(),
                "tag": release.tag_name,
            }));
            return Ok(());
        }

        print_success(&format!(
            "aecli is already up to date (current: v{}, latest: {})",
            current_semver, release.tag_name
        ));
        return Ok(());
    }

    let archive_asset = archive_asset.ok_or_else(|| {
        CliError::Api(format!(
            "Release {} does not contain an archive for platform '{}' (expected '{}').",
            release.tag_name, runtime.platform.slug, archive_name
        ))
    })?;
    let checksums_asset = checksums_asset.ok_or_else(|| {
        CliError::Api(format!(
            "Release {} is missing required checksum manifest '{}'. Refusing to update.",
            release.tag_name, CHECKSUMS_ASSET_NAME
        ))
    })?;

    validate_download_url(&archive_asset.browser_download_url, runtime.allow_http)?;
    validate_download_url(&checksums_asset.browser_download_url, runtime.allow_http)?;
    if let Some(sig_asset) = signature_asset {
        validate_download_url(&sig_asset.browser_download_url, runtime.allow_http)?;
    }

    if context.dry_run() {
        print_dry_run(
            context,
            &format!(
                "Would update aecli from v{} to {} ({})",
                current_semver, release.tag_name, runtime.platform.slug
            ),
            &serde_json::json!({
                "dryRun": true,
                "command": "update",
                "status": "planned",
                "currentVersion": current_semver.to_string(),
                "targetVersion": target_semver.to_string(),
                "tag": release.tag_name,
                "platform": runtime.platform.slug,
                "assetName": archive_asset.name,
                "assetUrl": archive_asset.browser_download_url,
                "assetSize": archive_asset.size,
                "checksumsUrl": checksums_asset.browser_download_url,
                "signaturePresent": signature_asset.is_some(),
                "signatureUrl": signature_asset.map(|a| a.browser_download_url.as_str()),
                "pubkeyConfigured": pubkey_configured,
                "allowUnsigned": args.allow_unsigned,
                "updateAvailable": update_available,
                "upToDate": up_to_date,
                "wouldUpdate": true,
                "installPath": runtime.target_binary_path.display().to_string(),
            }),
        );
        return Ok(());
    }

    let unsigned_note = if args.allow_unsigned {
        " [missing sig allowed; SHA256 verified]"
    } else {
        ""
    };
    if !confirm_action(
        context,
        false,
        format!(
            "Update aecli from v{} to {}{}?",
            current_semver, release.tag_name, unsigned_note
        ),
        true,
    )? {
        print_info("Update cancelled");
        return Ok(());
    }

    let spinner = create_spinner(
        context.spinner_enabled(),
        format!("Verifying release {} metadata...", release.tag_name),
    );

    let checksums_bytes = download_bytes_bounded(
        &client,
        &checksums_asset.browser_download_url,
        runtime.allow_http,
        MAX_CHECKSUMS_BYTES,
    )
    .await?;

    let signature_verified = verify_release_signature(
        &client,
        &release.tag_name,
        &checksums_bytes,
        signature_asset,
        &runtime.release_pubkey,
        runtime.allow_http,
        args.allow_unsigned,
    )
    .await?;

    let expected_sha256 = find_expected_sha256(&checksums_bytes, &archive_name)?;

    spinner.set_message(format!("Downloading {}...", archive_asset.name));
    let downloaded_archive = download_to_private_file_with_sha256(
        &client,
        &archive_asset.browser_download_url,
        runtime.allow_http,
        MAX_ARCHIVE_DOWNLOAD_BYTES,
    )
    .await?;

    spinner.set_message("Verifying SHA256 digest and extracting binary...");
    let _ = verify_sha256_hex(&downloaded_archive.sha256, &expected_sha256)?;

    let extract_platform = runtime.platform;
    let extract_target = runtime.target_binary_path.clone();
    let expected_sha_for_fd = expected_sha256.clone();
    let (staged_binary, actual_sha256) = tokio::task::spawn_blocking(move || {
        let DownloadedArchive {
            _private_dir, file, ..
        } = downloaded_archive;
        let result = extract_binary_from_verified_file_to_staged(
            file,
            &expected_sha_for_fd,
            extract_platform,
            &extract_target,
        );
        drop(_private_dir);
        result
    })
    .await
    .map_err(|err| CliError::Api(format!("Binary extraction task failed: {}", err)))??;

    spinner.set_message("Installing updated aecli binary...");
    replace_binary_shielded(
        runtime.target_binary_path.clone(),
        staged_binary,
        global_shield(),
    )
    .await?;

    spinner.finish_and_clear();

    if context.json_output() {
        print_json(&serde_json::json!({
            "status": "updated",
            "updated": true,
            "previousVersion": current_semver.to_string(),
            "version": target_semver.to_string(),
            "tag": release.tag_name,
            "platform": runtime.platform.slug,
            "asset": archive_asset.name,
            "sha256": actual_sha256,
            "signatureVerified": signature_verified,
            "installPath": runtime.target_binary_path.display().to_string(),
        }));
        return Ok(());
    }

    print_success(&format!(
        "Updated aecli from v{} to {} ({})",
        current_semver,
        release.tag_name,
        runtime.target_binary_path.display()
    ));
    print_info(&format!(
        "SHA256 verified ({}) | Ed25519 signature: {}",
        actual_sha256.get(..16).unwrap_or(&actual_sha256),
        if signature_verified {
            "verified".green().to_string()
        } else {
            "skipped (--allow-unsigned)".yellow().to_string()
        }
    ));
    Ok(())
}

fn print_check_summary(report: &UpdateCheckReport) {
    print_section("Update Check");
    println!();
    println!(
        "  {:<18} v{}",
        "Current Version:".bright_black(),
        report.current_version.bold()
    );
    println!(
        "  {:<18} {}",
        "Target Release:".bright_black(),
        report.tag.bold()
    );
    println!(
        "  {:<18} {}",
        "Status:".bright_black(),
        if report.update_available {
            "UPDATE AVAILABLE".yellow().bold().to_string()
        } else {
            "UP TO DATE".green().bold().to_string()
        }
    );
    println!(
        "  {:<18} {} ({})",
        "Platform Asset:".bright_black(),
        report.asset_name,
        report
            .asset_size
            .and_then(|s| i64::try_from(s).ok())
            .map(format_bytes)
            .unwrap_or_else(|| {
                if report.asset_available {
                    "available".to_string()
                } else {
                    "missing".red().to_string()
                }
            })
    );
    println!(
        "  {:<18} {}",
        "Signature:".bright_black(),
        match (report.signature_available, report.pubkey_configured) {
            (true, true) => "signed (SHA256SUMS.txt.sig present)".green().to_string(),
            (true, false) => "signed, but embedded release pubkey is unconfigured"
                .yellow()
                .to_string(),
            (false, _) => "unsigned (SHA256SUMS.txt.sig absent)".yellow().to_string(),
        }
    );
    if let Some(url) = &report.release_url {
        println!("  {:<18} {}", "Release URL:".bright_black(), url);
    }
    println!();
    if report.update_available {
        print_info("Run 'aecli update' to install this release.");
    }
}

pub(crate) fn is_loopback_host(url: &Url) -> bool {
    let Some(host) = url.host_str() else {
        return false;
    };
    if host.eq_ignore_ascii_case("localhost") || host.to_ascii_lowercase().ends_with(".localhost") {
        return true;
    }
    let trimmed = host.trim_start_matches('[').trim_end_matches(']');
    matches!(trimmed.parse::<std::net::IpAddr>(), Ok(ip) if ip.is_loopback())
}

fn resolve_update_base_url() -> Result<(String, bool)> {
    if let Ok(raw) = std::env::var(UPDATE_BASE_URL_ENV) {
        let trimmed = raw.trim().trim_end_matches('/').to_string();
        if !trimmed.is_empty() {
            let parsed = Url::parse(&trimmed).map_err(|err| {
                CliError::Config(format!(
                    "Invalid {} URL '{}': {}",
                    UPDATE_BASE_URL_ENV, trimmed, err
                ))
            })?;
            let scheme = parsed.scheme();
            if scheme != "https" && scheme != "http" {
                return Err(CliError::Config(format!(
                    "Invalid {} scheme '{}': expected http or https",
                    UPDATE_BASE_URL_ENV, scheme
                )));
            }
            if scheme == "http" && !is_loopback_host(&parsed) {
                return Err(CliError::Config(format!(
                    "Refusing insecure non-loopback {} URL '{}': use https://",
                    UPDATE_BASE_URL_ENV, trimmed
                )));
            }
            return Ok((trimmed, scheme == "http"));
        }
    }

    Ok((DEFAULT_UPDATE_BASE_URL.to_string(), false))
}

fn resolve_current_exe_path() -> Result<PathBuf> {
    let exe = std::env::current_exe().map_err(|err| {
        CliError::Config(format!(
            "Failed to determine current executable path: {}",
            err
        ))
    })?;
    Ok(fs::canonicalize(&exe).unwrap_or(exe))
}

pub(crate) fn normalize_tag(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(CliError::Config(
            "Release version tag cannot be empty".to_string(),
        ));
    }
    if trimmed == "."
        || trimmed.eq_ignore_ascii_case("v")
        || trimmed.starts_with('.')
        || trimmed.starts_with('-')
        || trimmed.contains("..")
        || !trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+'))
    {
        return Err(CliError::Config(format!(
            "Invalid release tag '{}': contains unsupported characters",
            raw
        )));
    }
    if trimmed.starts_with('v') {
        Ok(trimmed.to_string())
    } else if let Some(rest) = trimmed.strip_prefix('V') {
        Ok(format!("v{}", rest))
    } else {
        Ok(format!("v{}", trimmed))
    }
}

pub(crate) fn build_release_url(base_url: &str, version: Option<&str>) -> Result<String> {
    let trimmed = base_url.trim().trim_end_matches('/');
    let releases_prefix = if trimmed.ends_with("/releases") {
        trimmed.to_string()
    } else {
        format!("{}/releases", trimmed)
    };

    match version {
        Some(tag) => {
            let normalized = normalize_tag(tag)?;
            Ok(format!("{}/tags/{}", releases_prefix, normalized))
        }
        None => Ok(format!("{}/latest", releases_prefix)),
    }
}

pub(crate) fn validate_download_url(raw_url: &str, allow_http: bool) -> Result<Url> {
    let parsed = Url::parse(raw_url).map_err(|err| {
        CliError::Network(format!("Invalid release asset URL '{}': {}", raw_url, err))
    })?;
    if parsed.host_str().is_none() {
        return Err(CliError::Network(format!(
            "Invalid release asset URL '{}': missing host",
            raw_url
        )));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(CliError::Network(format!(
            "Refusing release asset URL containing userinfo credentials ({})",
            raw_url
        )));
    }
    match parsed.scheme() {
        "https" => Ok(parsed),
        "http" if allow_http && is_loopback_host(&parsed) => Ok(parsed),
        scheme => Err(CliError::Network(format!(
            "Refusing to download release asset over insecure scheme '{}' ({})",
            scheme, raw_url
        ))),
    }
}

fn build_http_client(current_version: &str, allow_http: bool) -> Result<Client> {
    build_http_client_with_timeouts(
        current_version,
        allow_http,
        DEFAULT_UPDATE_CONNECT_TIMEOUT,
        DEFAULT_UPDATE_REQUEST_TIMEOUT,
    )
}

pub(crate) fn build_http_client_with_timeouts(
    current_version: &str,
    allow_http: bool,
    connect_timeout: Duration,
    request_timeout: Duration,
) -> Result<Client> {
    let redirect_policy = reqwest::redirect::Policy::custom(move |attempt| {
        if attempt.previous().len() >= MAX_HTTP_REDIRECTS {
            return attempt.error("too many HTTP redirects while downloading release");
        }
        let has_userinfo =
            !attempt.url().username().is_empty() || attempt.url().password().is_some();
        if has_userinfo {
            return attempt.error("refusing redirect to URL containing userinfo credentials");
        }
        let scheme = attempt.url().scheme().to_string();
        let loopback = is_loopback_host(attempt.url());
        match scheme.as_str() {
            "https" => attempt.follow(),
            "http" if allow_http && loopback => attempt.follow(),
            other => attempt.error(format!(
                "refusing redirect to insecure or non-loopback URL scheme '{}'",
                other
            )),
        }
    });

    Client::builder()
        .connect_timeout(connect_timeout)
        .timeout(request_timeout)
        .pool_idle_timeout(DEFAULT_UPDATE_POOL_IDLE_TIMEOUT)
        .tcp_keepalive(DEFAULT_UPDATE_TCP_KEEPALIVE)
        .redirect(redirect_policy)
        .user_agent(format!("aecli/{}", current_version))
        .build()
        .map_err(|err| CliError::Network(format!("Failed to initialize HTTP client: {}", err)))
}

async fn fetch_release(client: &Client, url: &str) -> Result<GitHubRelease> {
    let parsed = Url::parse(url)
        .map_err(|err| CliError::Config(format!("Invalid release URL '{}': {}", url, err)))?;
    let mut request = client
        .get(parsed.clone())
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28");

    if parsed.host_str() == Some("api.github.com") {
        let token = std::env::var("GITHUB_TOKEN")
            .ok()
            .or_else(|| std::env::var("GH_TOKEN").ok())
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());
        if let Some(token) = token {
            request = request.bearer_auth(token);
        }
    }

    let response = request.send().await?;
    let status = response.status();
    if status == StatusCode::NOT_FOUND {
        return Err(CliError::Api(format!(
            "Release metadata not found at {} (HTTP 404). Check that the requested tag exists.",
            url
        )));
    }
    if status == StatusCode::FORBIDDEN || status == StatusCode::TOO_MANY_REQUESTS {
        let body = crate::api::read_response_text_bounded(response, MAX_UPDATE_ERROR_BODY_BYTES)
            .await
            .unwrap_or_default();
        if body.to_ascii_lowercase().contains("rate limit") {
            return Err(CliError::Api(
                "GitHub API rate limit exceeded. Set GITHUB_TOKEN or retry later.".to_string(),
            ));
        }
        return Err(CliError::Api(format!(
            "GitHub API request rejected ({}): {}",
            status,
            body.trim()
        )));
    }
    if !status.is_success() {
        let body = crate::api::read_response_text_bounded(response, MAX_UPDATE_ERROR_BODY_BYTES)
            .await
            .unwrap_or_default();
        return Err(CliError::Api(format!(
            "Failed to fetch release metadata ({}): {}",
            status,
            body.trim()
        )));
    }

    let bytes =
        crate::api::read_response_bytes_bounded(response, MAX_RELEASE_METADATA_BYTES).await?;
    serde_json::from_slice::<GitHubRelease>(&bytes)
        .map_err(|err| CliError::Json(format!("Failed to parse GitHub release metadata: {}", err)))
}

fn checked_asset_size(total: u64, added: u64, max_bytes: u64, url: &str) -> Result<u64> {
    let next = total.saturating_add(added);
    if next > max_bytes {
        return Err(CliError::Api(format!(
            "Download rejected: '{}' exceeds safety limit of {} bytes",
            url, max_bytes
        )));
    }
    Ok(next)
}

pub(crate) async fn download_bytes_bounded(
    client: &Client,
    url: &str,
    allow_http: bool,
    max_bytes: u64,
) -> Result<Vec<u8>> {
    let parsed = validate_download_url(url, allow_http)?;
    let mut response = client.get(parsed).send().await?;
    let status = response.status();
    if !status.is_success() {
        let body = crate::api::read_response_text_bounded(response, MAX_UPDATE_ERROR_BODY_BYTES)
            .await
            .unwrap_or_default();
        return Err(CliError::Api(format!(
            "Failed to download '{}' (HTTP {}): {}",
            url,
            status,
            body.trim()
        )));
    }
    if let Some(content_length) = response.content_length() {
        checked_asset_size(0, content_length, max_bytes, url)?;
    }

    let mut buf = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        checked_asset_size(buf.len() as u64, chunk.len() as u64, max_bytes, url)?;
        buf.extend_from_slice(&chunk);
    }
    Ok(buf)
}

pub(crate) struct DownloadedArchive {
    pub(crate) _private_dir: TempDir,
    pub(crate) file: fs::File,
    pub(crate) sha256: String,
    #[allow(dead_code)]
    pub(crate) written: u64,
}

pub(crate) fn create_private_update_tempdir() -> Result<TempDir> {
    let dir = tempfile::Builder::new().prefix("aecli-update-").tempdir()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700))?;
    }
    Ok(dir)
}

pub(crate) async fn download_to_private_file_with_sha256(
    client: &Client,
    url: &str,
    allow_http: bool,
    max_bytes: u64,
) -> Result<DownloadedArchive> {
    let parsed = validate_download_url(url, allow_http)?;
    let mut response = client.get(parsed).send().await?;
    let status = response.status();
    if !status.is_success() {
        let body = crate::api::read_response_text_bounded(response, MAX_UPDATE_ERROR_BODY_BYTES)
            .await
            .unwrap_or_default();
        return Err(CliError::Api(format!(
            "Failed to download '{}' (HTTP {}): {}",
            url,
            status,
            body.trim()
        )));
    }
    if let Some(content_length) = response.content_length() {
        checked_asset_size(0, content_length, max_bytes, url)?;
    }

    let private_dir = create_private_update_tempdir()?;
    let (std_file, _temp_path) = NamedTempFile::new_in(private_dir.path())?.into_parts();
    let mut file = tokio::fs::File::from_std(std_file);
    let mut hasher = Sha256::new();
    let mut total: u64 = 0;

    while let Some(chunk) = response.chunk().await? {
        total = checked_asset_size(total, chunk.len() as u64, max_bytes, url)?;
        hasher.update(&chunk);
        file.write_all(&chunk).await?;
    }
    file.flush().await?;
    file.sync_all().await?;

    let mut std_file = file.into_std().await;
    std_file.seek(SeekFrom::Start(0))?;
    let digest_hex = hex::encode(hasher.finalize());

    Ok(DownloadedArchive {
        _private_dir: private_dir,
        file: std_file,
        sha256: digest_hex,
        written: total,
    })
}

#[cfg(test)]
pub(crate) async fn download_to_temp_file_with_sha256(
    client: &Client,
    url: &str,
    allow_http: bool,
    max_bytes: u64,
) -> Result<(TempPath, String, u64)> {
    let parsed = validate_download_url(url, allow_http)?;
    let mut response = client.get(parsed).send().await?;
    let status = response.status();
    if !status.is_success() {
        let body = crate::api::read_response_text_bounded(response, MAX_UPDATE_ERROR_BODY_BYTES)
            .await
            .unwrap_or_default();
        return Err(CliError::Api(format!(
            "Failed to download '{}' (HTTP {}): {}",
            url,
            status,
            body.trim()
        )));
    }
    if let Some(content_length) = response.content_length() {
        checked_asset_size(0, content_length, max_bytes, url)?;
    }

    let (std_file, temp_path) = NamedTempFile::new()?.into_parts();
    let (written, digest_hex) = {
        let mut file = tokio::fs::File::from_std(std_file);
        let mut hasher = Sha256::new();
        let mut total: u64 = 0;

        while let Some(chunk) = response.chunk().await? {
            total = checked_asset_size(total, chunk.len() as u64, max_bytes, url)?;
            hasher.update(&chunk);
            file.write_all(&chunk).await?;
        }
        file.flush().await?;
        file.sync_all().await?;
        (total, hex::encode(hasher.finalize()))
    };

    Ok((temp_path, digest_hex, written))
}

pub(crate) fn parse_verifying_key(raw: &str) -> Result<VerifyingKey> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case(UNCONFIGURED_PUBKEY_MARKER) {
        return Err(CliError::Config(
            "Embedded Ed25519 release public key is not configured in this build.".to_string(),
        ));
    }

    // Strip PEM headers/footers and whitespace if present.
    let stripped: String = trimmed
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with("-----"))
        .collect();

    if stripped.is_empty() {
        return Err(CliError::Config(
            "Embedded Ed25519 release public key is empty.".to_string(),
        ));
    }

    let key_bytes: [u8; 32] = if stripped.len() == 64
        && stripped.chars().all(|c| c.is_ascii_hexdigit())
    {
        let decoded = hex::decode(&stripped).map_err(|err| {
            CliError::Config(format!("Invalid hex Ed25519 release public key: {}", err))
        })?;
        decoded
            .try_into()
            .map_err(|_| CliError::Config("Invalid Ed25519 public key length".to_string()))?
    } else {
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(&stripped)
            .map_err(|err| {
                CliError::Config(format!(
                    "Invalid base64 Ed25519 release public key: {}",
                    err
                ))
            })?;
        if decoded.len() == 32 {
            decoded
                .try_into()
                .map_err(|_| CliError::Config("Invalid Ed25519 public key length".to_string()))?
        } else if decoded.len() == 44 && decoded.starts_with(&ED25519_SPKI_PREFIX) {
            decoded[12..]
                .try_into()
                .map_err(|_| CliError::Config("Invalid Ed25519 SPKI public key".to_string()))?
        } else {
            return Err(CliError::Config(format!(
                "Invalid Ed25519 release public key length: expected 32 raw bytes or 44-byte SPKI DER, got {} bytes",
                decoded.len()
            )));
        }
    };

    VerifyingKey::from_bytes(&key_bytes)
        .map_err(|err| CliError::Config(format!("Invalid Ed25519 release public key: {}", err)))
}

pub(crate) fn verify_ed25519_signature(
    verifying_key: &VerifyingKey,
    payload: &[u8],
    sig_asset_bytes: &[u8],
) -> Result<()> {
    let sig_text = std::str::from_utf8(sig_asset_bytes).map_err(|_| {
        CliError::Api("SHA256SUMS.txt.sig is not valid UTF-8 base64 text.".to_string())
    })?;
    let cleaned: String = sig_text
        .chars()
        .filter(|c| !c.is_ascii_whitespace())
        .collect();
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(&cleaned)
        .map_err(|err| {
            CliError::Api(format!(
                "Failed to base64-decode SHA256SUMS.txt.sig: {}",
                err
            ))
        })?;
    let sig_bytes: [u8; 64] = decoded.try_into().map_err(|v: Vec<u8>| {
        CliError::Api(format!(
            "Invalid Ed25519 signature length in SHA256SUMS.txt.sig: expected 64 bytes, got {}",
            v.len()
        ))
    })?;
    let signature = Signature::from_bytes(&sig_bytes);

    verifying_key
        .verify_strict(payload, &signature)
        .map_err(|_| {
            CliError::Api(
                "Ed25519 signature verification failed for SHA256SUMS.txt! The release metadata may have been tampered with or signed by an untrusted key."
                    .to_string(),
            )
        })
}

async fn verify_release_signature(
    client: &Client,
    tag: &str,
    checksums_bytes: &[u8],
    signature_asset: Option<&GitHubReleaseAsset>,
    release_pubkey: &str,
    allow_http: bool,
    allow_unsigned: bool,
) -> Result<bool> {
    let verifying_key = parse_verifying_key(release_pubkey);

    match (verifying_key, signature_asset) {
        (Ok(key), Some(sig_asset)) => {
            let sig_bytes = download_bytes_bounded(
                client,
                &sig_asset.browser_download_url,
                allow_http,
                MAX_SIGNATURE_BYTES,
            )
            .await?;
            // A present signature MUST verify cryptographically; --allow-unsigned
            // only permits missing signatures, never forged or tampered ones.
            verify_ed25519_signature(&key, checksums_bytes, &sig_bytes)?;
            Ok(true)
        }
        (Err(pubkey_err), _) => {
            if !allow_unsigned {
                return Err(CliError::Config(format!(
                    "{} Refusing unverified update (re-run with --allow-unsigned to verify SHA256 checksum only).",
                    pubkey_err
                )));
            }
            warn_unsigned(
                "Embedded release public key is not configured; continuing with SHA256 verification only (--allow-unsigned).",
            );
            Ok(false)
        }
        (Ok(_), None) => {
            if !allow_unsigned {
                return Err(CliError::Api(format!(
                    "Release {} does not include {}. Refusing unsigned update (re-run with --allow-unsigned to verify SHA256 checksum only).",
                    tag, CHECKSUMS_SIG_ASSET_NAME
                )));
            }
            warn_unsigned(&format!(
                "Release {} does not include {}; continuing with SHA256 verification only (--allow-unsigned).",
                tag, CHECKSUMS_SIG_ASSET_NAME
            ));
            Ok(false)
        }
    }
}

fn warn_unsigned(message: &str) {
    if !output_options().quiet && !output_options().json {
        eprintln!("{} {}", "warn".yellow().bold(), message);
    }
}

pub(crate) fn find_expected_sha256(checksums_bytes: &[u8], archive_name: &str) -> Result<String> {
    let text = std::str::from_utf8(checksums_bytes)
        .map_err(|_| CliError::Api("SHA256SUMS.txt is not valid UTF-8.".to_string()))?;

    let mut matched: Option<String> = None;

    for (line_idx, raw_line) in text.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(hash) = parts.next() else {
            continue;
        };
        let Some(file_token) = parts.next() else {
            return Err(CliError::Api(format!(
                "Malformed line {} in SHA256SUMS.txt: missing filename",
                line_idx + 1
            )));
        };

        let without_star = file_token.strip_prefix('*').unwrap_or(file_token);
        let normalized_file = without_star.strip_prefix("./").unwrap_or(without_star);

        if normalized_file == archive_name {
            if hash.len() != 64 || !hash.chars().all(|c| c.is_ascii_hexdigit()) {
                return Err(CliError::Api(format!(
                    "Malformed SHA256 digest for '{}' in SHA256SUMS.txt",
                    archive_name
                )));
            }
            let lower = hash.to_ascii_lowercase();
            if let Some(prev) = &matched {
                if prev != &lower {
                    return Err(CliError::Api(format!(
                        "Conflicting SHA256 entries for '{}' in SHA256SUMS.txt",
                        archive_name
                    )));
                }
            }
            matched = Some(lower);
        }
    }

    matched.ok_or_else(|| {
        CliError::Api(format!(
            "Archive '{}' was not found in SHA256SUMS.txt. Refusing unverified download.",
            archive_name
        ))
    })
}

#[cfg(test)]
pub(crate) fn verify_sha256(data: &[u8], expected_hex: &str) -> Result<String> {
    let actual_hex = hex::encode(Sha256::digest(data));
    verify_sha256_hex(&actual_hex, expected_hex)
}

pub(crate) fn verify_sha256_hex(actual_hex: &str, expected_hex: &str) -> Result<String> {
    let expected_bytes = hex::decode(expected_hex)
        .map_err(|_| CliError::Api(format!("Invalid expected SHA256 digest '{}'", expected_hex)))?;
    if expected_bytes.len() != 32 {
        return Err(CliError::Api(format!(
            "Invalid expected SHA256 digest '{}': expected 64 hex characters",
            expected_hex
        )));
    }
    let actual_bytes = hex::decode(actual_hex)
        .map_err(|_| CliError::Api(format!("Invalid actual SHA256 digest '{}'", actual_hex)))?;
    if actual_bytes.len() != 32 {
        return Err(CliError::Api(format!(
            "Invalid actual SHA256 digest '{}': expected 64 hex characters",
            actual_hex
        )));
    }

    let diff = actual_bytes
        .iter()
        .zip(expected_bytes.iter())
        .fold(0u8, |acc, (a, b)| acc | (a ^ b));
    if diff != 0 {
        return Err(CliError::Api(format!(
            "SHA256 checksum mismatch! Expected {}, got {}. Refusing to install tampered or corrupted archive.",
            expected_hex, actual_hex
        )));
    }

    Ok(actual_hex.to_ascii_lowercase())
}

pub(crate) fn validate_archive_entry_path(raw_path: &str) -> Result<Vec<String>> {
    if raw_path.contains('\0') {
        return Err(CliError::Api(
            "Archive rejected: entry path contains NUL byte".to_string(),
        ));
    }

    let normalized = raw_path.replace('\\', "/");
    if normalized.starts_with('/') {
        return Err(CliError::Api(format!(
            "Archive rejected: absolute path '{}' is not permitted",
            raw_path
        )));
    }

    let mut segments = Vec::new();
    for segment in normalized.split('/') {
        if segment.is_empty() || segment == "." {
            continue;
        }
        if segment == ".." {
            return Err(CliError::Api(format!(
                "Archive rejected: path traversal detected in entry '{}'",
                raw_path
            )));
        }
        if segment.contains(':') {
            return Err(CliError::Api(format!(
                "Archive rejected: drive or device prefix detected in entry '{}'",
                raw_path
            )));
        }
        segments.push(segment.to_string());
    }

    // Secondary defense using std::path::Path components.
    for component in Path::new(&normalized).components() {
        match component {
            Component::CurDir | Component::Normal(_) => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(CliError::Api(format!(
                    "Archive rejected: unsafe path component in entry '{}'",
                    raw_path
                )));
            }
        }
    }

    Ok(segments)
}

struct BoundedReader<R> {
    inner: R,
    remaining: u64,
}

impl<R> BoundedReader<R> {
    fn new(inner: R, limit: u64) -> Self {
        Self {
            inner,
            remaining: limit,
        }
    }
}

impl<R: Read> Read for BoundedReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let max_to_read = (self.remaining.saturating_add(1)).min(buf.len() as u64) as usize;
        let n = self.inner.read(&mut buf[..max_to_read])?;
        if (n as u64) > self.remaining {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "decompressed archive exceeds safety limit",
            ));
        }
        self.remaining -= n as u64;
        Ok(n)
    }
}

#[cfg(test)]
pub(crate) fn extract_binary_from_archive(
    archive_bytes: &[u8],
    platform: TargetPlatform,
) -> Result<Vec<u8>> {
    extract_binary_from_archive_with_limits(
        archive_bytes,
        platform,
        MAX_EXTRACTED_BINARY_BYTES,
        MAX_DECOMPRESSED_ARCHIVE_BYTES,
        MAX_ARCHIVE_ENTRIES,
    )
}

#[cfg(test)]
pub(crate) fn extract_binary_from_archive_with_limits(
    archive_bytes: &[u8],
    platform: TargetPlatform,
    max_binary_bytes: u64,
    max_decompressed_bytes: u64,
    max_entries: usize,
) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    match platform.archive_ext {
        "tar.gz" => extract_binary_from_tar_gz_to_writer(
            std::io::Cursor::new(archive_bytes),
            &mut out,
            platform.binary_name,
            max_binary_bytes,
            max_decompressed_bytes,
            max_entries,
        )?,
        "zip" => extract_binary_from_zip_to_writer(
            std::io::Cursor::new(archive_bytes),
            &mut out,
            platform.binary_name,
            max_binary_bytes,
            max_entries,
        )?,
        other => {
            return Err(CliError::Config(format!(
                "Unsupported archive format '{}'",
                other
            )));
        }
    }
    Ok(out)
}

pub(crate) fn verify_open_file_sha256(file: &mut fs::File, expected_hex: &str) -> Result<String> {
    file.seek(SeekFrom::Start(0))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; STREAM_COPY_BUFFER_BYTES];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let actual_hex = hex::encode(hasher.finalize());
    let verified = verify_sha256_hex(&actual_hex, expected_hex)?;
    file.seek(SeekFrom::Start(0))?;
    Ok(verified)
}

pub(crate) fn extract_binary_from_verified_file_to_staged(
    mut archive_file: fs::File,
    expected_sha256: &str,
    platform: TargetPlatform,
    target_path: &Path,
) -> Result<(NamedTempFile, String)> {
    let verified_sha = verify_open_file_sha256(&mut archive_file, expected_sha256)?;
    let staged = extract_binary_from_open_file_to_staged_with_limits(
        archive_file,
        platform,
        target_path,
        MAX_EXTRACTED_BINARY_BYTES,
        MAX_DECOMPRESSED_ARCHIVE_BYTES,
        MAX_ARCHIVE_ENTRIES,
    )?;
    Ok((staged, verified_sha))
}

#[cfg(test)]
pub(crate) fn extract_binary_from_file_to_staged(
    archive_path: &Path,
    platform: TargetPlatform,
    target_path: &Path,
) -> Result<NamedTempFile> {
    extract_binary_from_file_to_staged_with_limits(
        archive_path,
        platform,
        target_path,
        MAX_EXTRACTED_BINARY_BYTES,
        MAX_DECOMPRESSED_ARCHIVE_BYTES,
        MAX_ARCHIVE_ENTRIES,
    )
}

#[cfg(test)]
pub(crate) fn extract_binary_from_file_to_staged_with_limits(
    archive_path: &Path,
    platform: TargetPlatform,
    target_path: &Path,
    max_binary_bytes: u64,
    max_decompressed_bytes: u64,
    max_entries: usize,
) -> Result<NamedTempFile> {
    let archive_file = fs::File::open(archive_path)?;
    extract_binary_from_open_file_to_staged_with_limits(
        archive_file,
        platform,
        target_path,
        max_binary_bytes,
        max_decompressed_bytes,
        max_entries,
    )
}

pub(crate) fn extract_binary_from_open_file_to_staged_with_limits(
    mut archive_file: fs::File,
    platform: TargetPlatform,
    target_path: &Path,
    max_binary_bytes: u64,
    max_decompressed_bytes: u64,
    max_entries: usize,
) -> Result<NamedTempFile> {
    let mut staged = prepare_staged_file(target_path)?;
    archive_file.seek(SeekFrom::Start(0))?;

    match platform.archive_ext {
        "tar.gz" => extract_binary_from_tar_gz_to_writer(
            BufReader::new(archive_file),
            &mut staged,
            platform.binary_name,
            max_binary_bytes,
            max_decompressed_bytes,
            max_entries,
        )?,
        "zip" => extract_binary_from_zip_to_writer(
            archive_file,
            &mut staged,
            platform.binary_name,
            max_binary_bytes,
            max_entries,
        )?,
        other => {
            return Err(CliError::Config(format!(
                "Unsupported archive format '{}'",
                other
            )));
        }
    }

    staged.flush()?;
    staged.as_file().sync_all()?;
    Ok(staged)
}

fn extract_binary_from_tar_gz_to_writer<R: Read, W: Write>(
    archive_reader: R,
    writer: &mut W,
    expected_binary: &str,
    max_binary_bytes: u64,
    max_decompressed_bytes: u64,
    max_entries: usize,
) -> Result<()> {
    let decoder = BoundedReader::new(GzDecoder::new(archive_reader), max_decompressed_bytes);
    let mut archive = Archive::new(decoder);
    let entries = archive
        .entries()
        .map_err(|err| CliError::Api(format!("Failed to read tar.gz archive: {}", err)))?;

    let mut found_binary = false;
    let mut entry_count: usize = 0;

    for entry_res in entries {
        entry_count += 1;
        if entry_count > max_entries {
            return Err(CliError::Api(format!(
                "Archive rejected: entry count exceeds safety limit of {}",
                max_entries
            )));
        }

        let mut entry = entry_res
            .map_err(|err| CliError::Api(format!("Corrupt tar.gz archive entry: {}", err)))?;

        let raw_path_bytes = entry.path_bytes();
        let raw_path = std::str::from_utf8(raw_path_bytes.as_ref()).map_err(|_| {
            CliError::Api("Archive rejected: non-UTF-8 entry path in tar.gz".to_string())
        })?;
        let segments = validate_archive_entry_path(raw_path)?;

        let entry_type = entry.header().entry_type();
        if entry_type.is_symlink() || entry_type.is_hard_link() || entry.link_name_bytes().is_some()
        {
            return Err(CliError::Api(format!(
                "Archive rejected: symlink/hardlink entry '{}' is not permitted",
                raw_path
            )));
        }
        if entry_type.is_character_special()
            || entry_type.is_block_special()
            || entry_type.is_fifo()
        {
            return Err(CliError::Api(format!(
                "Archive rejected: special device/FIFO entry '{}' is not permitted",
                raw_path
            )));
        }

        if entry_type.is_file() && segments.len() == 1 && segments[0] == expected_binary {
            if found_binary {
                return Err(CliError::Api(format!(
                    "Archive rejected: duplicate '{}' entries found",
                    expected_binary
                )));
            }
            let declared_size = entry.header().size().map_err(|err| {
                CliError::Api(format!(
                    "Corrupt tar.gz entry size for '{}': {}",
                    raw_path, err
                ))
            })?;
            if declared_size > max_binary_bytes {
                return Err(CliError::Api(format!(
                    "Archive rejected: extracted binary exceeds safety limit of {} bytes",
                    max_binary_bytes
                )));
            }
            copy_bounded(&mut entry, writer, max_binary_bytes)?;
            found_binary = true;
        }
    }

    if !found_binary {
        return Err(CliError::Api(format!(
            "Expected binary '{}' was not found in release archive.",
            expected_binary
        )));
    }
    Ok(())
}

fn extract_binary_from_zip_to_writer<R: Read + Seek, W: Write>(
    archive_reader: R,
    writer: &mut W,
    expected_binary: &str,
    max_binary_bytes: u64,
    max_entries: usize,
) -> Result<()> {
    let mut archive = ZipArchive::new(archive_reader)
        .map_err(|err| CliError::Api(format!("Failed to read zip archive: {}", err)))?;

    if archive.len() > max_entries {
        return Err(CliError::Api(format!(
            "Archive rejected: entry count exceeds safety limit of {}",
            max_entries
        )));
    }

    let mut found_binary = false;

    for idx in 0..archive.len() {
        let mut entry = archive
            .by_index(idx)
            .map_err(|err| CliError::Api(format!("Corrupt zip archive entry: {}", err)))?;

        let raw_name = entry
            .name()
            .map_err(|err| CliError::Api(format!("Invalid zip archive entry name: {}", err)))?
            .into_owned();
        let segments = validate_archive_entry_path(&raw_name)?;

        if entry.is_symlink() {
            return Err(CliError::Api(format!(
                "Archive rejected: symlink entry '{}' is not permitted",
                raw_name
            )));
        }
        if let Some(mode) = entry.unix_mode() {
            let file_type = mode & 0o170000;
            if matches!(
                file_type,
                0o120000 | 0o060000 | 0o020000 | 0o010000 | 0o140000
            ) {
                return Err(CliError::Api(format!(
                    "Archive rejected: special file entry '{}' is not permitted",
                    raw_name
                )));
            }
        }

        if !entry.is_dir() && segments.len() == 1 && segments[0] == expected_binary {
            if found_binary {
                return Err(CliError::Api(format!(
                    "Archive rejected: duplicate '{}' entries found",
                    expected_binary
                )));
            }
            if entry.size() > max_binary_bytes {
                return Err(CliError::Api(format!(
                    "Archive rejected: extracted binary exceeds safety limit of {} bytes",
                    max_binary_bytes
                )));
            }
            copy_bounded(&mut entry, writer, max_binary_bytes)?;
            found_binary = true;
        }
    }

    if !found_binary {
        return Err(CliError::Api(format!(
            "Expected binary '{}' was not found in release archive.",
            expected_binary
        )));
    }
    Ok(())
}

fn copy_bounded<R: Read, W: Write>(reader: &mut R, writer: &mut W, limit: u64) -> Result<u64> {
    let mut buf = vec![0u8; STREAM_COPY_BUFFER_BYTES];
    let mut total: u64 = 0;

    loop {
        let n = reader.read(&mut buf).map_err(|err| {
            CliError::Api(format!("Failed to extract binary from archive: {}", err))
        })?;
        if n == 0 {
            break;
        }
        total = total.saturating_add(n as u64);
        if total > limit {
            return Err(CliError::Api(format!(
                "Archive rejected: extracted binary exceeds safety limit of {} bytes",
                limit
            )));
        }
        writer.write_all(&buf[..n])?;
    }

    if total == 0 {
        return Err(CliError::Api(
            "Archive rejected: extracted binary is empty".to_string(),
        ));
    }
    Ok(total)
}

fn prepare_staged_file(target_path: &Path) -> Result<NamedTempFile> {
    if target_path.is_dir() {
        return Err(CliError::Config(format!(
            "Refusing to replace executable '{}': target path is a directory",
            target_path.display()
        )));
    }

    let target_dir = target_path.parent().ok_or_else(|| {
        CliError::Config(format!(
            "Cannot determine parent directory for executable '{}'",
            target_path.display()
        ))
    })?;

    #[cfg(windows)]
    {
        if is_windows_reparse_point(target_path)? {
            return Err(CliError::Config(format!(
                "Refusing to replace '{}': target executable is a symlink or reparse point",
                target_path.display()
            )));
        }
        if is_windows_reparse_point(target_dir)? {
            return Err(CliError::Config(format!(
                "Refusing to stage update in '{}': directory is a symlink or reparse point",
                target_dir.display()
            )));
        }
    }

    NamedTempFile::new_in(target_dir).map_err(|err| {
        if err.kind() == std::io::ErrorKind::PermissionDenied {
            CliError::Config(format!(
                "Cannot write to '{}' (permission denied). Re-run with elevated privileges or install aecli in a user-writable directory.",
                target_dir.display()
            ))
        } else {
            CliError::Config(format!(
                "Failed to create temporary update file in '{}': {}",
                target_dir.display(),
                err
            ))
        }
    })
}

pub(crate) async fn replace_binary_shielded(
    target_path: PathBuf,
    staged: NamedTempFile,
    shield: &Arc<SignalShield>,
) -> Result<()> {
    shield.check_interrupted()?;
    let guard = shield.enter_owned();
    tokio::task::spawn_blocking(move || {
        let _guard = guard;
        replace_binary_from_staged(&target_path, staged)
    })
    .await
    .map_err(|err| CliError::Config(format!("Binary replacement task failed: {}", err)))?
}

#[cfg(test)]
pub(crate) fn replace_binary(target_path: &Path, binary_bytes: &[u8]) -> Result<()> {
    let mut staged = prepare_staged_file(target_path)?;
    staged.write_all(binary_bytes)?;
    staged.flush()?;
    staged.as_file().sync_all()?;
    replace_binary_from_staged(target_path, staged)
}

pub(crate) fn replace_binary_from_staged(target_path: &Path, staged: NamedTempFile) -> Result<()> {
    if target_path.is_dir() {
        return Err(CliError::Config(format!(
            "Refusing to replace executable '{}': target path is a directory",
            target_path.display()
        )));
    }

    let _shield_guard = global_shield().enter();

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let perms = fs::Permissions::from_mode(0o755);
        staged.as_file().set_permissions(perms)?;
        staged.persist(target_path).map_err(|err| {
            CliError::Config(format!(
                "Failed to atomically replace '{}': {}",
                target_path.display(),
                err.error
            ))
        })?;
        Ok(())
    }

    #[cfg(windows)]
    {
        replace_binary_windows(target_path, staged)
    }

    #[cfg(not(any(unix, windows)))]
    {
        staged.persist(target_path).map_err(|err| {
            CliError::Config(format!(
                "Failed to replace '{}': {}",
                target_path.display(),
                err.error
            ))
        })?;
        Ok(())
    }
}

#[cfg(windows)]
fn is_windows_reparse_point(path: &Path) -> Result<bool> {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
    match fs::symlink_metadata(path) {
        Ok(meta) => Ok((meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(err.into()),
    }
}

#[cfg(windows)]
fn replace_binary_windows(target_path: &Path, staged: NamedTempFile) -> Result<()> {
    if is_windows_reparse_point(target_path)? {
        return Err(CliError::Config(format!(
            "Refusing to replace '{}': target executable is a symlink or reparse point",
            target_path.display()
        )));
    }
    if let Some(parent) = target_path.parent() {
        if is_windows_reparse_point(parent)? {
            return Err(CliError::Config(format!(
                "Refusing to replace '{}': target directory '{}' is a symlink or reparse point",
                target_path.display(),
                parent.display()
            )));
        }
    }

    let file_name = target_path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| {
            CliError::Config(format!(
                "Invalid target executable filename '{}'",
                target_path.display()
            ))
        })?;

    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let backup_path = target_path.with_file_name(format!(
        "{}.{}.{}.old",
        file_name,
        std::process::id(),
        nonce
    ));
    if is_windows_reparse_point(&backup_path)? {
        return Err(CliError::Config(format!(
            "Refusing to use backup path '{}': path is a symlink or reparse point",
            backup_path.display()
        )));
    }

    // Close the staged file handle before renaming on Windows.
    let staged_temp_path = staged.into_temp_path();
    let staged_path = staged_temp_path.to_path_buf();

    let had_existing = fs::symlink_metadata(target_path).is_ok();
    if had_existing {
        fs::rename(target_path, &backup_path).map_err(|err| {
            CliError::Config(format!(
                "Failed to move existing executable '{}' aside to '{}': {}",
                target_path.display(),
                backup_path.display(),
                err
            ))
        })?;
    }

    if let Err(err) = fs::rename(&staged_path, target_path) {
        if had_existing {
            if let Err(rollback_err) = fs::rename(&backup_path, target_path) {
                return Err(CliError::Config(format!(
                    "Failed to move updated executable into place at '{}' ({}), and rollback from '{}' also failed ({})",
                    target_path.display(),
                    err,
                    backup_path.display(),
                    rollback_err
                )));
            }
        }
        return Err(CliError::Config(format!(
            "Failed to move updated executable into place at '{}': {}",
            target_path.display(),
            err
        )));
    }

    // Disarm automatic deletion now that the staged file has been moved into place.
    let _ = staged_temp_path.keep();

    // Best-effort cleanup of the old executable (fails harmlessly if it is still running).
    if had_existing {
        let _ = fs::remove_file(&backup_path);
    }

    Ok(())
}

#[cfg(test)]
#[path = "update.tests.rs"]
mod tests;
