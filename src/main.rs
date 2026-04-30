mod api;
mod cli;
mod commands;
mod config;
mod error;
mod logging;
mod secure_storage;
mod types;
mod utils;

use clap::Parser;
use cli::{
    ApiKeyCommands, Cli, CommandContext, Commands, ConsoleCommands, LogsCommands,
    MaintenanceCommands, NodesCommands, ServersCommands, SessionsCommands, UsersCommands,
};
use commands::*;
use error::CliError;
use logging::init_logging;
use utils::init_output;

// Version is synced from shared/src/project.ts via sync-versions script
const VERSION: &str = env!("CARGO_PKG_VERSION");

#[tokio::main]
async fn main() {
    let cli = Cli::parse();
    init_output(cli.global.clone());
    let _log_guard = init_logging(&cli.global).ok();
    tracing::info!(
        version = crate::VERSION,
        release = env!("AELION_RELEASE_TYPE"),
        "cli started"
    );
    let context = CommandContext::new(cli.global.clone());

    let result = match cli.command {
        Commands::Login(args) => {
            auth::login(&context, args.username, args.password, args.api_key).await
        }
        Commands::Logout => auth::logout(&context).await,
        Commands::Whoami => auth::whoami(&context).await,
        Commands::Sessions(cmd) => match cmd {
            SessionsCommands::List => auth::list_sessions(&context).await,
            SessionsCommands::Revoke { id } => auth::revoke_session(&context, &id).await,
            SessionsCommands::RevokeAll => auth::revoke_all_sessions(&context).await,
        },
        Commands::Users(cmd) => match cmd {
            UsersCommands::List => users::list(&context).await,
            UsersCommands::Get { id } => users::get(&context, &id).await,
        },
        Commands::Servers(cmd) => match cmd {
            ServersCommands::Create(args) => {
                servers::create(&context, &args.name, &args.image, &args.size).await
            }
            ServersCommands::List => servers::list(&context).await,
            ServersCommands::Get { id } => servers::get(&context, &id).await,
            ServersCommands::Start { id } => servers::start(&context, &id).await,
            ServersCommands::Stop { id } => servers::stop(&context, &id).await,
            ServersCommands::Restart { id } => servers::restart(&context, &id).await,
            ServersCommands::Delete { id, force } => servers::delete(&context, &id, force).await,
        },
        Commands::ApiKeys(cmd) => match cmd {
            ApiKeyCommands::List => api_keys::list(&context).await,
            ApiKeyCommands::Create(args) => {
                api_keys::create(
                    &context,
                    &args.name,
                    args.expires_in_days,
                    &args.permissions,
                )
                .await
            }
            ApiKeyCommands::Revoke { id } => api_keys::revoke(&context, &id).await,
        },
        Commands::Nodes(cmd) => match cmd {
            NodesCommands::List => nodes::list(&context).await,
            NodesCommands::Get { id } => nodes::get(&context, &id).await,
            NodesCommands::Health { id } => nodes::health(&context, &id).await,
        },
        Commands::Console(cmd) => match cmd {
            ConsoleCommands::Attach { id } => console::attach(&context, &id).await,
        },
        Commands::Logs(cmd) => match cmd {
            LogsCommands::Server { id, lines, follow } => {
                logs::server(&context, &id, lines, follow).await
            }
            LogsCommands::System { lines, follow } => logs::system(&context, lines, follow).await,
        },
        Commands::Maintenance(cmd) => match cmd {
            MaintenanceCommands::Jobs => maintenance::jobs(&context).await,
            MaintenanceCommands::Cleanup => maintenance::cleanup(&context).await,
        },
        Commands::Status => system::status(&context).await,
        Commands::Health => system::health(&context).await,
        Commands::Doctor => system::doctor(&context).await,
        Commands::Version => system::version(&context).await,
    };

    if let Err(e) = result {
        tracing::error!(error = %e, "command failed");
        let suppress_error_output = matches!(e, CliError::NotImplemented(_));
        if !suppress_error_output {
            eprintln!("{}", e);
        }
        std::process::exit(1);
    }
}
