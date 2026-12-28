use crate::config::Config;
use crate::error::{CliError, Result};
use clap::{ArgAction, Args, Parser, Subcommand};
use std::fmt;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};

const HELP_ABOUT: &str = concat!(
    "Aelion Cloud CLI - Command-line interface for Aelion Cloud management\n",
    "Version: ",
    env!("AELION_BUILD_VERSION"),
    " | Release: ",
    env!("AELION_RELEASE_TYPE")
);

const HELP_EXAMPLES: &str = "\
Examples:
  aecli context add prod https://panel.example.com --use
  aecli login --username admin
  aecli servers list --status online
  aecli server start <server-id>
  aecli doctor
  aecli completions powershell";

#[derive(Debug, Parser)]
#[command(name = "aecli")]
#[command(about = HELP_ABOUT, long_about = HELP_ABOUT, after_help = HELP_EXAMPLES)]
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

    /// Named remote context profile
    #[arg(global = true, long, alias = "context", value_name = "NAME")]
    pub profile: Option<String>,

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

    /// Allow plaintext http:// connections to non-loopback hosts (insecure)
    #[arg(global = true, long)]
    pub allow_insecure_http: bool,
}

#[derive(Debug, Subcommand)]
pub enum Commands {
    /// Manage multi-profile remote panel contexts
    #[command(subcommand, alias = "ctx")]
    Context(ContextCommands),

    /// Login to Aelion Cloud
    Login(LoginArgs),

    /// Logout from Aelion Cloud
    Logout,

    /// Display current user information
    Whoami,

    /// Manage current user sessions
    #[command(subcommand, alias = "session")]
    Sessions(SessionsCommands),

    /// Manage users
    #[command(subcommand, alias = "user")]
    Users(UsersCommands),

    /// Manage servers
    #[command(subcommand, alias = "server")]
    Servers(ServersCommands),

    /// Manage server templates
    #[command(subcommand, alias = "template")]
    Templates(TemplatesCommands),

    /// Manage auto-scaling server groups
    #[command(subcommand, alias = "group")]
    Groups(GroupsCommands),

    /// Manage remote server or template files
    #[command(subcommand, alias = "file")]
    Files(FilesCommands),

    /// Manage built-in and custom plugins
    #[command(subcommand, alias = "plugin")]
    Plugins(PluginsCommands),

    /// Manage Aero players and bridge tokens
    #[command(subcommand)]
    Aero(AeroCommands),

    /// Inspect and manage live online players across the network
    #[command(subcommand, alias = "player")]
    Players(PlayersCommands),

    /// Manage API keys
    #[command(subcommand, alias = "api-key")]
    ApiKeys(ApiKeyCommands),

    /// Manage nodes
    #[command(subcommand, alias = "node")]
    Nodes(NodesCommands),

    /// Manage platform settings
    #[command(subcommand, alias = "setting")]
    Settings(SettingsCommands),

    /// Check or complete initial panel setup
    #[command(subcommand)]
    Setup(SetupCommands),

    /// Inspect audit logs
    #[command(subcommand)]
    Audit(AuditCommands),

    /// Manage server snapshots and panel backups
    #[command(subcommand, alias = "backup")]
    Backups(BackupsCommands),

    /// Attach to live server consoles
    #[command(subcommand)]
    Console(ConsoleCommands),

    /// Inspect server or system logs
    #[command(subcommand, alias = "log")]
    Logs(LogsCommands),

    /// Run maintenance workflows
    #[command(subcommand)]
    Maintenance(MaintenanceCommands),

    /// Live interactive fleet monitor dashboard (Nodes & Servers)
    Top(TopArgs),

    /// Pack, upload, sync, and roll out a local template directory to a server group
    Deploy(DeployArgs),

    /// Manage alerting and notification webhook channels
    #[command(subcommand, alias = "alert")]
    Alerts(AlertsCommands),

    /// Manage scheduled cron tasks
    #[command(subcommand, alias = "schedule")]
    Schedules(SchedulesCommands),

    /// Display system status
    Status,

    /// Run health check
    Health,

    /// Diagnose config, auth, and connectivity issues
    Doctor,

    /// Run built-in stdio MCP (Model Context Protocol) server or generate client config
    Mcp(McpArgs),

    /// Update aecli to the latest (or specified) signed GitHub release
    Update(UpdateArgs),

    /// Generate shell completion scripts (bash, zsh, fish, powershell)
    Completions(CompletionsArgs),

    /// Display version information
    Version,
}

#[derive(Debug, Clone, Args)]
pub struct CompletionsArgs {
    /// Target shell for completion generation
    #[arg(value_enum)]
    pub shell: clap_complete::Shell,
}

#[derive(Debug, Clone, Args, Default)]
pub struct UpdateArgs {
    /// Check for available updates without installing
    #[arg(long)]
    pub check: bool,

    /// Check CLI, Panel, and all connected Daemon node versions in one matrix
    #[arg(long, conflicts_with_all = ["check", "node", "all_nodes", "panel"])]
    pub check_all: bool,

    /// Trigger remote daemon update on a specific node ID
    #[arg(long, value_name = "NODE_ID", conflicts_with_all = ["check", "check_all", "all_nodes", "panel"])]
    pub node: Option<String>,

    /// Trigger remote daemon updates across all connected nodes (requires --rolling)
    #[arg(long, conflicts_with_all = ["check", "check_all", "node", "panel"])]
    pub all_nodes: bool,

    /// Upgrade nodes one at a time, waiting for reconnect before advancing (used with --all-nodes)
    #[arg(long)]
    pub rolling: bool,

    /// Trigger remote Panel self-upgrade
    #[arg(long, conflicts_with_all = ["check", "check_all", "node", "all_nodes"])]
    pub panel: bool,

    /// Drain node(s) before triggering remote daemon update (used with --node or --all-nodes)
    #[arg(long)]
    pub drain: bool,

    /// Release channel for remote Panel/Daemon updates (stable, rc, or nightly)
    #[arg(long, value_name = "CHANNEL")]
    pub channel: Option<String>,

    /// Install a specific release tag (e.g. v0.1.59 or 0.1.59)
    #[arg(long, value_name = "TAG")]
    pub version: Option<String>,

    /// Allow updating when SHA256SUMS.txt.sig is missing or pubkey is unconfigured (invalid signatures always fail; SHA256 is still enforced)
    #[arg(long)]
    pub allow_unsigned: bool,
}

#[derive(Debug, Clone, Args, Default)]
pub struct TopArgs {
    /// Filter nodes and servers by node ID
    #[arg(long, value_name = "NODE_ID")]
    pub node: Option<String>,

    /// Filter servers by group ID
    #[arg(long, value_name = "GROUP_ID")]
    pub group: Option<String>,

    /// Refresh tick interval in milliseconds (default: 1000)
    #[arg(long, default_value_t = 1000, value_name = "MS")]
    pub interval: u64,

    /// Print a single one-shot snapshot and exit (automatic in non-TTY / --json mode)
    #[arg(long)]
    pub once: bool,
}

#[derive(Debug, Clone, Args)]
pub struct DeployArgs {
    /// Target server group ID
    pub group_id: String,

    /// Local directory containing template files to deploy
    #[arg(long, value_name = "PATH")]
    pub dir: PathBuf,

    /// Rollout mode (gradual or full)
    #[arg(long, default_value = "gradual")]
    pub mode: String,

    /// Watch rollout progress until completion
    #[arg(long)]
    pub watch: bool,

    /// Clear existing template files before extracting uploaded archive
    #[arg(long)]
    pub clear: bool,
}

#[derive(Clone, Args)]
pub struct AlertCreateArgs {
    /// Channel display name
    #[arg(long)]
    pub name: String,

    /// Channel type (discord, slack, or webhook)
    #[arg(long = "type", value_name = "TYPE")]
    pub channel_type: String,

    /// Webhook target URL (HTTPS)
    #[arg(long)]
    pub url: String,

    /// Optional HMAC signing secret for generic webhooks
    #[arg(long)]
    pub secret: Option<String>,

    /// Subscribed event types (repeatable or comma-separated)
    #[arg(long = "event", value_name = "EVENT", value_delimiter = ',')]
    pub events: Vec<String>,

    /// Minimum severity filter (info, warning, critical)
    #[arg(long)]
    pub min_severity: Option<String>,

    /// Deduplication cooldown in seconds
    #[arg(long)]
    pub cooldown: Option<i64>,

    /// Create channel in disabled state
    #[arg(long)]
    pub disabled: bool,
}

impl fmt::Debug for AlertCreateArgs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AlertCreateArgs")
            .field("name", &self.name)
            .field("channel_type", &self.channel_type)
            .field("url", &"[REDACTED]")
            .field("secret", &self.secret.as_ref().map(|_| "[REDACTED]"))
            .field("events", &self.events)
            .field("min_severity", &self.min_severity)
            .field("cooldown", &self.cooldown)
            .field("disabled", &self.disabled)
            .finish()
    }
}

#[derive(Debug, Subcommand)]
pub enum AlertsCommands {
    /// List configured alert notification channels
    #[command(alias = "ls")]
    List,

    /// Create a notification channel (discord, slack, or webhook)
    Create(AlertCreateArgs),

    /// Delete a notification channel
    #[command(alias = "rm")]
    Delete {
        /// Notification channel ID
        id: String,

        /// Skip confirmation for this command
        #[arg(short, long)]
        force: bool,
    },

    /// Send a test notification through a channel
    Test {
        /// Notification channel ID
        id: String,
    },

    /// List recent alert delivery attempts
    Deliveries {
        /// Maximum number of deliveries to return (default: 50)
        #[arg(long, default_value_t = 50)]
        limit: usize,
    },
}

#[derive(Debug, Clone, Args)]
pub struct ScheduleCreateArgs {
    /// Task display name
    #[arg(long)]
    pub name: String,

    /// 5-field cron expression (e.g. "0 4 * * *")
    #[arg(long)]
    pub cron: String,

    /// IANA timezone name (default: UTC)
    #[arg(long, default_value = "UTC")]
    pub timezone: String,

    /// Target scope type (server, group, tag, or fleet)
    #[arg(long)]
    pub target_type: String,

    /// Target resource ID or tag (omitted for fleet target)
    #[arg(long)]
    pub target_id: Option<String>,

    /// Scheduled action (graceful_restart, console_command, snapshot, template_rollout, plugin_update_check)
    #[arg(long)]
    pub action: String,

    /// Optional JSON object payload for the action
    #[arg(long)]
    pub payload: Option<String>,

    /// Create schedule in disabled state
    #[arg(long)]
    pub disabled: bool,
}

#[derive(Debug, Subcommand)]
pub enum SchedulesCommands {
    /// List configured scheduled tasks
    #[command(alias = "ls")]
    List,

    /// Create a scheduled cron task
    Create(ScheduleCreateArgs),

    /// Delete a scheduled task
    #[command(alias = "rm")]
    Delete {
        /// Scheduled task ID
        id: String,

        /// Skip confirmation for this command
        #[arg(short, long)]
        force: bool,
    },

    /// Trigger an immediate manual run of a scheduled task
    Run {
        /// Scheduled task ID
        id: String,
    },

    /// List execution history for a scheduled task
    Runs {
        /// Scheduled task ID
        id: String,

        /// Maximum number of runs to return (default: 25)
        #[arg(long, default_value_t = 25)]
        limit: usize,
    },
}

#[derive(Debug, Clone, Args, Default)]
pub struct McpServeArgs {
    /// Enable mutating MCP tools (server power, console commands, group scaling, backups, drains, rollouts)
    #[arg(long, conflicts_with = "read_only")]
    pub allow_mutations: bool,

    /// Explicitly run in read-only mode (default)
    #[arg(long)]
    pub read_only: bool,

    /// Transparently proxy stdio JSON-RPC 2.0 directly to the remote Panel /mcp Streamable HTTP endpoint
    #[arg(long)]
    pub proxy_remote: bool,

    /// Maximum log lines returned by get_server_logs (default: 200, max: 1000)
    #[arg(long, value_name = "N")]
    pub max_log_lines: Option<usize>,

    /// Maximum file size in bytes returned by read_server_file (default: 262144, max: 1048576)
    #[arg(long, value_name = "N")]
    pub max_file_bytes: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum, Default)]
pub enum McpConfigClient {
    #[default]
    Generic,
    Claude,
    Cursor,
}

#[derive(Debug, Clone, Args, Default)]
pub struct McpConfigArgs {
    /// Target MCP client format
    #[arg(long, value_enum, default_value_t = McpConfigClient::Generic)]
    pub client: McpConfigClient,

    /// Include --allow-mutations in generated MCP server arguments
    #[arg(long)]
    pub allow_mutations: bool,

    /// Include --proxy-remote in generated MCP server arguments
    #[arg(long)]
    pub proxy_remote: bool,
}

#[derive(Debug, Clone, Args, Default)]
pub struct McpArgs {
    #[command(flatten)]
    pub serve: McpServeArgs,

    #[command(subcommand)]
    pub command: Option<McpCommands>,
}

#[derive(Debug, Clone, Subcommand)]
pub enum McpCommands {
    /// Run the MCP stdio JSON-RPC 2.0 server (default action)
    Serve(McpServeArgs),

    /// Print a copy-pasteable mcpServers JSON configuration snippet
    #[command(alias = "print-config")]
    Config(McpConfigArgs),
}

impl Commands {
    pub fn is_mcp_serve(&self) -> bool {
        matches!(
            self,
            Commands::Mcp(McpArgs {
                command: None | Some(McpCommands::Serve(_)),
                ..
            })
        )
    }
}

#[derive(Debug, Subcommand)]
pub enum ContextCommands {
    /// List configured remote panel profiles
    #[command(alias = "ls")]
    List,

    /// Add or update a remote panel profile
    Add {
        /// Profile name (e.g. staging, prod, local)
        name: String,

        /// Panel host URL (falls back to --host if omitted)
        host: Option<String>,

        /// Immediately set this profile as active
        #[arg(long = "use")]
        activate: bool,
    },

    /// Set the active remote panel profile
    Use {
        /// Profile name
        name: String,
    },

    /// Remove a remote panel profile and clear its stored credentials
    #[command(alias = "rm")]
    Remove {
        /// Profile name
        name: String,

        /// Skip confirmation for this command
        #[arg(short, long)]
        force: bool,
    },

    /// Show details of the active or named context
    Show {
        /// Optional profile name (defaults to active/--profile)
        name: Option<String>,
    },
}

#[derive(Clone, Args, Default)]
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

impl fmt::Debug for LoginArgs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LoginArgs")
            .field("username", &self.username)
            .field("password", &self.password.as_ref().map(|_| "[REDACTED]"))
            .field("api_key", &self.api_key.as_ref().map(|_| "[REDACTED]"))
            .finish()
    }
}

#[derive(Debug, Subcommand)]
pub enum SessionsCommands {
    /// List active sessions for the current user
    #[command(alias = "ls")]
    List,

    /// Revoke a specific session
    Revoke {
        id: String,

        /// Skip confirmation for this command
        #[arg(short, long)]
        force: bool,
    },

    /// Revoke all sessions
    RevokeAll {
        /// Skip confirmation for this command
        #[arg(short, long)]
        force: bool,
    },
}

#[derive(Debug, Clone, Args, Default)]
pub struct PaginationArgs {
    /// Maximum number of items to return (1-500)
    #[arg(long)]
    pub limit: Option<usize>,

    /// Number of items to skip for pagination
    #[arg(long)]
    pub offset: Option<usize>,
}

#[derive(Debug, Subcommand)]
pub enum UsersCommands {
    /// List users
    #[command(alias = "ls")]
    List(PaginationArgs),

    /// Get user details
    Get { id: String },
}

#[derive(Debug, Clone, Args)]
pub struct ServerCreateArgs {
    /// Display name for the new server
    #[arg(long)]
    pub name: String,

    /// Target node ID (auto-selected if omitted)
    #[arg(long)]
    pub node: Option<String>,

    /// Server software (paper, velocity, purpur, vanilla, fabric, forge, bungeecord, custom)
    #[arg(long)]
    pub software: Option<String>,

    /// Software or Minecraft version
    #[arg(long)]
    pub version: Option<String>,

    /// Server port (auto-allocated if omitted)
    #[arg(long)]
    pub port: Option<i32>,

    /// Memory allocation in MB (512-16384)
    #[arg(long)]
    pub memory: Option<i32>,

    /// Disk allocation in MB
    #[arg(long)]
    pub disk: Option<i64>,

    /// CPU core allocation
    #[arg(long)]
    pub cores: Option<f64>,

    /// Maximum player slots
    #[arg(long)]
    pub max_players: Option<i32>,

    /// Seed template ID
    #[arg(long)]
    pub template: Option<String>,

    /// Enable backend proxy mode
    #[arg(long)]
    pub proxy_mode: bool,

    /// Path to Java executable
    #[arg(long)]
    pub java_path: Option<String>,

    /// JVM argument (repeatable)
    #[arg(long = "jvm-arg", value_name = "ARG", allow_hyphen_values = true)]
    pub jvm_args: Vec<String>,

    /// Server argument (repeatable)
    #[arg(long = "server-arg", value_name = "ARG", allow_hyphen_values = true)]
    pub server_args: Vec<String>,

    /// Start immediately after provisioning
    #[arg(long)]
    pub auto_start: bool,

    /// Start automatically when daemon boots
    #[arg(long)]
    pub auto_start_on_boot: bool,

    /// Automatically restart on crash
    #[arg(long)]
    pub restart_on_crash: bool,
}

#[derive(Debug, Clone, Args, Default)]
pub struct ServerListArgs {
    /// Filter by node ID
    #[arg(long)]
    pub node: Option<String>,

    /// Filter by group ID
    #[arg(long)]
    pub group: Option<String>,

    /// Filter by server type
    #[arg(long = "type")]
    pub server_type: Option<String>,

    /// Filter by status
    #[arg(long)]
    pub status: Option<String>,

    #[command(flatten)]
    pub pagination: PaginationArgs,
}

#[derive(Debug, Subcommand)]
pub enum ProxyChildrenCommands {
    /// List backends attached to a proxy server
    #[command(alias = "ls")]
    List {
        /// Proxy server ID
        proxy_id: String,
    },

    /// Attach a backend server to a proxy server
    Attach {
        /// Proxy server ID
        proxy_id: String,

        /// Backend child server ID
        child_id: String,

        /// Relation role (backend, lobby, try)
        #[arg(long)]
        role: Option<String>,

        /// Custom server name in proxy configuration
        #[arg(long)]
        config_name: Option<String>,
    },

    /// Detach a backend server from a proxy server
    Detach {
        /// Proxy server ID
        proxy_id: String,

        /// Backend child server ID
        child_id: String,

        /// Skip confirmation for this command
        #[arg(short, long)]
        force: bool,
    },

    /// Force resync proxy backend configuration
    Resync {
        /// Proxy server ID
        proxy_id: String,
    },
}

#[derive(Debug, Clone, Args, Default)]
pub struct ServerPowerDrainArgs {
    /// Server ID
    pub id: String,

    /// Perform a player-aware graceful drain before stopping/restarting
    #[arg(long)]
    pub drain: bool,

    /// Countdown duration in seconds for graceful drain (default: 30)
    #[arg(long, default_value_t = 30)]
    pub countdown: u32,

    /// Optional target server group ID to evacuate players to during drain
    #[arg(long, value_name = "GROUP_ID")]
    pub transfer_group: Option<String>,

    /// Optional broadcast/disconnect message for players during drain
    #[arg(long)]
    pub message: Option<String>,
}

#[derive(Debug, Clone, Args)]
pub struct ServerBroadcastArgs {
    /// Target server ID
    pub id: String,

    /// Broadcast message text (supports MiniMessage and legacy formatting)
    #[arg(allow_hyphen_values = true)]
    pub message: String,

    /// Broadcast display type (chat, title, or actionbar)
    #[arg(long = "type", default_value = "chat", value_name = "TYPE")]
    pub broadcast_type: String,

    /// Optional subtitle text (valid with --type title)
    #[arg(long, allow_hyphen_values = true)]
    pub subtitle: Option<String>,
}

#[derive(Clone, Args, Default)]
pub struct ServerUpdateArgs {
    /// Server ID
    pub id: String,

    /// Updated display name for the server
    #[arg(long)]
    pub name: Option<String>,

    /// Memory allocation in MB (>= 512)
    #[arg(long, value_name = "MB")]
    pub memory: Option<i32>,

    /// CPU core allocation (> 0, supports fractional values like 2.5)
    #[arg(long, value_name = "N")]
    pub cores: Option<f64>,

    /// Disk allocation in MB (> 0)
    #[arg(long, value_name = "MB")]
    pub disk: Option<i64>,

    /// Maximum player slots (>= 1)
    #[arg(long, value_name = "N")]
    pub max_players: Option<i32>,

    /// Enable or disable backend proxy mode (true or false)
    #[arg(long)]
    pub proxy_mode: Option<bool>,

    /// Enable or disable auto-start (true or false)
    #[arg(long)]
    pub auto_start: Option<bool>,

    /// Enable or disable starting automatically when the daemon boots (true or false)
    #[arg(long)]
    pub auto_start_on_boot: Option<bool>,

    /// Enable or disable automatic restart on crash (true or false)
    #[arg(long)]
    pub restart_on_crash: Option<bool>,

    /// Maximum crash restarts (>= 0)
    #[arg(long, value_name = "N")]
    pub max_restarts: Option<i32>,

    /// Replace JVM arguments (repeatable)
    #[arg(long = "jvm-arg", value_name = "ARG", allow_hyphen_values = true)]
    pub jvm_args: Vec<String>,

    /// Replace server arguments (repeatable)
    #[arg(long = "server-arg", value_name = "ARG", allow_hyphen_values = true)]
    pub server_args: Vec<String>,

    /// Set server process environment variables (repeatable, KEY=VALUE; replaces server environment)
    #[arg(long = "env", value_name = "KEY=VALUE", allow_hyphen_values = true)]
    pub env: Vec<String>,

    /// Restart the server immediately after applying updates
    #[arg(long)]
    pub restart: bool,

    /// Perform a player-aware graceful drain before restarting (requires --restart)
    #[arg(long)]
    pub drain: bool,

    /// Countdown duration in seconds for graceful drain (used with --restart --drain, default: 30)
    #[arg(long, default_value_t = 30)]
    pub countdown: u32,

    /// Optional target server group ID to evacuate players to during drain (requires --restart --drain)
    #[arg(long, value_name = "GROUP_ID")]
    pub transfer_group: Option<String>,

    /// Optional broadcast/disconnect message for players during drain (requires --restart --drain)
    #[arg(long)]
    pub message: Option<String>,
}

impl fmt::Debug for ServerUpdateArgs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let redacted_env: Vec<String> = self
            .env
            .iter()
            .map(|entry| match entry.split_once('=') {
                Some((key, _)) => format!("{}=[REDACTED]", key),
                None => "[REDACTED]".to_string(),
            })
            .collect();
        f.debug_struct("ServerUpdateArgs")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("memory", &self.memory)
            .field("cores", &self.cores)
            .field("disk", &self.disk)
            .field("max_players", &self.max_players)
            .field("proxy_mode", &self.proxy_mode)
            .field("auto_start", &self.auto_start)
            .field("auto_start_on_boot", &self.auto_start_on_boot)
            .field("restart_on_crash", &self.restart_on_crash)
            .field("max_restarts", &self.max_restarts)
            .field("jvm_args", &self.jvm_args)
            .field("server_args", &self.server_args)
            .field("env", &redacted_env)
            .field("restart", &self.restart)
            .field("drain", &self.drain)
            .field("countdown", &self.countdown)
            .field("transfer_group", &self.transfer_group)
            .field("message", &self.message)
            .finish()
    }
}

#[derive(Debug, Subcommand)]
pub enum ServersCommands {
    /// Create a server
    Create(ServerCreateArgs),

    /// Update a server's resources or configuration
    Update(Box<ServerUpdateArgs>),

    /// List all servers
    #[command(alias = "ls")]
    List(ServerListArgs),

    /// Get server details
    Get { id: String },

    /// Start a server
    Start { id: String },

    /// Stop a server (supports player-aware --drain)
    Stop(ServerPowerDrainArgs),

    /// Restart a server (supports player-aware --drain)
    Restart(ServerPowerDrainArgs),

    /// Force-kill a server process
    Kill { id: String },

    /// Send a console command to a running server
    Command {
        /// Server ID
        id: String,

        /// Console command tokens
        #[arg(required = true, num_args = 1.., trailing_var_arg = true, allow_hyphen_values = true)]
        command: Vec<String>,
    },

    /// Release a group-managed server back to standalone ownership
    Release {
        /// Server ID
        id: String,
    },

    /// Broadcast a chat, title, or actionbar message to online players on a server
    Broadcast(ServerBroadcastArgs),

    /// Manage proxy-to-backend server topology
    #[command(subcommand)]
    ProxyChildren(ProxyChildrenCommands),

    /// Delete a server
    #[command(alias = "rm")]
    Delete {
        id: String,

        /// Skip confirmation for this command
        #[arg(short, long)]
        force: bool,
    },
}

#[derive(Debug, Clone, Args)]
pub struct TemplateCreateArgs {
    /// Template display name
    #[arg(long)]
    pub name: String,

    /// Optional template description
    #[arg(long)]
    pub description: Option<String>,

    /// Server software (paper, velocity, purpur, vanilla, fabric, forge, bungeecord, custom)
    #[arg(long)]
    pub software: Option<String>,

    /// Minecraft or software version
    #[arg(long, alias = "version")]
    pub mc_version: Option<String>,

    /// Template category (lobby, game, survival, creative, proxy, custom)
    #[arg(long)]
    pub category: Option<String>,

    /// Template type (java, proxy, lobby)
    #[arg(long = "type")]
    pub template_type: Option<String>,

    /// Default memory allocation in MB (>= 512)
    #[arg(long, default_value_t = 2048)]
    pub memory: i32,

    /// Default max players
    #[arg(long)]
    pub max_players: Option<i32>,

    /// Default Java executable path
    #[arg(long)]
    pub java_path: Option<String>,

    /// Default JVM argument (repeatable)
    #[arg(long = "jvm-arg", value_name = "ARG", allow_hyphen_values = true)]
    pub jvm_args: Vec<String>,

    /// Default server argument (repeatable)
    #[arg(long = "server-arg", value_name = "ARG", allow_hyphen_values = true)]
    pub server_args: Vec<String>,

    /// Restrict template to specific node IDs (repeatable)
    #[arg(long = "allowed-node", value_name = "NODE_ID")]
    pub allowed_nodes: Vec<String>,
}

#[derive(Debug, Clone, Args)]
pub struct TemplateUpdateArgs {
    /// Template ID
    pub id: String,

    /// New template display name
    #[arg(long)]
    pub name: Option<String>,

    /// New template description
    #[arg(long)]
    pub description: Option<String>,

    /// Server software (paper, spigot, velocity, bungeecord, forge, fabric, vanilla, custom)
    #[arg(long)]
    pub software: Option<String>,

    /// Minecraft or software version
    #[arg(long, alias = "version")]
    pub mc_version: Option<String>,

    /// Template category (lobby, game, survival, creative, proxy, custom)
    #[arg(long)]
    pub category: Option<String>,

    /// Template type (java, proxy, lobby)
    #[arg(long = "type")]
    pub template_type: Option<String>,

    /// Restrict template to specific node IDs (repeatable; replaces existing list)
    #[arg(long = "allowed-node", value_name = "NODE_ID")]
    pub allowed_nodes: Vec<String>,

    /// Clear node restrictions so all eligible nodes can run this template
    #[arg(long, conflicts_with = "allowed_nodes")]
    pub clear_allowed_nodes: bool,
}

#[derive(Debug, Subcommand)]
pub enum TemplatesCommands {
    /// List all templates
    #[command(alias = "ls")]
    List(PaginationArgs),

    /// Get template details
    Get { id: String },

    /// Create a new template
    Create(Box<TemplateCreateArgs>),

    /// Update template metadata or allowed node restrictions
    Update(Box<TemplateUpdateArgs>),

    /// Delete a template
    #[command(alias = "rm")]
    Delete {
        id: String,

        /// Skip confirmation for this command
        #[arg(short, long)]
        force: bool,
    },

    /// Upload and extract a ZIP archive into a template
    UploadZip {
        /// Template ID
        id: String,

        /// Local ZIP archive path
        zip_path: PathBuf,

        /// Clear existing template files before extracting
        #[arg(long)]
        clear: bool,
    },

    /// Set or clear a template's entry point JAR
    Entrypoint {
        /// Template ID
        id: String,

        /// Relative path to server JAR inside template
        jar: Option<String>,

        /// Clear the configured entry point JAR
        #[arg(long)]
        clear: bool,
    },

    /// Sync template files to daemons
    Sync {
        /// Template ID
        id: String,

        /// Sync to all eligible nodes
        #[arg(long)]
        all: bool,

        /// Specific node ID to sync (repeatable)
        #[arg(long = "node", value_name = "NODE_ID")]
        nodes: Vec<String>,
    },

    /// Compare local directory against a template manifest, or inspect fleet revision drift
    Diff {
        /// Template ID
        id: String,

        /// Optional local directory to compare against the remote template manifest
        #[arg(long, value_name = "PATH")]
        dir: Option<PathBuf>,
    },

    /// Trigger a rollout across all stale groups using this template
    RolloutStale {
        /// Template ID
        id: String,

        /// Rollout mode (gradual or full)
        #[arg(long, default_value = "gradual")]
        mode: String,
    },
}

#[derive(Debug, Clone, Args)]
pub struct GroupCreateArgs {
    /// Group name
    #[arg(long)]
    pub name: String,

    /// Group server type (game, lobby, java, proxy)
    #[arg(long = "type", default_value = "game")]
    pub group_type: String,

    /// Template ID backing this group
    #[arg(long)]
    pub template: String,

    /// Optional group description
    #[arg(long)]
    pub description: Option<String>,

    /// Minimum running instances
    #[arg(long, default_value_t = 1)]
    pub min: i32,

    /// Maximum running instances
    #[arg(long, default_value_t = 3)]
    pub max: i32,

    /// Minimum non-empty instances to retain
    #[arg(long, default_value_t = 0)]
    pub min_non_empty: i32,

    /// Target players per server
    #[arg(long)]
    pub target_players: Option<i32>,

    /// Create group with autoscaling paused
    #[arg(long)]
    pub disabled: bool,

    /// Scale-up utilization threshold percentage
    #[arg(long, default_value_t = 75)]
    pub scale_up_threshold: i32,

    /// Scale-down utilization threshold percentage
    #[arg(long, default_value_t = 25)]
    pub scale_down_threshold: i32,

    /// Scaling cooldown period in seconds
    #[arg(long, default_value_t = 60)]
    pub cooldown: i32,

    /// Per-instance memory in MB
    #[arg(long, default_value_t = 2048)]
    pub memory: i32,

    /// Per-instance max players
    #[arg(long, default_value_t = 20)]
    pub max_players: i32,

    /// Parent proxy server ID to register instances with
    #[arg(long)]
    pub proxy_server: Option<String>,

    /// Role when registering instances under the parent proxy (lobby, backend, try)
    #[arg(long)]
    pub proxy_role: Option<String>,

    /// Player distribution strategy (balance, fill, random)
    #[arg(long, default_value = "balance")]
    pub player_distribution: String,

    /// Required node selector tag (repeatable)
    #[arg(long = "node-tag", value_name = "TAG")]
    pub node_tags: Vec<String>,

    /// Preferred node ID (repeatable)
    #[arg(long = "preferred-node", value_name = "NODE_ID")]
    pub preferred_nodes: Vec<String>,
}

#[derive(Debug, Clone, Args)]
pub struct GroupUpdateArgs {
    /// Group ID
    pub id: String,

    /// New group name
    #[arg(long)]
    pub name: Option<String>,

    /// New group description
    #[arg(long)]
    pub description: Option<String>,

    /// Group server type
    #[arg(long = "type")]
    pub group_type: Option<String>,

    /// Template ID
    #[arg(long)]
    pub template: Option<String>,

    /// Group status (active, paused)
    #[arg(long)]
    pub status: Option<String>,

    /// Player distribution strategy
    #[arg(long)]
    pub player_distribution: Option<String>,

    /// Minimum instances
    #[arg(long)]
    pub min: Option<i32>,

    /// Maximum instances
    #[arg(long)]
    pub max: Option<i32>,

    /// Minimum non-empty instances
    #[arg(long)]
    pub min_non_empty: Option<i32>,

    /// Enable or disable autoscaling
    #[arg(long)]
    pub enabled: Option<bool>,

    /// Per-instance memory in MB
    #[arg(long)]
    pub memory: Option<i32>,

    /// Per-instance max players
    #[arg(long)]
    pub max_players: Option<i32>,

    /// Parent proxy server ID
    #[arg(long)]
    pub proxy_server: Option<String>,

    /// Role when registering instances under the parent proxy (lobby, backend, try)
    #[arg(long)]
    pub proxy_role: Option<String>,

    /// Required node selector tag (repeatable; replaces existing tags, keeps preferred and excluded nodes)
    #[arg(long = "node-tag", value_name = "TAG")]
    pub node_tags: Vec<String>,

    /// Preferred node ID (repeatable; replaces existing preferred nodes, keeps tags and excluded nodes)
    #[arg(long = "preferred-node", value_name = "NODE_ID")]
    pub preferred_nodes: Vec<String>,

    /// Clear node selector tags and preferred node pinning (keeps excluded nodes)
    #[arg(long, conflicts_with_all = ["node_tags", "preferred_nodes"])]
    pub clear_node_selector: bool,
}

#[derive(Debug, Clone, Args)]
pub struct GroupScaleArgs {
    /// Group ID
    pub id: String,

    /// Minimum instances
    #[arg(long)]
    pub min: Option<i32>,

    /// Maximum instances
    #[arg(long)]
    pub max: Option<i32>,

    /// Minimum non-empty instances
    #[arg(long)]
    pub min_non_empty: Option<i32>,

    /// Enable or disable autoscaling
    #[arg(long)]
    pub enabled: Option<bool>,
}

#[derive(Debug, Clone, Args)]
pub struct GroupRolloutArgs {
    /// Group ID
    pub id: String,

    /// Rollout mode (full or gradual)
    #[arg(long, default_value = "full")]
    pub mode: String,
}

#[derive(Debug, Subcommand)]
pub enum GroupsCommands {
    /// List all server groups
    #[command(alias = "ls")]
    List(PaginationArgs),

    /// Get server group details
    Get { id: String },

    /// Create an auto-scaling server group
    Create(GroupCreateArgs),

    /// Update a server group
    Update(GroupUpdateArgs),

    /// Scale a server group's instance bounds
    Scale(GroupScaleArgs),

    /// Roll out a group's current template revision to its members
    Rollout(GroupRolloutArgs),

    /// Cancel an active or pending template rollout for a group
    RolloutCancel {
        /// Group ID
        id: String,
    },

    /// Begin draining capacity from a server group
    Drain {
        /// Group ID
        id: String,

        /// Optional player kick/evacuation message
        #[arg(long)]
        kick_message: Option<String>,
    },

    /// Cancel an active capacity drain on a server group
    DrainCancel {
        /// Group ID
        id: String,
    },

    /// Reset a tripped heal circuit breaker on a server group
    HealReset {
        /// Group ID
        id: String,
    },

    /// Release all servers from a group back to standalone ownership
    ReleaseServers {
        /// Group ID
        id: String,
    },

    /// Delete a server group
    #[command(alias = "rm")]
    Delete {
        id: String,

        /// Skip confirmation for this command
        #[arg(short, long)]
        force: bool,
    },
}

#[derive(Debug, Clone, Args)]
pub struct FileTargetArgs {
    /// Target server ID
    #[arg(long, conflicts_with = "template")]
    pub server: Option<String>,

    /// Target template ID
    #[arg(long, conflicts_with = "server")]
    pub template: Option<String>,
}

#[derive(Debug, Subcommand)]
pub enum FilesCommands {
    /// List files in a remote server or template directory
    #[command(alias = "ls")]
    List {
        #[command(flatten)]
        target: FileTargetArgs,

        /// Relative remote directory path (defaults to /)
        path: Option<String>,
    },

    /// Read a remote text file to stdout
    Read {
        #[command(flatten)]
        target: FileTargetArgs,

        /// Relative remote file path
        path: String,
    },

    /// Write text content to a remote file (pass --content, --file, or --stdin)
    #[command(
        after_help = "Examples:\n  aecli files write --server <id> config.yml --content 'key: value'\n  aecli files write --server <id> config.yml --file ./config.yml\n  type config.yml | aecli files write --server <id> config.yml --stdin"
    )]
    Write {
        #[command(flatten)]
        target: FileTargetArgs,

        /// Relative remote file path
        path: String,

        /// Inline text content
        #[arg(long, conflicts_with_all = ["file", "stdin"], allow_hyphen_values = true)]
        content: Option<String>,

        /// Read content from a local file
        #[arg(long, conflicts_with_all = ["content", "stdin"])]
        file: Option<PathBuf>,

        /// Read content from stdin
        #[arg(long, conflicts_with_all = ["content", "file"])]
        stdin: bool,
    },

    /// Upload a local file to a remote server or template
    Upload {
        #[command(flatten)]
        target: FileTargetArgs,

        /// Local file path to upload
        local_path: PathBuf,

        /// Optional remote target directory
        remote_dir: Option<String>,

        /// Override the destination filename (defaults to the local file basename)
        #[arg(long = "name", value_name = "FILENAME")]
        remote_name: Option<String>,
    },

    /// Upload and extract a ZIP archive into a remote server or template
    UploadZip {
        #[command(flatten)]
        target: FileTargetArgs,

        /// Local ZIP archive path
        zip_path: PathBuf,

        /// Optional remote target directory (servers only; template archives extract into the template root)
        #[arg(long, value_name = "DIR", conflicts_with = "template")]
        remote_dir: Option<String>,

        /// Clear existing files in the target directory before extracting
        #[arg(long)]
        clear: bool,

        /// Skip confirmation for this command
        #[arg(short, long)]
        force: bool,
    },

    /// Download a remote file to local disk
    Download {
        #[command(flatten)]
        target: FileTargetArgs,

        /// Relative remote file path
        remote_path: String,

        /// Local destination file path
        #[arg(short, long)]
        output: Option<PathBuf>,
    },

    /// Delete a remote file or directory
    #[command(alias = "rm")]
    Delete {
        #[command(flatten)]
        target: FileTargetArgs,

        /// Relative remote path to delete
        path: String,

        /// Skip confirmation for this command
        #[arg(short, long)]
        force: bool,
    },

    /// Create a remote directory
    Mkdir {
        #[command(flatten)]
        target: FileTargetArgs,

        /// Relative remote directory path
        path: String,
    },
}

#[derive(Debug, Clone, Args)]
pub struct NodeCreateArgs {
    /// Node name
    #[arg(long)]
    pub name: String,

    /// Node hostname or IP address
    #[arg(long)]
    pub hostname: String,

    /// Total memory capacity in MB (>= 512)
    #[arg(long, default_value_t = 8192)]
    pub memory: i64,

    /// Total disk capacity in MB (>= 1024)
    #[arg(long, default_value_t = 51200)]
    pub disk: i64,

    /// Optional datacenter or location label
    #[arg(long)]
    pub location: Option<String>,

    /// Node tag (repeatable)
    #[arg(long = "tag", value_name = "TAG")]
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Args)]
pub struct NodeUpdateArgs {
    /// Node ID
    pub id: String,

    /// Updated node name
    #[arg(long)]
    pub name: Option<String>,

    /// Updated node hostname
    #[arg(long)]
    pub hostname: Option<String>,

    /// Updated node location
    #[arg(long)]
    pub location: Option<String>,

    /// Override persisted status (maintenance, error)
    #[arg(long)]
    pub status: Option<String>,

    /// Total memory capacity in MB
    #[arg(long)]
    pub memory: Option<i64>,

    /// Total disk capacity in MB
    #[arg(long)]
    pub disk: Option<i64>,

    /// Port allocation range start (1024-65535)
    #[arg(long)]
    pub port_start: Option<i32>,

    /// Port allocation range end (1024-65535)
    #[arg(long)]
    pub port_end: Option<i32>,

    /// Maximum allocatable RAM in MB
    #[arg(long)]
    pub max_ram: Option<i64>,

    /// Maximum allocatable disk in MB
    #[arg(long)]
    pub max_disk: Option<i64>,

    /// Maximum allocatable CPU cores
    #[arg(long)]
    pub max_cores: Option<f64>,

    /// Reserved RAM in MB
    #[arg(long)]
    pub reserved_ram: Option<i64>,

    /// Reserved disk in MB
    #[arg(long)]
    pub reserved_disk: Option<i64>,

    /// Reserved CPU cores
    #[arg(long)]
    pub reserved_cores: Option<f64>,

    /// Replace node tags (repeatable)
    #[arg(long = "tag", value_name = "TAG")]
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Args)]
pub struct NodeDrainArgs {
    /// Node ID
    pub id: String,

    /// Optional maintenance drain reason
    #[arg(long)]
    pub reason: Option<String>,

    /// Also gracefully stop standalone servers hosted on the node
    #[arg(long)]
    pub stop_standalone: bool,

    /// Watch drain progress until completion or timeout
    #[arg(long)]
    pub watch: bool,

    /// Maximum drain/watch timeout in seconds (default: 300)
    #[arg(long, default_value_t = 300)]
    pub timeout: u64,
}

#[derive(Debug, Subcommand)]
pub enum NodesCommands {
    /// List all nodes
    #[command(alias = "ls")]
    List(PaginationArgs),

    /// Get node details
    Get { id: String },

    /// Register a new node record
    Create(NodeCreateArgs),

    /// Update node settings or resource limits
    Update(NodeUpdateArgs),

    /// Delete a node
    #[command(alias = "rm")]
    Delete {
        id: String,

        /// Skip confirmation for this command
        #[arg(short, long)]
        force: bool,
    },

    /// Cordon a node to block new server placements without evacuating existing servers
    Cordon {
        /// Node ID
        id: String,

        /// Optional maintenance reason
        #[arg(long)]
        reason: Option<String>,
    },

    /// Drain a node (cordon and evacuate group servers to healthy nodes)
    Drain(NodeDrainArgs),

    /// Remove drain/cordon state and return a node to normal scheduling
    Undrain {
        /// Node ID
        id: String,
    },

    /// Generate a daemon registration token for a node
    Token { id: String },

    /// Run a live daemon health check on a node
    Health {
        id: String,

        /// Request a deep daemon health check
        #[arg(long)]
        deep: bool,
    },

    /// Show live daemon connection status across all nodes
    Connections,
}

#[derive(Debug, Subcommand)]
pub enum SettingsCommands {
    /// List platform settings
    #[command(alias = "ls")]
    List {
        /// Filter by settings category (branding, ui, mail, security, servers, features, roles, nodes, aero, urls)
        #[arg(long)]
        category: Option<String>,
    },

    /// Get a single platform setting by key
    Get { key: String },

    /// Update a platform setting by key
    Set {
        /// Setting key (e.g. features.maintenanceMode)
        key: String,

        /// New value (parsed as JSON bool/number/object/array or string)
        #[arg(allow_hyphen_values = true)]
        value: String,

        /// Force value to be stored as a string
        #[arg(long)]
        string: bool,
    },
}

#[derive(Clone, Args)]
pub struct SetupCompleteArgs {
    /// One-time bootstrap setup token (X-Setup-Token)
    #[arg(long)]
    pub token: String,

    /// Admin username
    #[arg(long, default_value = "admin")]
    pub admin_username: String,

    /// Admin email address
    #[arg(long)]
    pub admin_email: String,

    /// Admin password (minimum 8 chars; generated if omitted)
    #[arg(long)]
    pub admin_password: Option<String>,

    /// Existing admin password if an initial admin already exists
    #[arg(long)]
    pub current_password: Option<String>,

    /// Site display name
    #[arg(long)]
    pub site_name: Option<String>,

    /// Site description
    #[arg(long)]
    pub site_description: Option<String>,

    /// Public frontend URL
    #[arg(long)]
    pub frontend_url: Option<String>,

    /// Public backend URL
    #[arg(long)]
    pub backend_url: Option<String>,

    /// Enable self-registration
    #[arg(long)]
    pub allow_registration: Option<bool>,

    /// Enforce two-factor authentication
    #[arg(long)]
    pub two_factor: Option<bool>,

    /// Maximum failed login attempts before lockout (1-20)
    #[arg(long)]
    pub max_login_attempts: Option<i32>,
}

impl fmt::Debug for SetupCompleteArgs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SetupCompleteArgs")
            .field(
                "token",
                &if self.token.is_empty() {
                    ""
                } else {
                    "[REDACTED]"
                },
            )
            .field("admin_username", &self.admin_username)
            .field("admin_email", &self.admin_email)
            .field(
                "admin_password",
                &self.admin_password.as_ref().map(|_| "[REDACTED]"),
            )
            .field(
                "current_password",
                &self.current_password.as_ref().map(|_| "[REDACTED]"),
            )
            .field("site_name", &self.site_name)
            .field("site_description", &self.site_description)
            .field("frontend_url", &self.frontend_url)
            .field("backend_url", &self.backend_url)
            .field("allow_registration", &self.allow_registration)
            .field("two_factor", &self.two_factor)
            .field("max_login_attempts", &self.max_login_attempts)
            .finish()
    }
}

#[derive(Debug, Subcommand)]
pub enum SetupCommands {
    /// Check first-run panel setup status
    Status,

    /// Complete first-run panel setup remotely
    Complete(Box<SetupCompleteArgs>),
}

#[derive(Debug, Clone, Args)]
pub struct AuditListArgs {
    /// Maximum number of entries to return
    #[arg(long, default_value_t = 50)]
    pub limit: usize,

    /// Pagination offset
    #[arg(long, default_value_t = 0)]
    pub offset: usize,

    /// Filter by action (repeatable)
    #[arg(long = "action", value_name = "ACTION")]
    pub actions: Vec<String>,

    /// Filter by resource type (e.g. servers, nodes, templates, settings)
    #[arg(long)]
    pub resource: Option<String>,

    /// Filter by resource ID
    #[arg(long)]
    pub resource_id: Option<String>,

    /// Filter by actor user ID
    #[arg(long)]
    pub user_id: Option<String>,

    /// Free-text search filter
    #[arg(long)]
    pub search: Option<String>,
}

#[derive(Debug, Subcommand)]
pub enum AuditCommands {
    /// List audit log entries
    #[command(alias = "ls")]
    List(AuditListArgs),
}

#[derive(Debug, Clone, Args)]
pub struct BackupCreateArgs {
    /// Server ID
    #[arg(short = 's', long)]
    pub server: String,

    /// Exclude world directories from snapshot
    #[arg(long)]
    pub no_worlds: bool,

    /// Include log files in snapshot
    #[arg(long)]
    pub include_logs: bool,

    /// Include cache directories in snapshot
    #[arg(long)]
    pub include_cache: bool,

    /// Disable snapshot compression
    #[arg(long)]
    pub no_compress: bool,
}

#[derive(Debug, Clone, Args)]
pub struct BackupRestoreArgs {
    /// Server ID
    #[arg(short = 's', long)]
    pub server: String,

    /// Snapshot ID to restore
    pub snapshot_id: String,

    /// Skip taking a safety pre-restore snapshot
    #[arg(long)]
    pub no_pre_snapshot: bool,

    /// Do not automatically restart the server if it was running
    #[arg(long)]
    pub no_auto_start: bool,

    /// Skip confirmation for this command
    #[arg(short, long)]
    pub force: bool,
}

#[derive(Debug, Clone, Args)]
pub struct BackupDownloadArgs {
    /// Server ID
    #[arg(short = 's', long)]
    pub server: String,

    /// Snapshot ID to download
    pub snapshot_id: String,

    /// Local destination file path
    #[arg(short = 'o', long, value_name = "FILE")]
    pub output: PathBuf,
}

#[derive(Debug, Subcommand)]
pub enum BackupsCommands {
    /// List snapshots for a server
    #[command(alias = "ls")]
    List {
        /// Server ID
        #[arg(short = 's', long)]
        server: String,
    },

    /// Create a snapshot for a server
    Create(BackupCreateArgs),

    /// Restore a server snapshot
    Restore(BackupRestoreArgs),

    /// Download a server snapshot archive to a local file
    Download(BackupDownloadArgs),

    /// Delete a server snapshot
    #[command(alias = "rm")]
    Delete {
        /// Server ID
        #[arg(short = 's', long)]
        server: String,

        /// Snapshot ID to delete
        snapshot_id: String,

        /// Skip confirmation for this command
        #[arg(short, long)]
        force: bool,
    },

    /// Export a full panel configuration backup JSON
    PanelExport {
        /// Optional destination file path (prints to stdout if omitted)
        #[arg(short, long)]
        output: Option<PathBuf>,
    },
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
    #[command(alias = "rm")]
    Revoke {
        id: String,

        /// Skip confirmation for this command
        #[arg(short, long)]
        force: bool,
    },
}

#[derive(Debug, Clone, Args)]
pub struct ConsoleAttachArgs {
    /// Server ID
    pub id: String,

    /// Attach in read-only mode without reading commands from stdin
    #[arg(long)]
    pub read_only: bool,

    /// Maximum number of recent history lines to print on attach (0 hides history)
    #[arg(long, value_name = "N")]
    pub lines: Option<usize>,
}

#[derive(Debug, Subcommand)]
pub enum ConsoleCommands {
    /// Attach to a live server console stream (type ':detach' or press Ctrl+C to exit)
    Attach(ConsoleAttachArgs),
}

#[derive(Debug, Subcommand)]
pub enum LogsCommands {
    /// View or stream logs for a server
    Server {
        id: String,

        /// Number of lines to request
        #[arg(long, alias = "limit", default_value_t = 100)]
        lines: usize,

        /// Pagination offset for snapshot queries
        #[arg(long)]
        offset: Option<usize>,

        /// Stream live log entries via Connect-RPC (press Ctrl+C to exit)
        #[arg(long)]
        follow: bool,
    },

    /// View or stream system logs
    System {
        /// Number of lines to request
        #[arg(long, alias = "limit", default_value_t = 100)]
        lines: usize,

        /// Pagination offset for snapshot queries
        #[arg(long)]
        offset: Option<usize>,

        /// Stream live log entries via Connect-RPC (press Ctrl+C to exit)
        #[arg(long)]
        follow: bool,
    },
}

#[derive(Debug, Clone, Args)]
pub struct PluginScopeArgs {
    /// Plugin package ID (e.g. aero, signs)
    pub id: String,

    /// Scope mode (global, scoped, or manual)
    #[arg(long)]
    pub mode: String,

    /// Target group types (repeatable or comma-separated, e.g. LOBBY,GAME)
    #[arg(long = "group-types", value_name = "TYPE", value_delimiter = ',')]
    pub group_types: Vec<String>,

    /// Target group IDs (repeatable or comma-separated)
    #[arg(long = "group-ids", value_name = "GROUP_ID", value_delimiter = ',')]
    pub group_ids: Vec<String>,

    /// Target tags (repeatable or comma-separated)
    #[arg(long = "tags", value_name = "TAG", value_delimiter = ',')]
    pub tags: Vec<String>,

    /// Target server IDs (repeatable or comma-separated)
    #[arg(long = "server-ids", value_name = "SERVER_ID", value_delimiter = ',')]
    pub server_ids: Vec<String>,

    /// Excluded group IDs (repeatable or comma-separated)
    #[arg(
        long = "exclude-group-ids",
        value_name = "GROUP_ID",
        value_delimiter = ','
    )]
    pub exclude_group_ids: Vec<String>,

    /// Excluded tags (repeatable or comma-separated)
    #[arg(long = "exclude-tags", value_name = "TAG", value_delimiter = ',')]
    pub exclude_tags: Vec<String>,
}

#[derive(Debug, Clone, Args)]
pub struct PluginRollbackArgs {
    /// Plugin package or custom source ID
    pub id: String,

    /// Explicit cached version to roll back to (defaults to previous cached version)
    #[arg(long)]
    pub version: Option<String>,

    /// Automatically trigger a gradual rollout on affected groups after rollback
    #[arg(long)]
    pub rollout: bool,
}

#[derive(Debug, Subcommand)]
pub enum PluginsCommands {
    /// List built-in Aelion plugin catalog packages and cache status
    #[command(alias = "ls")]
    List,

    /// Queue a prefetch job for a built-in plugin package
    Prefetch {
        /// Plugin package ID (e.g. aero, signs, npcs)
        package: String,
    },

    /// Pin a built-in plugin package to a version (or 'latest' to unpin)
    Pin {
        /// Plugin package ID
        id: String,

        /// Target version or 'latest' to track newest release
        version: String,
    },

    /// Configure deployment scope for a built-in plugin package
    Scope(PluginScopeArgs),

    /// Roll back a plugin to a previous cached version
    Rollback(PluginRollbackArgs),

    /// Trigger an immediate update check across built-in and custom plugins
    CheckUpdates,

    /// Audit installed plugin JARs and version drift across all servers
    Audit,

    /// Manage plugin version caches
    #[command(subcommand)]
    Cache(PluginCacheCommands),

    /// Manage operator-configured custom/private plugin sources
    #[command(subcommand)]
    Custom(CustomPluginsCommands),
}

#[derive(Debug, Subcommand)]
pub enum PluginCacheCommands {
    /// Delete a specific cached version of a built-in plugin package
    #[command(alias = "rm")]
    Delete {
        /// Plugin package ID
        package: String,

        /// Cached version to remove
        version: String,
    },

    /// Clear cached versions for a built-in plugin package
    Clear {
        /// Plugin package ID
        package: String,

        /// Cleanup mode: unused or all
        #[arg(long, default_value = "unused")]
        mode: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum, Default)]
pub enum CustomPluginProvider {
    #[default]
    Github,
    Forgejo,
    Maven,
}

impl CustomPluginProvider {
    pub fn as_str(self) -> &'static str {
        match self {
            CustomPluginProvider::Github => "github",
            CustomPluginProvider::Forgejo => "forgejo",
            CustomPluginProvider::Maven => "maven",
        }
    }
}

#[derive(Clone, Args)]
pub struct CustomPluginAddArgs {
    /// Unique lowercase plugin source ID (letters, digits, hyphens)
    #[arg(long)]
    pub id: String,

    /// Human-readable display name (defaults to --id)
    #[arg(long)]
    pub display_name: Option<String>,

    /// Upstream release provider (github, forgejo, or maven)
    #[arg(long, value_enum, default_value_t = CustomPluginProvider::Github)]
    pub provider: CustomPluginProvider,

    /// Repository slug (owner/repo) for github or forgejo providers
    #[arg(long, alias = "github-repo")]
    pub repo: Option<String>,

    /// Forgejo/Gitea instance HTTPS base URL (required for --provider forgejo)
    #[arg(long)]
    pub base_url: Option<String>,

    /// Maven/Reposilite repository HTTPS URL (required for --provider maven)
    #[arg(long)]
    pub maven_repo_url: Option<String>,

    /// Maven groupId (required for --provider maven, e.g. com.example.plugins)
    #[arg(long)]
    pub group_id: Option<String>,

    /// Maven software-to-artifact mapping (repeatable, e.g. --artifact PAPER=my-plugin)
    #[arg(long = "artifact", value_name = "SOFTWARE=ARTIFACT")]
    pub artifacts: Vec<String>,

    /// Optional Maven artifact classifier (e.g. shaded, all)
    #[arg(long)]
    pub classifier: Option<String>,

    /// Release asset filename prefix per software (repeatable, e.g. --asset-prefix PAPER=my-plugin-)
    #[arg(long = "asset-prefix", value_name = "SOFTWARE=PREFIX")]
    pub asset_prefixes: Vec<String>,

    /// Optional stale JAR cleanup prefix per software (repeatable, SOFTWARE=PREFIX)
    #[arg(long = "cleanup-prefix", value_name = "SOFTWARE=PREFIX")]
    pub cleanup_prefixes: Vec<String>,

    /// Target server software (repeatable; derived from --asset-prefix / --artifact if omitted)
    #[arg(long = "software", value_name = "SOFTWARE")]
    pub softwares: Vec<String>,

    /// Pin to a specific release version/tag instead of tracking latest
    #[arg(long)]
    pub pinned_version: Option<String>,

    /// Panel environment variable holding Maven username (must match *_USER or *_USERNAME)
    #[arg(long)]
    pub username_env: Option<String>,

    /// Inline Maven username (write-only; stored server-side)
    #[arg(long)]
    pub username: Option<String>,

    /// Panel environment variable holding auth token (must match *_TOKEN or *_PAT)
    #[arg(long)]
    pub token_env: Option<String>,

    /// Inline auth token/PAT (write-only; stored server-side)
    #[arg(long)]
    pub token: Option<String>,

    /// Create source in disabled state
    #[arg(long)]
    pub disabled: bool,

    /// Automatically install plugin on matching servers
    #[arg(long)]
    pub auto_install: bool,
}

impl fmt::Debug for CustomPluginAddArgs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CustomPluginAddArgs")
            .field("id", &self.id)
            .field("display_name", &self.display_name)
            .field("provider", &self.provider)
            .field("repo", &self.repo)
            .field("base_url", &self.base_url)
            .field("maven_repo_url", &self.maven_repo_url)
            .field("group_id", &self.group_id)
            .field("artifacts", &self.artifacts)
            .field("classifier", &self.classifier)
            .field("asset_prefixes", &self.asset_prefixes)
            .field("cleanup_prefixes", &self.cleanup_prefixes)
            .field("softwares", &self.softwares)
            .field("pinned_version", &self.pinned_version)
            .field("username_env", &self.username_env)
            .field("username", &self.username.as_ref().map(|_| "[REDACTED]"))
            .field("token_env", &self.token_env)
            .field("token", &self.token.as_ref().map(|_| "[REDACTED]"))
            .field("disabled", &self.disabled)
            .field("auto_install", &self.auto_install)
            .finish()
    }
}

#[derive(Clone, Args)]
pub struct CustomPluginUpdateArgs {
    /// Custom plugin source ID to update
    pub source_id: String,

    /// Updated display name
    #[arg(long)]
    pub display_name: Option<String>,

    /// Updated provider (github, forgejo, or maven)
    #[arg(long, value_enum)]
    pub provider: Option<CustomPluginProvider>,

    /// Updated repository slug (owner/repo) for github or forgejo
    #[arg(long, alias = "github-repo")]
    pub repo: Option<String>,

    /// Updated Forgejo/Gitea HTTPS base URL
    #[arg(long)]
    pub base_url: Option<String>,

    /// Updated Maven/Reposilite HTTPS repository URL
    #[arg(long)]
    pub maven_repo_url: Option<String>,

    /// Updated Maven groupId
    #[arg(long)]
    pub group_id: Option<String>,

    /// Replace Maven software-to-artifact mappings (repeatable, SOFTWARE=ARTIFACT)
    #[arg(long = "artifact", value_name = "SOFTWARE=ARTIFACT")]
    pub artifacts: Vec<String>,

    /// Updated Maven artifact classifier
    #[arg(long)]
    pub classifier: Option<String>,

    /// Replace release asset filename prefixes (repeatable, SOFTWARE=PREFIX)
    #[arg(long = "asset-prefix", value_name = "SOFTWARE=PREFIX")]
    pub asset_prefixes: Vec<String>,

    /// Replace stale JAR cleanup prefixes (repeatable, SOFTWARE=PREFIX)
    #[arg(long = "cleanup-prefix", value_name = "SOFTWARE=PREFIX")]
    pub cleanup_prefixes: Vec<String>,

    /// Replace target server softwares (repeatable)
    #[arg(long = "software", value_name = "SOFTWARE")]
    pub softwares: Vec<String>,

    /// Updated pinned version (pass empty string "" to track latest)
    #[arg(long)]
    pub pinned_version: Option<String>,

    /// Updated Maven username environment variable (*_USER / *_USERNAME)
    #[arg(long)]
    pub username_env: Option<String>,

    /// Updated inline Maven username (write-only)
    #[arg(long)]
    pub username: Option<String>,

    /// Clear stored inline Maven username
    #[arg(long)]
    pub clear_username: bool,

    /// Updated auth token environment variable (*_TOKEN / *_PAT)
    #[arg(long)]
    pub token_env: Option<String>,

    /// Updated inline auth token/PAT (write-only)
    #[arg(long)]
    pub token: Option<String>,

    /// Clear stored inline auth token
    #[arg(long)]
    pub clear_token: bool,

    /// Enable or disable this custom plugin source
    #[arg(long)]
    pub enabled: Option<bool>,

    /// Enable or disable auto-install for this custom plugin source
    #[arg(long)]
    pub auto_install: Option<bool>,
}

impl fmt::Debug for CustomPluginUpdateArgs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CustomPluginUpdateArgs")
            .field("source_id", &self.source_id)
            .field("display_name", &self.display_name)
            .field("provider", &self.provider)
            .field("repo", &self.repo)
            .field("base_url", &self.base_url)
            .field("maven_repo_url", &self.maven_repo_url)
            .field("group_id", &self.group_id)
            .field("artifacts", &self.artifacts)
            .field("classifier", &self.classifier)
            .field("asset_prefixes", &self.asset_prefixes)
            .field("cleanup_prefixes", &self.cleanup_prefixes)
            .field("softwares", &self.softwares)
            .field("pinned_version", &self.pinned_version)
            .field("username_env", &self.username_env)
            .field("username", &self.username.as_ref().map(|_| "[REDACTED]"))
            .field("clear_username", &self.clear_username)
            .field("token_env", &self.token_env)
            .field("token", &self.token.as_ref().map(|_| "[REDACTED]"))
            .field("clear_token", &self.clear_token)
            .field("enabled", &self.enabled)
            .field("auto_install", &self.auto_install)
            .finish()
    }
}

#[derive(Debug, Subcommand)]
pub enum CustomPluginsCommands {
    /// List operator-configured custom plugin sources (tokens redacted)
    #[command(alias = "ls")]
    List,

    /// Add a custom plugin source (github, forgejo, or maven)
    Add(Box<CustomPluginAddArgs>),

    /// Update an existing custom plugin source
    Update(Box<CustomPluginUpdateArgs>),

    /// Delete a custom plugin source
    #[command(alias = "rm")]
    Delete {
        /// Custom plugin source ID
        source_id: String,

        /// Skip confirmation for this command
        #[arg(short, long)]
        force: bool,
    },

    /// Prefetch a custom plugin source from its configured provider (GitHub, Forgejo, or Maven)
    Prefetch {
        /// Custom plugin source ID
        source_id: String,
    },

    /// Install a custom plugin source JAR onto a server
    Install {
        /// Custom plugin source ID
        source_id: String,

        /// Target server ID
        server_id: String,
    },
}

#[derive(Debug, Clone, Args)]
pub struct AeroTransferArgs {
    /// Server ID running Aero
    pub server_id: String,

    /// Player UUID
    pub uuid: String,

    /// Target proxy backend name
    #[arg(long)]
    pub proxy_server: Option<String>,

    /// Target panel server ID
    #[arg(long)]
    pub server: Option<String>,

    /// Target panel server name
    #[arg(long)]
    pub server_name: Option<String>,

    /// Target server group ID
    #[arg(long)]
    pub group: Option<String>,

    /// Target server group name
    #[arg(long)]
    pub group_name: Option<String>,
}

#[derive(Debug, Subcommand)]
pub enum AeroCommands {
    /// List online players reported by Aero for a server
    Players {
        /// Server ID
        server_id: String,
    },

    /// Kick an online player via Aero
    Kick {
        /// Server ID
        server_id: String,

        /// Player UUID
        uuid: String,

        /// Optional kick reason message
        #[arg(long)]
        message: Option<String>,
    },

    /// Transfer an online player via Aero
    Transfer(AeroTransferArgs),

    /// Rotate Aero bridge tokens for a server
    RotateTokens {
        /// Server ID
        server_id: String,
    },
}

#[derive(Debug, Clone, Args, Default)]
pub struct PlayersListArgs {
    /// Filter players by backend or proxy server ID
    #[arg(long, value_name = "SERVER_ID")]
    pub server: Option<String>,

    /// Filter players by server group ID
    #[arg(long, value_name = "GROUP_ID")]
    pub group: Option<String>,

    /// Filter players by username or UUID search query
    #[arg(long, value_name = "QUERY")]
    pub search: Option<String>,
}

#[derive(Debug, Clone, Args)]
pub struct PlayersTransferArgs {
    /// Player UUID or online username
    pub player: String,

    /// Target server ID
    #[arg(long, value_name = "SERVER_ID", conflicts_with = "group")]
    pub server: Option<String>,

    /// Target server group ID
    #[arg(long, value_name = "GROUP_ID", conflicts_with = "server")]
    pub group: Option<String>,
}

#[derive(Debug, Subcommand)]
pub enum PlayersCommands {
    /// List live online players across the network
    #[command(alias = "ls")]
    List(PlayersListArgs),

    /// Transfer an online player (by UUID or username) to a server or group
    Transfer(PlayersTransferArgs),

    /// Kick an online player (by UUID or username) from the network
    Kick {
        /// Player UUID or online username
        player: String,

        /// Optional kick reason message
        #[arg(long, allow_hyphen_values = true)]
        reason: Option<String>,
    },
}

#[derive(Debug, Subcommand)]
pub enum MaintenanceCommands {
    /// Show queued or recent background jobs
    Jobs(PaginationArgs),

    /// Run maintenance cleanup tasks
    Cleanup {
        /// Skip confirmation for this command
        #[arg(short, long)]
        force: bool,
    },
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
        self.load_config_with_env(&non_empty_env)
    }

    pub(crate) fn load_config_with_env(
        &self,
        env_lookup: &dyn Fn(&str) -> Option<String>,
    ) -> Result<Config> {
        let resolved_path = Config::resolved_path(self.config_path())?;
        let allow_insecure_http = self.global.allow_insecure_http;
        let mut config = Config::load_with_profile_and_policy(
            Some(resolved_path.as_path()),
            self.global.profile.as_deref(),
            allow_insecure_http,
        )?;
        if allow_insecure_http {
            config.allow_insecure_http = true;
        }
        if let Some(host) = &self.global.host {
            config.override_host_and_reload_tokens_with_policy(
                host,
                resolved_path.as_path(),
                config.allow_insecure_http,
            )?;
        } else if let Some(env_host) = env_lookup("AELION_HOST") {
            config.override_host_and_reload_tokens_with_policy(
                &env_host,
                resolved_path.as_path(),
                config.allow_insecure_http,
            )?;
        }
        if let Some(api_key) = env_lookup("AELION_API_KEY") {
            config.token = Some(api_key);
            config.refresh_token = None;
            config.set_auth_kind(crate::config::AuthKind::ApiKey);
        } else if let Some(token) = env_lookup("AELION_TOKEN") {
            config.token = Some(token);
            config.refresh_token = None;
            config.set_auth_kind(crate::config::AuthKind::Jwt);
        }
        Ok(config)
    }

    pub fn load_config_for_login(&self) -> Result<Config> {
        self.load_config_for_login_with_env(&non_empty_env)
    }

    pub(crate) fn load_config_for_login_with_env(
        &self,
        env_lookup: &dyn Fn(&str) -> Option<String>,
    ) -> Result<Config> {
        let resolved_path = Config::resolved_path(self.config_path())?;
        let env_host = env_lookup("AELION_HOST");
        let explicit_host = self.global.host.as_deref().or(env_host.as_deref());
        let allow_insecure_http = self.global.allow_insecure_http;

        if let Some(profile) = self.global.profile.as_deref() {
            Config::validate_profile_name(profile)?;
            let mut config = Config::load_raw_with_path_and_policy(
                Some(resolved_path.as_path()),
                allow_insecure_http,
            )?;
            if let Some(existing) = config.profiles.get(profile).cloned() {
                config.selected_profile = Some(profile.to_string());
                config.host = existing.host;
                config.auth_kind = existing.auth_kind;
                config.user_id = existing.user_id;
                config.username = existing.username;
                config.allow_insecure_http = existing.allow_insecure_http || allow_insecure_http;
                if let Some(host) = explicit_host {
                    config.set_host_with_policy(host, config.allow_insecure_http)?;
                }
                return Ok(config);
            }
            if let Some(host) = explicit_host {
                config.upsert_profile_with_policy(
                    profile,
                    host,
                    config.active_profile.is_none(),
                    allow_insecure_http,
                )?;
                config.selected_profile = Some(profile.to_string());
                config.allow_insecure_http = allow_insecure_http;
                config.set_host_with_policy(host, allow_insecure_http)?;
                return Ok(config);
            }
            return Err(CliError::Config(format!(
                "Profile '{}' not found. Pass --host <url> or run 'aecli context add {} <url>' first.",
                profile, profile
            )));
        }

        let mut config = Config::load_with_profile_and_policy(
            Some(resolved_path.as_path()),
            None,
            allow_insecure_http,
        )?;
        if allow_insecure_http {
            config.allow_insecure_http = true;
        }
        if let Some(host) = explicit_host {
            config.set_host_with_policy(host, config.allow_insecure_http)?;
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
        spinner_enabled_for(
            self.global.json,
            self.global.quiet,
            std::io::stderr().is_terminal(),
        )
    }

    pub fn quiet(&self) -> bool {
        self.global.quiet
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

pub(crate) fn spinner_enabled_for(json: bool, quiet: bool, stderr_is_tty: bool) -> bool {
    !json && !quiet && stderr_is_tty
}

pub(crate) fn non_empty_env(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

#[cfg(test)]
#[path = "cli.tests.rs"]
mod tests;
