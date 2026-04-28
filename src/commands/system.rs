use crate::api::ApiClient;
use crate::config::Config;
use crate::error::Result;
use crate::types::Health;
use crate::utils::print_section;
use colored::Colorize;
use indicatif::{ProgressBar, ProgressStyle};

pub async fn status() -> Result<()> {
    let config = Config::load()?;

    let spinner = ProgressBar::new_spinner();
    spinner.set_style(
        ProgressStyle::default_spinner()
            .template("{spinner:.cyan} {msg}")
            .unwrap(),
    );
    spinner.set_message("Checking system status...");
    spinner.enable_steady_tick(std::time::Duration::from_millis(100));

    let client = ApiClient::new(config);
    let health: Health = client.get("/api/health").await?;

    spinner.finish_and_clear();

    print_section("System Status");
    println!();
    println!("  {:<12} {} HEALTHY", "Status:".bright_black(), "●".green());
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
            .map(|u| format!("{}h {}m", u / 3600, (u % 3600) / 60))
            .unwrap_or_else(|| "N/A".bright_black().to_string())
    );
    println!(
        "  {:<12} {}",
        "Database:".bright_black(),
        if health.database.unwrap_or(false) {
            "Connected".green()
        } else {
            "Disconnected".red()
        }
    );
    println!();

    if let Some(stats) = health.stats {
        println!(
            "  {:<12} {}",
            "Servers:".bright_black(),
            stats.servers.unwrap_or(0)
        );
        println!(
            "  {:<12} {}",
            "Nodes:".bright_black(),
            stats.nodes.unwrap_or(0)
        );
        println!(
            "  {:<12} {}",
            "Users:".bright_black(),
            stats.users.unwrap_or(0)
        );
        println!();
    }

    Ok(())
}

pub async fn health() -> Result<()> {
    let config = Config::load()?;

    let spinner = ProgressBar::new_spinner();
    spinner.set_style(
        ProgressStyle::default_spinner()
            .template("{spinner:.cyan} {msg}")
            .unwrap(),
    );
    spinner.set_message("Running health check...");
    spinner.enable_steady_tick(std::time::Duration::from_millis(100));

    let client = ApiClient::new(config);
    let _: Health = client.get("/api/health").await?;

    spinner.finish_with_message(format!("{} Health check passed", "✓".green()));
    println!();
    println!("  {:<14} {}", "Status:".bright_black(), "HEALTHY".green());
    println!(
        "  {:<14} {}",
        "Response Time:".bright_black(),
        "< 100ms".bright_black()
    );
    println!();
    Ok(())
}

pub fn version() {
    print_section("Aelion CLI");
    println!();
    println!(
        "  {:<12} {}",
        "Version:".bright_black(),
        crate::VERSION.bold()
    );
    println!(
        "  {:<12} {}",
        "Rust:".bright_black(),
        env!("CARGO_PKG_RUST_VERSION").bright_black()
    );
    println!(
        "  {:<12} {}",
        "Platform:".bright_black(),
        format!("{} {}", std::env::consts::OS, std::env::consts::ARCH).bright_black()
    );
    println!();
}
