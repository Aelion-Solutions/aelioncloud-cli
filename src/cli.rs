use crate::config::Config;
use crate::error::{CliError, Result};
use clap::{ArgAction, Args, Parser, Subcommand};
use std::path::{Path, PathBuf};

const HELP_ABOUT: &str = concat!(
    "Aelion Cloud CLI - Command-line interface for Aelion Cloud management\n",
    "Version: ",
    env!("CARGO_PKG_VERSION"),
    " | Release: ",
    env!("AELION_RELEASE_TYPE")
);

#[derive(Debug, Parser)]
#[command(name = "aecli")]
#[command(about = HELP_ABOUT, long_about = HELP_ABOUT)]
#[command(version = crate::VERSION)]
pub struct Cli {
    #[command(flatten)]
    pub global: GlobalArgs,

    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Debug, Clone, Args, Default)]
pub struct GlobalArgs {
    /// API host URL
    #[arg(global = true, short = 'H', long, value_name = "URL")]
    pub host: Option<String>,

    /// Alternate config file path
    #[arg(global = true, long, value_name = "PATH")]
    pub config: Option<PathBuf>,

    /// Enable verbose output (-vv for more detail)
    #[arg(global = true, short, long, action = ArgAction::Count)]
    pub verbose: u8,

    /// Suppress non-error output
    #[arg(global = true, short, long)]
    pub quiet: bool,

    /// Emit JSON output where supported
    #[arg(global = true, long)]
    pub json: bool,

    /// Disable colored output
    #[arg(global = true, long)]
    pub no_color: bool,

    /// Show what would happen without changing anything
    #[arg(global = true, long)]
    pub dry_run: bool,

    /// Skip interactive confirmations when possible
    #[arg(global = true, short = 'y', long)]
    pub yes: bool,
}

#[derive(Debug, Subcommand)]
pub enum Commands {
    /// Login to Aelion Cloud
    Login(LoginArgs),

    /// Logout from Aelion Cloud
    Logout,

    /// Display current user information
    Whoami,

    /// Manage current user sessions
    #[command(subcommand)]
    Sessions(SessionsCommands),

    /// Manage users
    #[command(subcommand)]
    Users(UsersCommands),

    /// Manage servers
    #[command(subcommand)]
    Servers(ServersCommands),

    /// Manage API keys
    #[command(subcommand)]
    ApiKeys(ApiKeyCommands),

    /// Manage nodes
    #[command(subcommand)]
    Nodes(NodesCommands),

    /// Attach to server consoles
    #[command(subcommand)]
    Console(ConsoleCommands),

    /// Inspect server or system logs
    #[command(subcommand)]
    Logs(LogsCommands),

    /// Run maintenance workflows
    #[command(subcommand)]
    Maintenance(MaintenanceCommands),

    /// Display system status
    Status,

    /// Run health check
    Health,

    /// Diagnose config, auth, and connectivity issues
    Doctor,

    /// Display version information
    Version,
}

#[derive(Debug, Clone, Args, Default)]
pub struct LoginArgs {
    /// Username
    #[arg(short, long)]
    pub username: Option<String>,

    /// Password
    #[arg(short, long)]
    pub password: Option<String>,

    /// API key for programmatic login
    #[arg(long, value_name = "KEY")]
    pub api_key: Option<String>,
}

#[derive(Debug, Subcommand)]
pub enum SessionsCommands {
    /// List active sessions for the current user
    #[command(alias = "ls")]
    List,

    /// Revoke a specific session
    Revoke { id: String },

    /// Revoke all sessions
    RevokeAll,
}

#[derive(Debug, Subcommand)]
pub enum UsersCommands {
    /// List users
    #[command(alias = "ls")]
    List,

    /// Get user details
    Get { id: String },
}

#[derive(Debug, Clone, Args)]
pub struct ServerCreateArgs {
    /// Display name for the new server
    #[arg(long)]
    pub name: String,

    /// Runtime image or software identifier
    #[arg(long)]
    pub image: String,

    /// Requested size or preset
    #[arg(long)]
    pub size: String,
}

#[derive(Debug, Subcommand)]
pub enum ServersCommands {
    /// Create a server
    Create(ServerCreateArgs),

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

        /// Skip confirmation for this command
        #[arg(short, long)]
        force: bool,
    },
}

#[derive(Debug, Subcommand)]
pub enum NodesCommands {
    /// List all nodes
    #[command(alias = "ls")]
    List,

    /// Get node details
    Get { id: String },

    /// Check node health
    Health { id: String },
}

#[derive(Debug, Clone, Args)]
pub struct ApiKeyCreateArgs {
    /// Friendly name for the API key
    #[arg(long)]
    pub name: String,

    /// Optional expiration in days
    #[arg(long)]
    pub expires_in_days: Option<u32>,

    /// Permission to grant to the API key. Repeat for multiple permissions.
    #[arg(long = "permission", value_name = "PERMISSION")]
    pub permissions: Vec<String>,
}

#[derive(Debug, Subcommand)]
pub enum ApiKeyCommands {
    /// List API keys for the current user
    #[command(alias = "ls")]
    List,

    /// Create a new API key
    Create(ApiKeyCreateArgs),

    /// Revoke an API key
    Revoke { id: String },
}

#[derive(Debug, Subcommand)]
pub enum ConsoleCommands {
    /// Attach to a server console
    Attach { id: String },
}

#[derive(Debug, Subcommand)]
pub enum LogsCommands {
    /// View logs for a server
    Server {
        id: String,

        /// Number of lines to request
        #[arg(long, default_value_t = 100)]
        lines: usize,

        /// Follow new log output when supported
        #[arg(long)]
        follow: bool,
    },

    /// View system logs
    System {
        /// Number of lines to request
        #[arg(long, default_value_t = 100)]
        lines: usize,

        /// Follow new log output when supported
        #[arg(long)]
        follow: bool,
    },
}

#[derive(Debug, Subcommand)]
pub enum MaintenanceCommands {
    /// Show queued or recent background jobs
    Jobs,

    /// Run maintenance cleanup tasks
    Cleanup,
}

#[derive(Debug, Clone)]
pub struct CommandContext {
    global: GlobalArgs,
}

impl CommandContext {
    pub fn new(global: GlobalArgs) -> Self {
        Self { global }
    }

    pub fn global(&self) -> &GlobalArgs {
        &self.global
    }

    pub fn config_path(&self) -> Option<&Path> {
        self.global.config.as_deref()
    }

    pub fn load_config(&self) -> Result<Config> {
        let mut config = Config::load_with_path(self.config_path())?;
        if let Some(host) = &self.global.host {
            config.set_host(host)?;
        }
        Ok(config)
    }

    pub fn save_config(&self, config: &Config) -> Result<()> {
        config.save_with_path(self.config_path())
    }

    pub fn require_auth(&self) -> Result<Config> {
        let config = self.load_config()?;
        if !config.is_authenticated() {
            return Err(CliError::Auth(
                "You must be logged in to use this command.\nRun 'aecli login' to authenticate."
                    .to_string(),
            ));
        }

        Ok(config)
    }

    pub fn spinner_enabled(&self) -> bool {
        !self.global.json
    }

    pub fn json_output(&self) -> bool {
        self.global.json
    }

    pub fn dry_run(&self) -> bool {
        self.global.dry_run
    }

    pub fn skip_confirmations(&self) -> bool {
        self.global.yes
    }
}

#[cfg(test)]
#[path = "cli.tests.rs"]
mod tests;
