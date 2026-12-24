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
    AeroCommands, ApiKeyCommands, AuditCommands, BackupsCommands, Cli, CommandContext, Commands,
    ConsoleCommands, ContextCommands, CustomPluginsCommands, FilesCommands, GroupsCommands,
    LogsCommands, MaintenanceCommands, NodesCommands, PluginCacheCommands, PluginsCommands,
    ProxyChildrenCommands, ServersCommands, SessionsCommands, SettingsCommands, SetupCommands,
    TemplatesCommands, UsersCommands,
};
use commands::*;
use error::CliError;
use logging::init_logging;
use utils::init_output;

// Auto-resolved MAJOR.MINOR.<commit-count> injected by build.rs (fallback: Cargo.toml version).
const VERSION: &str = env!("AELION_BUILD_VERSION");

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
        Commands::Context(cmd) => match cmd {
            ContextCommands::List => context::list(&context).await,
            ContextCommands::Add {
                name,
                host,
                activate,
            } => context::add(&context, &name, host, activate).await,
            ContextCommands::Use { name } => context::use_profile(&context, &name).await,
            ContextCommands::Remove { name, force } => {
                context::remove(&context, &name, force).await
            }
            ContextCommands::Show { name } => context::show(&context, name).await,
        },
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
            ServersCommands::Create(args) => servers::create(&context, &args).await,
            ServersCommands::List(args) => servers::list_filtered(&context, &args).await,
            ServersCommands::Get { id } => servers::get(&context, &id).await,
            ServersCommands::Start { id } => servers::start(&context, &id).await,
            ServersCommands::Stop { id } => servers::stop(&context, &id).await,
            ServersCommands::Restart { id } => servers::restart(&context, &id).await,
            ServersCommands::Kill { id } => servers::kill(&context, &id).await,
            ServersCommands::Command { id, command } => {
                servers::command(&context, &id, &command).await
            }
            ServersCommands::ProxyChildren(sub) => match sub {
                ProxyChildrenCommands::List { proxy_id } => {
                    servers::proxy_children_list(&context, &proxy_id).await
                }
                ProxyChildrenCommands::Attach {
                    proxy_id,
                    child_id,
                    role,
                    config_name,
                } => {
                    servers::proxy_children_attach(
                        &context,
                        &proxy_id,
                        &child_id,
                        role,
                        config_name,
                    )
                    .await
                }
                ProxyChildrenCommands::Detach {
                    proxy_id,
                    child_id,
                    force,
                } => servers::proxy_children_detach(&context, &proxy_id, &child_id, force).await,
                ProxyChildrenCommands::Resync { proxy_id } => {
                    servers::proxy_children_resync(&context, &proxy_id).await
                }
            },
            ServersCommands::Delete { id, force } => servers::delete(&context, &id, force).await,
        },
        Commands::Templates(cmd) => match cmd {
            TemplatesCommands::List => templates::list(&context).await,
            TemplatesCommands::Get { id } => templates::get(&context, &id).await,
            TemplatesCommands::Create(args) => templates::create(&context, &args).await,
            TemplatesCommands::Delete { id, force } => {
                templates::delete(&context, &id, force).await
            }
            TemplatesCommands::UploadZip {
                id,
                zip_path,
                clear,
            } => templates::upload_zip(&context, &id, &zip_path, clear).await,
            TemplatesCommands::Entrypoint { id, jar, clear } => {
                templates::entrypoint(&context, &id, jar, clear).await
            }
            TemplatesCommands::Sync { id, all, nodes } => {
                templates::sync(&context, &id, all, &nodes).await
            }
        },
        Commands::Groups(cmd) => match cmd {
            GroupsCommands::List => groups::list(&context).await,
            GroupsCommands::Get { id } => groups::get(&context, &id).await,
            GroupsCommands::Create(args) => groups::create(&context, &args).await,
            GroupsCommands::Update(args) => groups::update(&context, &args).await,
            GroupsCommands::Scale(args) => groups::scale(&context, &args).await,
            GroupsCommands::Rollout(args) => groups::rollout(&context, &args).await,
            GroupsCommands::Delete { id, force } => groups::delete(&context, &id, force).await,
        },
        Commands::Files(cmd) => match cmd {
            FilesCommands::List { target, path } => files::list(&context, &target, path).await,
            FilesCommands::Read { target, path } => files::read(&context, &target, &path).await,
            FilesCommands::Write {
                target,
                path,
                content,
                file,
                stdin,
            } => files::write(&context, &target, &path, content, file, stdin).await,
            FilesCommands::Upload {
                target,
                local_path,
                remote_dir,
            } => files::upload(&context, &target, &local_path, remote_dir).await,
            FilesCommands::Download {
                target,
                remote_path,
                output,
            } => files::download(&context, &target, &remote_path, output).await,
            FilesCommands::Delete {
                target,
                path,
                force,
            } => files::delete(&context, &target, &path, force).await,
            FilesCommands::Mkdir { target, path } => files::mkdir(&context, &target, &path).await,
        },
        Commands::Plugins(cmd) => match cmd {
            PluginsCommands::List => plugins::list(&context).await,
            PluginsCommands::Prefetch { package } => plugins::prefetch(&context, &package).await,
            PluginsCommands::Cache(sub) => match sub {
                PluginCacheCommands::Delete { package, version } => {
                    plugins::cache_delete(&context, &package, &version).await
                }
                PluginCacheCommands::Clear { package, mode } => {
                    plugins::cache_clear(&context, &package, &mode).await
                }
            },
            PluginsCommands::Custom(sub) => match sub {
                CustomPluginsCommands::List => plugins::custom_list(&context).await,
                CustomPluginsCommands::Prefetch { source_id } => {
                    plugins::custom_prefetch(&context, &source_id).await
                }
                CustomPluginsCommands::Install {
                    source_id,
                    server_id,
                } => plugins::custom_install(&context, &source_id, &server_id).await,
            },
        },
        Commands::Aero(cmd) => match cmd {
            AeroCommands::Players { server_id } => aero::players(&context, &server_id).await,
            AeroCommands::Kick {
                server_id,
                uuid,
                message,
            } => aero::kick(&context, &server_id, &uuid, message).await,
            AeroCommands::Transfer(args) => aero::transfer(&context, &args).await,
            AeroCommands::RotateTokens { server_id } => {
                aero::rotate_tokens(&context, &server_id).await
            }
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
            NodesCommands::Create(args) => nodes::create(&context, &args).await,
            NodesCommands::Update(args) => nodes::update(&context, &args).await,
            NodesCommands::Delete { id, force } => nodes::delete(&context, &id, force).await,
            NodesCommands::Token { id } => nodes::token(&context, &id).await,
            NodesCommands::Health { id, deep } => nodes::health(&context, &id, deep).await,
            NodesCommands::Connections => nodes::connections(&context).await,
        },
        Commands::Settings(cmd) => match cmd {
            SettingsCommands::List { category } => settings::list(&context, category).await,
            SettingsCommands::Get { key } => settings::get(&context, &key).await,
            SettingsCommands::Set { key, value, string } => {
                settings::set(&context, &key, &value, string).await
            }
        },
        Commands::Setup(cmd) => match cmd {
            SetupCommands::Status => setup::status(&context).await,
            SetupCommands::Complete(args) => setup::complete(&context, &args).await,
        },
        Commands::Audit(cmd) => match cmd {
            AuditCommands::List(args) => audit::list(&context, &args).await,
        },
        Commands::Backups(cmd) => match cmd {
            BackupsCommands::List { server } => backups::list(&context, &server).await,
            BackupsCommands::Create(args) => backups::create(&context, &args).await,
            BackupsCommands::Restore(args) => backups::restore(&context, &args).await,
            BackupsCommands::Delete {
                server,
                snapshot_id,
                force,
            } => backups::delete(&context, &server, &snapshot_id, force).await,
            BackupsCommands::PanelExport { output } => {
                backups::panel_export(&context, output.as_deref()).await
            }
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
        Commands::Update(args) => update::run(&context, &args).await,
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
