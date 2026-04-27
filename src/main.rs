mod api;
mod commands;
mod config;
mod error;
mod types;
mod utils;

use clap::{Parser, Subcommand};
use commands::*;

// Version is synced from shared/src/project.ts via sync-versions script
const VERSION: &str = "1.0.0";

#[derive(Parser)]
#[command(name = "aelion")]
#[command(about = "Aelion Cloud CLI - Command-line interface for Aelion Cloud management", long_about = None)]
#[command(version = VERSION)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Login to Aelion Cloud
    Login {
        /// API host URL
        #[arg(short = 'H', long)]
        host: Option<String>,
        /// Username
        #[arg(short, long)]
        username: Option<String>,
        /// Password
        #[arg(short, long)]
        password: Option<String>,
    },
    /// Logout from Aelion Cloud
    Logout,
    /// Display current user information
    Whoami,
    /// Manage servers
    #[command(subcommand)]
    Servers(ServersCommands),
    /// Manage nodes
    #[command(subcommand)]
    Nodes(NodesCommands),
    /// Display system status
    Status,
    /// Run health check
    Health,
    /// Display version information
    Version,
}

#[derive(Subcommand)]
enum ServersCommands {
    /// List all servers
    #[command(alias = "ls")]
    List,
    /// Get server details
    Get { id: String },
    /// Start a server
    Start { id: String },
    /// Stop a server
    Stop { id: String },
    /// Restart a server
    Restart { id: String },
    /// Delete a server
    #[command(alias = "rm")]
    Delete {
        id: String,
        /// Skip confirmation
        #[arg(short, long)]
        force: bool,
    },
}

#[derive(Subcommand)]
enum NodesCommands {
    /// List all nodes
    #[command(alias = "ls")]
    List,
    /// Get node details
    Get { id: String },
    /// Check node health
    Health { id: String },
}

#[tokio::main]
async fn main() {
    let cli = Cli::parse();

    let result = match cli.command {
        Commands::Login {
            host,
            username,
            password,
        } => auth::login(host, username, password).await,
        Commands::Logout => auth::logout().await,
        Commands::Whoami => auth::whoami().await,
        Commands::Servers(cmd) => match cmd {
            ServersCommands::List => servers::list().await,
            ServersCommands::Get { id } => servers::get(&id).await,
            ServersCommands::Start { id } => servers::start(&id).await,
            ServersCommands::Stop { id } => servers::stop(&id).await,
            ServersCommands::Restart { id } => servers::restart(&id).await,
            ServersCommands::Delete { id, force } => servers::delete(&id, force).await,
        },
        Commands::Nodes(cmd) => match cmd {
            NodesCommands::List => nodes::list().await,
            NodesCommands::Get { id } => nodes::get(&id).await,
            NodesCommands::Health { id } => nodes::health(&id).await,
        },
        Commands::Status => system::status().await,
        Commands::Health => system::health().await,
        Commands::Version => {
            system::version();
            Ok(())
        }
    };

    if let Err(e) = result {
        eprintln!("{}", e);
        std::process::exit(1);
    }
}
