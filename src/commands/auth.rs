use crate::api::ApiClient;
use crate::cli::CommandContext;
use crate::config::AuthKind;
use crate::error::{CliError, Result};
use crate::types::{LoginRequest, LoginResponse, User};
use crate::utils::{create_spinner, print_error, print_info, print_json, print_success};
use colored::Colorize;
use dialoguer::{Input, Password};

fn redact_secret(err: CliError, secrets: &[&str]) -> CliError {
    let sanitize = |mut msg: String| {
        for secret in secrets {
            if !secret.is_empty() && msg.contains(secret) {
                msg = msg.replace(secret, "[REDACTED]");
            }
        }
        msg
    };

    match err {
        CliError::Api(msg) => CliError::Api(sanitize(msg)),
        CliError::Auth(msg) => CliError::Auth(sanitize(msg)),
        CliError::Config(msg) => CliError::Config(sanitize(msg)),
        CliError::Network(msg) => CliError::Network(sanitize(msg)),
        CliError::Json(msg) => CliError::Json(sanitize(msg)),
        CliError::NotImplemented(msg) => CliError::NotImplemented(sanitize(msg)),
    }
}

fn map_prompt_error(field: &str, hint: &str, err: impl std::fmt::Display) -> CliError {
    CliError::Config(format!(
        "Failed to read {} interactively ({}): {}",
        field, hint, err
    ))
}

fn prompt_username() -> Result<String> {
    Input::new()
        .with_prompt("Username")
        .interact_text()
        .map_err(|err| {
            map_prompt_error(
                "username",
                "pass --username or --api-key in non-interactive shells",
                err,
            )
        })
}

fn prompt_password() -> Result<String> {
    Password::new()
        .with_prompt("Password")
        .interact()
        .map_err(|err| {
            map_prompt_error(
                "password",
                "pass --password or --api-key in non-interactive shells",
                err,
            )
        })
}

pub async fn login(
    context: &CommandContext,
    username: Option<String>,
    password: Option<String>,
    api_key: Option<String>,
) -> Result<()> {
    login_with_prompts(
        context,
        username,
        password,
        api_key,
        prompt_username,
        prompt_password,
    )
    .await
}

async fn login_with_prompts<FU, FP>(
    context: &CommandContext,
    username: Option<String>,
    password: Option<String>,
    api_key: Option<String>,
    read_username: FU,
    read_password: FP,
) -> Result<()>
where
    FU: FnOnce() -> Result<String>,
    FP: FnOnce() -> Result<String>,
{
    let mut config = context.load_config_for_login()?;

    if let Some(h) = context.global().host.as_ref() {
        config.set_host(h)?;
        print_info(&format!("Host set to: {}", h));
    }

    if let Some(raw_api_key) = api_key {
        let trimmed_key = raw_api_key.trim().to_string();
        if trimmed_key.is_empty() {
            return Err(CliError::Auth("API key cannot be empty".to_string()));
        }

        let spinner = create_spinner(context.spinner_enabled(), "Authenticating with API key...");
        config.set_auth_kind(AuthKind::ApiKey);
        config.token = Some(trimmed_key.clone());
        config.refresh_token = None;

        let client = ApiClient::new(config.clone());
        match client.get::<User>("/api/auth/me").await {
            Ok(user) => {
                config.user_id = Some(user.id);
                config.username = Some(user.username.clone());
                context.save_config(&config)?;

                spinner.finish_and_clear();
                if context.json_output() {
                    print_json(&serde_json::json!({
                        "status": "ok",
                        "message": "API key login successful",
                        "host": config.host,
                        "username": config.username,
                        "authMethod": "api_key",
                    }));
                    return Ok(());
                }

                print_success("API key login successful");
                print_info(&format!(
                    "Logged in as {}",
                    config.username.as_deref().unwrap_or("unknown").bold()
                ));
                print_info(&format!("Host: {}", config.host.bright_black()));
                print_info("Auth method: api_key");
                return Ok(());
            }
            Err(error) => {
                spinner.finish_and_clear();
                print_error("API key login failed");
                return Err(redact_secret(error, &[trimmed_key.as_str()]));
            }
        }
    }

    // Get credentials
    let username = match username {
        Some(u) => u,
        None => read_username()?,
    };
    let username = username.trim().to_string();
    if username.is_empty() {
        return Err(CliError::Auth("Username cannot be empty".to_string()));
    }

    let password = match password {
        Some(p) => p,
        None => read_password()?,
    };
    if password.trim().is_empty() {
        return Err(CliError::Auth("Password cannot be empty".to_string()));
    }

    // Show spinner
    let spinner = create_spinner(context.spinner_enabled(), "Authenticating...");

    // Login
    let client = ApiClient::new(config.clone());
    let request = LoginRequest {
        username,
        password: password.clone(),
    };

    match client
        .post::<LoginResponse, _>("/api/auth/cli/login", &request)
        .await
    {
        Ok(response) => {
            if response.requires_two_factor == Some(true)
                || response.requires_two_factor_setup == Some(true)
            {
                spinner.finish_and_clear();
                return Err(CliError::Auth(
                    "Two-factor authentication is required for this account. Authenticate with --api-key or complete 2FA in the panel."
                        .to_string(),
                ));
            }
            if response.access_token.trim().is_empty() {
                spinner.finish_and_clear();
                return Err(CliError::Auth(
                    "Login response did not include an access token".to_string(),
                ));
            }

            config.set_auth_kind(AuthKind::Jwt);
            config.token = Some(response.access_token);
            config.refresh_token = response.refresh_token;
            if let Some(user) = response.user {
                config.user_id = Some(user.id);
                config.username = Some(user.username.clone());
            }
            context.save_config(&config)?;

            spinner.finish_and_clear();
            if context.json_output() {
                print_json(&serde_json::json!({
                    "status": "ok",
                    "message": "Login successful",
                    "host": config.host,
                    "username": config.username,
                }));
                return Ok(());
            }

            print_success("Login successful!");
            print_info(&format!(
                "Logged in as {}",
                config.username.as_deref().unwrap_or("unknown").bold()
            ));
            print_info(&format!("Host: {}", config.host.bright_black()));
            print_info("Auth method: jwt");
            Ok(())
        }
        Err(e) => {
            spinner.finish_and_clear();
            print_error("Login failed");
            Err(redact_secret(e, &[password.as_str()]))
        }
    }
}

pub async fn logout(context: &CommandContext) -> Result<()> {
    let mut config = context.load_config()?;

    if !config.is_authenticated() {
        if context.json_output() {
            print_json(&serde_json::json!({ "authenticated": false }));
        } else {
            print_info("You are not logged in");
        }
        return Ok(());
    }

    let spinner = create_spinner(context.spinner_enabled(), "Logging out...");

    if !config.is_api_key_auth() {
        let client = ApiClient::new(config.clone());
        let _ = client
            .post::<serde_json::Value, _>("/api/auth/logout", &serde_json::json!({}))
            .await;
    }

    let clear_result = config.clear_with_path(context.config_path());
    spinner.finish_and_clear();
    clear_result?;

    if context.json_output() {
        print_json(&serde_json::json!({ "status": "ok", "message": "Logged out" }));
        return Ok(());
    }

    print_success("Logged out successfully");
    Ok(())
}

pub async fn whoami(context: &CommandContext) -> Result<()> {
    let config = context.require_auth()?;

    let spinner = create_spinner(context.spinner_enabled(), "Fetching user info...");

    let client = ApiClient::new(config.clone());
    match client.get::<User>("/api/auth/me").await {
        Ok(user) => {
            spinner.finish_and_clear();
            if context.json_output() {
                print_json(&user);
                return Ok(());
            }

            print_success("Authenticated");
            println!();
            println!(
                "  {:<12} {}",
                "Username:".bright_black(),
                user.username.bold()
            );
            println!(
                "  {:<12} {}",
                "Email:".bright_black(),
                user.email
                    .unwrap_or_else(|| "N/A".bright_black().to_string())
            );
            println!(
                "  {:<12} {}",
                "Role:".bright_black(),
                user.role_details
                    .as_ref()
                    .map(|role| role.name.clone())
                    .or(user.role)
                    .unwrap_or_else(|| "N/A".bright_black().to_string())
            );
            println!(
                "  {:<12} {}",
                "User ID:".bright_black(),
                user.id.bright_black()
            );
            println!();
            println!(
                "  {:<12} {}",
                "Host:".bright_black(),
                config.host.bright_black()
            );
            if let Some(profile) = &config.selected_profile {
                println!(
                    "  {:<12} {}",
                    "Profile:".bright_black(),
                    profile.bright_black()
                );
            }
            println!(
                "  {:<12} {}",
                "Auth:".bright_black(),
                match config.auth_kind() {
                    AuthKind::Jwt => "jwt".bright_black(),
                    AuthKind::ApiKey => "api_key".bright_black(),
                }
            );
            Ok(())
        }
        Err(e) => {
            spinner.finish_and_clear();
            print_error("Failed to fetch user info");
            let secret = config.token.as_deref().unwrap_or("");
            Err(redact_secret(e, &[secret]))
        }
    }
}

pub async fn list_sessions(context: &CommandContext) -> Result<()> {
    crate::commands::sessions::list(context).await
}

pub async fn revoke_session(context: &CommandContext, id: &str) -> Result<()> {
    crate::commands::sessions::revoke(context, id).await
}

pub async fn revoke_all_sessions(context: &CommandContext) -> Result<()> {
    crate::commands::sessions::revoke_all(context).await
}

#[cfg(test)]
#[path = "auth.tests.rs"]
mod tests;
