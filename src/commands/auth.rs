use crate::api::ApiClient;
use crate::config::Config;
use crate::error::Result;
use crate::types::{LoginRequest, LoginResponse, User};
use crate::utils::{print_error, print_info, print_success};
use colored::Colorize;
use dialoguer::{Input, Password};
use indicatif::{ProgressBar, ProgressStyle};

pub async fn login(
    host: Option<String>,
    username: Option<String>,
    password: Option<String>,
) -> Result<()> {
    let mut config = Config::load()?;

    // Set host if provided
    if let Some(h) = host {
        config.host = h.clone();
        config.save()?;
        print_info(&format!("Host set to: {}", h));
    }

    // Get credentials
    let username = match username {
        Some(u) => u,
        None => Input::new()
            .with_prompt("Username")
            .interact_text()
            .unwrap(),
    };

    let password = match password {
        Some(p) => p,
        None => Password::new().with_prompt("Password").interact().unwrap(),
    };

    // Show spinner
    let spinner = ProgressBar::new_spinner();
    spinner.set_style(
        ProgressStyle::default_spinner()
            .template("{spinner:.cyan} {msg}")
            .unwrap(),
    );
    spinner.set_message("Authenticating...");
    spinner.enable_steady_tick(std::time::Duration::from_millis(100));

    // Login
    let client = ApiClient::new(config.clone());
    let request = LoginRequest { username, password };

    match client
        .post::<LoginResponse, _>("/api/auth/login", &request)
        .await
    {
        Ok(response) => {
            config.token = Some(response.token);
            config.refresh_token = response.refresh_token;
            if let Some(user) = response.user {
                config.user_id = Some(user.id);
                config.username = Some(user.username.clone());
            }
            config.save()?;

            spinner.finish_and_clear();
            print_success("Login successful!");
            print_info(&format!(
                "Logged in as {}",
                config.username.as_deref().unwrap_or("unknown").bold()
            ));
            print_info(&format!("Host: {}", config.host.bright_black()));
            Ok(())
        }
        Err(e) => {
            spinner.finish_and_clear();
            print_error("Login failed");
            Err(e)
        }
    }
}

pub async fn logout() -> Result<()> {
    let mut config = Config::load()?;

    if !config.is_authenticated() {
        print_info("You are not logged in");
        return Ok(());
    }

    let spinner = ProgressBar::new_spinner();
    spinner.set_style(
        ProgressStyle::default_spinner()
            .template("{spinner:.cyan} {msg}")
            .unwrap(),
    );
    spinner.set_message("Logging out...");
    spinner.enable_steady_tick(std::time::Duration::from_millis(100));

    // Try to call logout endpoint
    let client = ApiClient::new(config.clone());
    let _ = client
        .post::<serde_json::Value, _>("/api/auth/logout", &())
        .await;

    config.clear()?;
    spinner.finish_and_clear();
    print_success("Logged out successfully");
    Ok(())
}

pub async fn whoami() -> Result<()> {
    let config = Config::load()?;

    if !config.is_authenticated() {
        print_info("You are not logged in");
        print_info("Run 'aelion login' to authenticate");
        return Ok(());
    }

    let spinner = ProgressBar::new_spinner();
    spinner.set_style(
        ProgressStyle::default_spinner()
            .template("{spinner:.cyan} {msg}")
            .unwrap(),
    );
    spinner.set_message("Fetching user info...");
    spinner.enable_steady_tick(std::time::Duration::from_millis(100));

    let client = ApiClient::new(config.clone());
    match client.get::<User>("/api/auth/me").await {
        Ok(user) => {
            spinner.finish_and_clear();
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
                user.role
                    .map(|r| r.name)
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
            Ok(())
        }
        Err(e) => {
            spinner.finish_and_clear();
            print_error("Failed to fetch user info");
            Err(e)
        }
    }
}
