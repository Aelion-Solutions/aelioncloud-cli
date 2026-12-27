use crate::api::ApiClient;
use crate::cli::{non_empty_env, CommandContext};
use crate::config::{AuthKind, Config};
use crate::error::{redact_secrets, CliError, Result};
use crate::logging::log_dir;
use crate::types::{DetailedHealth, PublicHealth};
use crate::utils::{create_spinner, print_json, print_section, print_success};
use colored::Colorize;
use serde::Serialize;
use std::time::{Duration, Instant};

const DIAGNOSTIC_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Serialize)]
struct DoctorConnectivityReport {
    health_url: String,
    reachable: bool,
    status: Option<u16>,
    latency_ms: Option<u128>,
    detail: String,
    suggestion: Option<String>,
}

#[derive(Debug, Serialize)]
struct DoctorAuthReport {
    token_present: bool,
    valid: bool,
    auth_method: String,
    auth_source: String,
    status: String,
    #[serde(skip_serializing)]
    http_status: Option<u16>,
    suggestion: Option<String>,
}

#[derive(Debug, Serialize)]
struct DoctorReport {
    healthy: bool,
    version: &'static str,
    release: &'static str,
    rust: &'static str,
    profile: Option<String>,
    host: String,
    host_override: bool,
    host_source: String,
    config_path: String,
    config_exists: bool,
    log_dir: String,
    authenticated: bool,
    connectivity: DoctorConnectivityReport,
    auth: DoctorAuthReport,
}

#[derive(Debug, Serialize)]
struct VersionBackendInfo {
    health: Option<String>,
    backend_version: Option<String>,
    node_version: Option<String>,
    uptime: Option<String>,
    database: Option<String>,
}

pub async fn status(context: &CommandContext) -> Result<()> {
    let config = context.load_config()?;

    let spinner = create_spinner(context.spinner_enabled(), "Checking system status...");

    let client = ApiClient::new(config.clone());
    let detailed_health = if config.is_authenticated() {
        client
            .get::<DetailedHealth>("/api/health/detailed")
            .await
            .ok()
    } else {
        None
    };

    if let Some(health) = detailed_health {
        spinner.finish_and_clear();

        if context.json_output() {
            print_json(&health);
            return Ok(());
        }

        if context.quiet() {
            return Ok(());
        }

        print_section("System Status");
        println!();
        println!(
            "  {:<12} {}",
            "Status:".bright_black(),
            format_status_label(&health.status)
        );
        println!(
            "  {:<12} {}",
            "Version:".bright_black(),
            health
                .version
                .unwrap_or_else(|| "N/A".bright_black().to_string())
        );
        println!(
            "  {:<12} {}",
            "Uptime:".bright_black(),
            health
                .uptime
                .map(format_uptime)
                .unwrap_or_else(|| "N/A".bright_black().to_string())
        );
        println!(
            "  {:<12} {}",
            "Database:".bright_black(),
            if health
                .database
                .as_ref()
                .and_then(|database| database.connected)
                .unwrap_or(false)
            {
                "Connected".green()
            } else {
                "Disconnected".red()
            }
        );
        println!();
        println!(
            "  {:<12} {}",
            "Servers:".bright_black(),
            health.total_servers.unwrap_or(0.0) as i64
        );
        println!(
            "  {:<12} {}",
            "Nodes:".bright_black(),
            health.total_nodes.unwrap_or(0.0) as i64
        );
        println!();

        return Ok(());
    }

    let result = client.get::<PublicHealth>("/api/health").await;
    spinner.finish_and_clear();
    let health = result?;

    if context.json_output() {
        print_json(&health);
        return Ok(());
    }

    if context.quiet() {
        return Ok(());
    }

    print_section("System Status");
    println!();
    println!(
        "  {:<12} {}",
        "Status:".bright_black(),
        format_status_label(&health.status)
    );
    println!(
        "  {:<12} {}",
        "Timestamp:".bright_black(),
        health.timestamp.bright_black()
    );
    println!();

    Ok(())
}

pub async fn health(context: &CommandContext) -> Result<()> {
    let config = context.load_config()?;

    let spinner = create_spinner(context.spinner_enabled(), "Running health check...");
    let started = Instant::now();

    let client = ApiClient::new(config);
    let result = client.get::<PublicHealth>("/api/health").await;
    let elapsed_ms = started.elapsed().as_millis();
    spinner.finish_and_clear();
    let health = result?;

    if context.json_output() {
        print_json(&serde_json::json!({
            "status": "ok",
            "health": health,
        }));
        return Ok(());
    }

    if context.quiet() {
        return Ok(());
    }

    print_success("Health check passed");
    println!();
    println!(
        "  {:<14} {}",
        "Status:".bright_black(),
        format_status_label(&health.status)
    );
    println!(
        "  {:<14} {}",
        "Response Time:".bright_black(),
        format!("{}ms", elapsed_ms).bright_black()
    );
    println!();
    Ok(())
}

pub async fn doctor(context: &CommandContext) -> Result<()> {
    doctor_with_env(context, &non_empty_env).await
}

pub(crate) async fn doctor_with_env(
    context: &CommandContext,
    env_lookup: &dyn Fn(&str) -> Option<String>,
) -> Result<()> {
    let config = context.load_config_with_env(env_lookup)?;
    let config_path = Config::resolved_path(context.config_path())?;
    let log_directory = log_dir()?;
    let spinner = create_spinner(context.spinner_enabled(), "Running diagnostics...");

    let env_host = env_lookup("AELION_HOST");
    let env_api_key = env_lookup("AELION_API_KEY");
    let env_token = env_lookup("AELION_TOKEN");

    let host_override = context.global().host.is_some() || env_host.is_some();
    let host_source = if context.global().host.is_some() {
        "command flag (--host)".to_string()
    } else if env_host.is_some() {
        "environment (AELION_HOST)".to_string()
    } else if let Some(profile) = &config.selected_profile {
        format!("profile '{}'", profile)
    } else if config_path.exists() {
        "saved config".to_string()
    } else {
        "default fallback".to_string()
    };

    let auth_source = if env_api_key.is_some() {
        "environment (AELION_API_KEY)".to_string()
    } else if env_token.is_some() {
        "environment (AELION_TOKEN)".to_string()
    } else if config.is_authenticated() {
        "secure storage".to_string()
    } else {
        "none".to_string()
    };

    let connectivity = check_health_endpoint(&config).await;
    let mut auth = check_auth_endpoint(&config).await;
    auth.auth_source = auth_source;

    spinner.finish_and_clear();

    let healthy = connectivity.reachable && (!auth.token_present || auth.valid);

    let report = DoctorReport {
        healthy,
        version: crate::VERSION,
        release: env!("AELION_RELEASE_TYPE"),
        rust: env!("AELION_RUSTC_VERSION"),
        profile: config.selected_profile.clone(),
        host: config.host.clone(),
        host_override,
        host_source,
        config_path: config_path.display().to_string(),
        config_exists: config_path.exists(),
        log_dir: log_directory.display().to_string(),
        authenticated: config.is_authenticated(),
        connectivity,
        auth,
    };

    if context.json_output() {
        print_json(&report);
    } else if !context.quiet() {
        print_doctor_human(&report);
    }

    if !report.connectivity.reachable {
        return Err(if report.connectivity.status.is_some() {
            CliError::Api(format!("Doctor failed: {}", report.connectivity.detail))
        } else {
            CliError::Network(format!(
                "Doctor failed: {} ({})",
                report.connectivity.detail, report.connectivity.health_url
            ))
        });
    }

    if report.auth.token_present && !report.auth.valid {
        return Err(match report.auth.http_status {
            Some(401) => CliError::Auth(format!("Doctor failed: {}", report.auth.status)),
            Some(403) => CliError::Forbidden(format!("Doctor failed: {}", report.auth.status)),
            None => CliError::Network(format!("Doctor failed: {}", report.auth.status)),
            _ => CliError::Api(format!("Doctor failed: {}", report.auth.status)),
        });
    }

    Ok(())
}

fn print_doctor_human(report: &DoctorReport) {
    print_section("Doctor");
    println!();
    println!(
        "  {:<16} {}",
        "Version:".bright_black(),
        report.version.bold()
    );
    println!(
        "  {:<16} {}",
        "Release:".bright_black(),
        report.release.bright_black()
    );
    println!(
        "  {:<16} {}",
        "Rust:".bright_black(),
        report.rust.bright_black()
    );
    if let Some(profile) = &report.profile {
        println!("  {:<16} {}", "Profile:".bright_black(), profile.bold());
    }
    println!("  {:<16} {}", "Host:".bright_black(), report.host);
    println!(
        "  {:<16} {}",
        "Host Source:".bright_black(),
        if report.host_override {
            report.host_source.yellow().to_string()
        } else if report.config_exists {
            report.host_source.green().to_string()
        } else {
            report.host_source.bright_black().to_string()
        }
    );
    println!(
        "  {:<16} {}",
        "Config Path:".bright_black(),
        report.config_path.bright_black()
    );
    println!(
        "  {:<16} {}",
        "Logs:".bright_black(),
        report.log_dir.bright_black()
    );
    println!(
        "  {:<16} {}",
        "Authenticated:".bright_black(),
        if report.authenticated {
            "yes".green().to_string()
        } else {
            "no".yellow().to_string()
        }
    );
    println!();

    print_section("Connectivity");
    println!();
    println!(
        "  {:<16} {}",
        "Health URL:".bright_black(),
        report.connectivity.health_url.bright_black()
    );
    println!(
        "  {:<16} {}",
        "Reachable:".bright_black(),
        if report.connectivity.reachable {
            "yes".green().to_string()
        } else {
            "no".red().to_string()
        }
    );
    if let Some(status) = report.connectivity.status {
        println!("  {:<16} {}", "HTTP Status:".bright_black(), status);
    }
    if let Some(latency_ms) = report.connectivity.latency_ms {
        println!("  {:<16} {} ms", "Latency:".bright_black(), latency_ms);
    }
    println!(
        "  {:<16} {}",
        "Detail:".bright_black(),
        report.connectivity.detail
    );
    if let Some(suggestion) = &report.connectivity.suggestion {
        println!("  {:<16} {}", "Try:".bright_black(), suggestion);
    }
    println!();

    print_section("Authentication");
    println!();
    println!(
        "  {:<16} {}",
        "Token Present:".bright_black(),
        if report.auth.token_present {
            "yes".green().to_string()
        } else {
            "no".yellow().to_string()
        }
    );
    println!(
        "  {:<16} {}",
        "Auth Source:".bright_black(),
        report.auth.auth_source
    );
    println!(
        "  {:<16} {}",
        "Method:".bright_black(),
        report.auth.auth_method
    );
    println!("  {:<16} {}", "Status:".bright_black(), report.auth.status);
    if let Some(suggestion) = &report.auth.suggestion {
        println!("  {:<16} {}", "Try:".bright_black(), suggestion);
    }
    println!();
}

pub async fn version(context: &CommandContext) -> Result<()> {
    let rust_version = env!("AELION_RUSTC_VERSION");
    let backend = collect_backend_version_info(context).await?;

    if context.json_output() {
        print_json(&serde_json::json!({
            "version": crate::VERSION,
            "release": env!("AELION_RELEASE_TYPE"),
            "rust": rust_version,
            "platform": format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
            "backend": backend,
        }));
        return Ok(());
    }

    if context.quiet() {
        println!("{}", crate::VERSION);
        return Ok(());
    }

    print_section("Aelion CLI");
    println!();
    println!(
        "  {:<12} {}",
        "Version:".bright_black(),
        crate::VERSION.bold()
    );
    println!(
        "  {:<12} {}",
        "Release:".bright_black(),
        env!("AELION_RELEASE_TYPE").bright_black()
    );
    println!(
        "  {:<12} {}",
        "Rust:".bright_black(),
        rust_version.bright_black()
    );
    println!(
        "  {:<12} {}",
        "Platform:".bright_black(),
        format!("{} {}", std::env::consts::OS, std::env::consts::ARCH).bright_black()
    );
    println!();

    if let Some(backend) = backend {
        print_section("Backend");
        println!();
        if let Some(health) = backend.health {
            println!(
                "  {:<12} {}",
                "Health:".bright_black(),
                format_status_label(&health)
            );
        }
        if let Some(version) = backend.backend_version {
            println!("  {:<12} {}", "Version:".bright_black(), version);
        }
        if let Some(node_version) = backend.node_version {
            println!("  {:<12} {}", "Runtime:".bright_black(), node_version);
        }
        if let Some(uptime) = backend.uptime {
            println!("  {:<12} {}", "Uptime:".bright_black(), uptime);
        }
        if let Some(database) = backend.database {
            let styled = if database.eq_ignore_ascii_case("connected") {
                database.green().to_string()
            } else {
                database.red().to_string()
            };
            println!("  {:<12} {}", "Database:".bright_black(), styled);
        }
        println!();
    }

    Ok(())
}

fn build_diagnostic_client(
    timeout: Duration,
    component: &str,
) -> std::result::Result<reqwest::Client, reqwest::Error> {
    reqwest::Client::builder()
        .connect_timeout(timeout)
        .timeout(timeout)
        .redirect(ApiClient::safe_redirect_policy())
        .user_agent(format!("aecli/{}/{}", crate::VERSION, component))
        .build()
}

async fn check_health_endpoint(config: &Config) -> DoctorConnectivityReport {
    check_health_endpoint_with_timeout(config, DIAGNOSTIC_TIMEOUT).await
}

async fn check_health_endpoint_with_timeout(
    config: &Config,
    timeout: Duration,
) -> DoctorConnectivityReport {
    let health_url = format!("{}/api/health", config.host);
    let client = build_diagnostic_client(timeout, "doctor");

    let Ok(client) = client else {
        return DoctorConnectivityReport {
            health_url,
            reachable: false,
            status: None,
            latency_ms: None,
            detail: "Failed to create HTTP client".to_string(),
            suggestion: Some(
                "Retry the command and check local TLS or proxy settings.".to_string(),
            ),
        };
    };

    let started = Instant::now();
    match client.get(&health_url).send().await {
        Ok(response) => {
            let status = response.status();
            DoctorConnectivityReport {
                health_url,
                reachable: status.is_success(),
                status: Some(status.as_u16()),
                latency_ms: Some(started.elapsed().as_millis()),
                detail: if status.is_success() {
                    "Health endpoint responded successfully.".to_string()
                } else {
                    format!("Health endpoint responded with {}.", status)
                },
                suggestion: if status.is_success() {
                    None
                } else {
                    Some(
                        "Check backend startup logs and confirm /api/health is exposed on this host."
                            .to_string(),
                    )
                },
            }
        }
        Err(error) if error.is_connect() => DoctorConnectivityReport {
            health_url,
            reachable: false,
            status: None,
            latency_ms: Some(started.elapsed().as_millis()),
            detail: "Connection failed before the backend returned a response.".to_string(),
            suggestion: Some(
                "Start the backend or override --host with the correct API URL.".to_string(),
            ),
        },
        Err(error) if error.is_timeout() => DoctorConnectivityReport {
            health_url,
            reachable: false,
            status: None,
            latency_ms: Some(started.elapsed().as_millis()),
            detail: "Connection timed out while waiting for the backend.".to_string(),
            suggestion: Some(
                "Check backend load, firewall rules, or whether the configured host is reachable."
                    .to_string(),
            ),
        },
        Err(error) => DoctorConnectivityReport {
            health_url,
            reachable: false,
            status: None,
            latency_ms: Some(started.elapsed().as_millis()),
            detail: format!("Request failed: {}", redact_secrets(&error.to_string())),
            suggestion: Some(
                "Re-run with -v for logs and confirm the configured host is valid.".to_string(),
            ),
        },
    }
}

async fn check_auth_endpoint(config: &Config) -> DoctorAuthReport {
    check_auth_endpoint_with_timeout(config, DIAGNOSTIC_TIMEOUT).await
}

async fn check_auth_endpoint_with_timeout(config: &Config, timeout: Duration) -> DoctorAuthReport {
    let Some(token) = config
        .token
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    else {
        return DoctorAuthReport {
            token_present: false,
            valid: false,
            auth_method: "none".to_string(),
            auth_source: "none".to_string(),
            status: "No stored access token.".to_string(),
            http_status: None,
            suggestion: Some("Run aecli login to authenticate.".to_string()),
        };
    };

    let auth_url = format!("{}/api/auth/me", config.host);
    let client = build_diagnostic_client(timeout, "doctor");

    let Ok(client) = client else {
        return DoctorAuthReport {
            token_present: true,
            valid: false,
            auth_method: auth_method_label(config.auth_kind()).to_string(),
            auth_source: "unknown".to_string(),
            status: "Token found, but auth diagnostics could not create an HTTP client."
                .to_string(),
            http_status: None,
            suggestion: Some(
                "Retry the command after checking local TLS or proxy settings.".to_string(),
            ),
        };
    };

    let mut request = client.get(&auth_url);
    request = match config.auth_kind() {
        AuthKind::Jwt => request.bearer_auth(token),
        AuthKind::ApiKey => request.header("X-API-Key", token),
    };

    match request.send().await {
        Ok(response) if response.status().is_success() => DoctorAuthReport {
            token_present: true,
            valid: true,
            auth_method: auth_method_label(config.auth_kind()).to_string(),
            auth_source: "unknown".to_string(),
            status: "Stored token is accepted by /api/auth/me.".to_string(),
            http_status: Some(response.status().as_u16()),
            suggestion: None,
        },
        Ok(response) if response.status() == reqwest::StatusCode::UNAUTHORIZED => {
            DoctorAuthReport {
                token_present: true,
                valid: false,
                auth_method: auth_method_label(config.auth_kind()).to_string(),
                auth_source: "unknown".to_string(),
                status: "Stored token was rejected by the backend.".to_string(),
                http_status: Some(401),
                suggestion: Some("Run aecli login again to refresh the saved token.".to_string()),
            }
        }
        Ok(response) if response.status() == reqwest::StatusCode::FORBIDDEN => DoctorAuthReport {
            token_present: true,
            valid: false,
            auth_method: auth_method_label(config.auth_kind()).to_string(),
            auth_source: "unknown".to_string(),
            status: "Stored credentials authenticated, but the current API key is missing required permissions."
                .to_string(),
            http_status: Some(403),
            suggestion: Some(
                "Generate an API key with broader permissions or use a JWT login."
                    .to_string(),
            ),
        },
        Ok(response) => DoctorAuthReport {
            token_present: true,
            valid: false,
            auth_method: auth_method_label(config.auth_kind()).to_string(),
            auth_source: "unknown".to_string(),
            status: format!("Auth check returned {}.", response.status()),
            http_status: Some(response.status().as_u16()),
            suggestion: Some("Check backend auth route availability and logs.".to_string()),
        },
        Err(error) if error.is_connect() || error.is_timeout() => DoctorAuthReport {
            token_present: true,
            valid: false,
            auth_method: auth_method_label(config.auth_kind()).to_string(),
            auth_source: "unknown".to_string(),
            status: "Token found, but auth endpoint could not be reached.".to_string(),
            http_status: None,
            suggestion: Some("Fix connectivity first, then rerun aecli doctor.".to_string()),
        },
        Err(error) => DoctorAuthReport {
            token_present: true,
            valid: false,
            auth_method: auth_method_label(config.auth_kind()).to_string(),
            auth_source: "unknown".to_string(),
            status: format!("Auth check failed: {}", redact_secrets(&error.to_string())),
            http_status: None,
            suggestion: Some(
                "Re-run with -v for logs and inspect the backend auth route.".to_string(),
            ),
        },
    }
}

fn decode_public_health(value: serde_json::Value) -> Result<PublicHealth> {
    let payload = if value
        .get("success")
        .and_then(|entry| entry.as_bool())
        .unwrap_or(false)
    {
        value.get("data").cloned().unwrap_or(value)
    } else {
        value
    };

    serde_json::from_value(payload)
        .map_err(|error| CliError::Network(format!("Failed to decode health response: {}", error)))
}

async fn collect_backend_version_info(
    context: &CommandContext,
) -> Result<Option<VersionBackendInfo>> {
    let config = context.load_config()?;
    let health_url = format!("{}/api/health", config.host);
    let client = build_diagnostic_client(DIAGNOSTIC_TIMEOUT, "version")
        .map_err(|error| CliError::Network(format!("Failed to create HTTP client: {}", error)))?;

    let health_response = client.get(&health_url).send().await;
    let health_response = match health_response {
        Ok(response) if response.status().is_success() => response,
        Ok(_) | Err(_) => return Ok(None),
    };

    let health_bytes = crate::api::read_response_bytes_bounded(health_response, 1024 * 1024)
        .await
        .map_err(|error| CliError::Network(format!("Failed to read health response: {}", error)))?;
    let raw_value =
        serde_json::from_slice::<serde_json::Value>(&health_bytes).map_err(|error| {
            CliError::Network(format!("Failed to decode health response: {}", error))
        })?;
    let public_health = decode_public_health(raw_value)?;

    let mut backend = VersionBackendInfo {
        health: Some(normalize_status_label(&public_health.status)),
        backend_version: None,
        node_version: None,
        uptime: None,
        database: None,
    };

    if !config.is_authenticated() {
        return Ok(Some(backend));
    }

    let auth_client = ApiClient::new(config.clone());
    if let Err(error) = auth_client.get::<serde_json::Value>("/api/auth/me").await {
        tracing::debug!(error = %error, "skipping detailed backend version info");
        return Ok(Some(backend));
    }

    match auth_client
        .get::<DetailedHealth>("/api/health/detailed")
        .await
    {
        Ok(health) => {
            backend.health = Some(normalize_status_label(&health.status));
            backend.backend_version = health.version;
            backend.node_version = health.node_version;
            backend.uptime = health.uptime.map(format_uptime);
            backend.database = health.database.and_then(|database| {
                database.connected.map(|connected| {
                    if connected {
                        "Connected".to_string()
                    } else {
                        "Disconnected".to_string()
                    }
                })
            });
            Ok(Some(backend))
        }
        Err(error) => {
            tracing::debug!(error = %error, "detailed backend health unavailable for version output");
            Ok(Some(backend))
        }
    }
}

fn auth_method_label(auth_kind: AuthKind) -> &'static str {
    match auth_kind {
        AuthKind::Jwt => "jwt",
        AuthKind::ApiKey => "api_key",
    }
}

fn normalize_status_label(status: &str) -> String {
    match status.to_ascii_lowercase().as_str() {
        "ok" | "ready" | "healthy" => "HEALTHY".to_string(),
        "degraded" => "DEGRADED".to_string(),
        "not_ready" | "unhealthy" | "error" => "UNHEALTHY".to_string(),
        _ => status.to_uppercase(),
    }
}

fn format_status_label(status: &str) -> colored::ColoredString {
    match status.to_ascii_lowercase().as_str() {
        "ok" | "ready" | "healthy" => "HEALTHY".green(),
        "degraded" => "DEGRADED".yellow(),
        "not_ready" | "unhealthy" | "error" => "UNHEALTHY".red(),
        _ => status.to_uppercase().bright_black(),
    }
}

fn format_uptime(uptime_seconds: f64) -> String {
    let total_seconds = if uptime_seconds.is_finite() {
        uptime_seconds.max(0.0)
    } else {
        0.0
    };
    let hours = (total_seconds / 3600.0).floor() as i64;
    let minutes = ((total_seconds % 3600.0) / 60.0).floor() as i64;
    format!("{}h {}m", hours, minutes)
}

#[cfg(test)]
#[path = "system.tests.rs"]
mod tests;
