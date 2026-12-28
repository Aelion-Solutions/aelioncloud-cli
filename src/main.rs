mod api;
mod cli;
mod commands;
mod config;
mod error;
mod logging;
mod secure_storage;
mod signal;
mod types;
mod utils;

use clap::Parser;
use cli::{
    AeroCommands, AlertsCommands, ApiKeyCommands, AuditCommands, BackupsCommands, Cli,
    CommandContext, Commands, ConsoleCommands, ContextCommands, CustomPluginsCommands,
    FilesCommands, GroupsCommands, LogsCommands, MaintenanceCommands, NodesCommands,
    PlayersCommands, PluginCacheCommands, PluginsCommands, ProxyChildrenCommands,
    SchedulesCommands, ServersCommands, SessionsCommands, SettingsCommands, SetupCommands,
    TemplatesCommands, UsersCommands,
};
use commands::*;
use error::{CliError, Result};
use logging::init_logging;
use std::process::ExitCode;
use utils::init_output;

// Auto-resolved MAJOR.MINOR.<commit-count> injected by build.rs (fallback: Cargo.toml version).
const VERSION: &str = env!("AELION_BUILD_VERSION");

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    let is_mcp_serve = cli.command.is_mcp_serve();
    let mut output_args = cli.global.clone();
    if is_mcp_serve {
        output_args.quiet = true;
        output_args.no_color = true;
    }
    init_output(output_args);
    let _log_guard = init_logging(&cli.global).ok();
    tracing::info!(
        version = crate::VERSION,
        release = env!("AELION_RELEASE_TYPE"),
        "cli started"
    );
    let context = CommandContext::new(cli.global.clone());

    let result = if is_mcp_serve {
        dispatch(cli.command, &context).await
    } else {
        signal::run_with_ctrl_c(dispatch(cli.command, &context)).await
    };
    finish_execution(result, context.json_output())
}

async fn dispatch(command: Commands, context: &CommandContext) -> Result<()> {
    match command {
        Commands::Context(cmd) => match cmd {
            ContextCommands::List => context::list(context).await,
            ContextCommands::Add {
                name,
                host,
                activate,
            } => context::add(context, &name, host, activate).await,
            ContextCommands::Use { name } => context::use_profile(context, &name).await,
            ContextCommands::Remove { name, force } => context::remove(context, &name, force).await,
            ContextCommands::Show { name } => context::show(context, name).await,
        },
        Commands::Login(args) => {
            auth::login(context, args.username, args.password, args.api_key).await
        }
        Commands::Logout => auth::logout(context).await,
        Commands::Whoami => auth::whoami(context).await,
        Commands::Sessions(cmd) => match cmd {
            SessionsCommands::List => auth::list_sessions(context).await,
            SessionsCommands::Revoke { id, force } => {
                auth::revoke_session(context, &id, force).await
            }
            SessionsCommands::RevokeAll { force } => {
                auth::revoke_all_sessions(context, force).await
            }
        },
        Commands::Users(cmd) => match cmd {
            UsersCommands::List(pagination) => users::list_paginated(context, &pagination).await,
            UsersCommands::Get { id } => users::get(context, &id).await,
        },
        Commands::Servers(cmd) => match cmd {
            ServersCommands::Create(args) => servers::create(context, &args).await,
            ServersCommands::Update(args) => servers::update(context, &args).await,
            ServersCommands::List(args) => servers::list_filtered(context, &args).await,
            ServersCommands::Get { id } => servers::get(context, &id).await,
            ServersCommands::Start { id } => servers::start(context, &id).await,
            ServersCommands::Stop(args) => servers::stop_with_options(context, &args).await,
            ServersCommands::Restart(args) => servers::restart_with_options(context, &args).await,
            ServersCommands::Kill { id } => servers::kill(context, &id).await,
            ServersCommands::Command { id, command } => {
                servers::command(context, &id, &command).await
            }
            ServersCommands::Release { id } => servers::release(context, &id).await,
            ServersCommands::Broadcast(args) => servers::broadcast(context, &args).await,
            ServersCommands::ProxyChildren(sub) => match sub {
                ProxyChildrenCommands::List { proxy_id } => {
                    servers::proxy_children_list(context, &proxy_id).await
                }
                ProxyChildrenCommands::Attach {
                    proxy_id,
                    child_id,
                    role,
                    config_name,
                } => {
                    servers::proxy_children_attach(context, &proxy_id, &child_id, role, config_name)
                        .await
                }
                ProxyChildrenCommands::Detach {
                    proxy_id,
                    child_id,
                    force,
                } => servers::proxy_children_detach(context, &proxy_id, &child_id, force).await,
                ProxyChildrenCommands::Resync { proxy_id } => {
                    servers::proxy_children_resync(context, &proxy_id).await
                }
            },
            ServersCommands::Delete { id, force } => servers::delete(context, &id, force).await,
        },
        Commands::Templates(cmd) => match cmd {
            TemplatesCommands::List(pagination) => {
                templates::list_paginated(context, &pagination).await
            }
            TemplatesCommands::Get { id } => templates::get(context, &id).await,
            TemplatesCommands::Create(args) => templates::create(context, &args).await,
            TemplatesCommands::Update(args) => templates::update(context, &args).await,
            TemplatesCommands::Delete { id, force } => templates::delete(context, &id, force).await,
            TemplatesCommands::UploadZip {
                id,
                zip_path,
                clear,
            } => templates::upload_zip(context, &id, &zip_path, clear).await,
            TemplatesCommands::Entrypoint { id, jar, clear } => {
                templates::entrypoint(context, &id, jar, clear).await
            }
            TemplatesCommands::Sync { id, all, nodes } => {
                templates::sync(context, &id, all, &nodes).await
            }
            TemplatesCommands::Diff { id, dir } => {
                templates::diff(context, &id, dir.as_deref()).await
            }
            TemplatesCommands::RolloutStale { id, mode } => {
                templates::rollout_stale(context, &id, &mode).await
            }
        },
        Commands::Groups(cmd) => match cmd {
            GroupsCommands::List(pagination) => groups::list_paginated(context, &pagination).await,
            GroupsCommands::Get { id } => groups::get(context, &id).await,
            GroupsCommands::Create(args) => groups::create(context, &args).await,
            GroupsCommands::Update(args) => groups::update(context, &args).await,
            GroupsCommands::Scale(args) => groups::scale(context, &args).await,
            GroupsCommands::Rollout(args) => groups::rollout(context, &args).await,
            GroupsCommands::RolloutCancel { id } => groups::rollout_cancel(context, &id).await,
            GroupsCommands::Drain { id, kick_message } => {
                groups::drain(context, &id, kick_message).await
            }
            GroupsCommands::DrainCancel { id } => groups::drain_cancel(context, &id).await,
            GroupsCommands::HealReset { id } => groups::heal_reset(context, &id).await,
            GroupsCommands::ReleaseServers { id } => groups::release_servers(context, &id).await,
            GroupsCommands::Delete { id, force } => groups::delete(context, &id, force).await,
        },
        Commands::Files(cmd) => match cmd {
            FilesCommands::List { target, path } => files::list(context, &target, path).await,
            FilesCommands::Read { target, path } => files::read(context, &target, &path).await,
            FilesCommands::Write {
                target,
                path,
                content,
                file,
                stdin,
            } => files::write(context, &target, &path, content, file, stdin).await,
            FilesCommands::Upload {
                target,
                local_path,
                remote_dir,
                remote_name,
            } => files::upload(context, &target, &local_path, remote_dir, remote_name).await,
            FilesCommands::UploadZip {
                target,
                zip_path,
                remote_dir,
                clear,
                force,
            } => files::upload_zip(context, &target, &zip_path, remote_dir, clear, force).await,
            FilesCommands::Download {
                target,
                remote_path,
                output,
            } => files::download(context, &target, &remote_path, output).await,
            FilesCommands::Delete {
                target,
                path,
                force,
            } => files::delete(context, &target, &path, force).await,
            FilesCommands::Mkdir { target, path } => files::mkdir(context, &target, &path).await,
        },
        Commands::Plugins(cmd) => match cmd {
            PluginsCommands::List => plugins::list(context).await,
            PluginsCommands::Prefetch { package } => plugins::prefetch(context, &package).await,
            PluginsCommands::Pin { id, version } => plugins::pin(context, &id, &version).await,
            PluginsCommands::Scope(args) => plugins::scope(context, &args).await,
            PluginsCommands::Rollback(args) => plugins::rollback(context, &args).await,
            PluginsCommands::CheckUpdates => plugins::check_updates(context).await,
            PluginsCommands::Audit => plugins::audit(context).await,
            PluginsCommands::Cache(sub) => match sub {
                PluginCacheCommands::Delete { package, version } => {
                    plugins::cache_delete(context, &package, &version).await
                }
                PluginCacheCommands::Clear { package, mode } => {
                    plugins::cache_clear(context, &package, &mode).await
                }
            },
            PluginsCommands::Custom(sub) => match sub {
                CustomPluginsCommands::List => plugins::custom_list(context).await,
                CustomPluginsCommands::Add(args) => plugins::custom_add(context, &args).await,
                CustomPluginsCommands::Update(args) => plugins::custom_update(context, &args).await,
                CustomPluginsCommands::Delete { source_id, force } => {
                    plugins::custom_delete(context, &source_id, force).await
                }
                CustomPluginsCommands::Prefetch { source_id } => {
                    plugins::custom_prefetch(context, &source_id).await
                }
                CustomPluginsCommands::Install {
                    source_id,
                    server_id,
                } => plugins::custom_install(context, &source_id, &server_id).await,
            },
        },
        Commands::Aero(cmd) => match cmd {
            AeroCommands::Players { server_id } => aero::players(context, &server_id).await,
            AeroCommands::Kick {
                server_id,
                uuid,
                message,
            } => aero::kick(context, &server_id, &uuid, message).await,
            AeroCommands::Transfer(args) => aero::transfer(context, &args).await,
            AeroCommands::RotateTokens { server_id } => {
                aero::rotate_tokens(context, &server_id).await
            }
        },
        Commands::Players(cmd) => match cmd {
            PlayersCommands::List(args) => players::list(context, &args).await,
            PlayersCommands::Transfer(args) => players::transfer(context, &args).await,
            PlayersCommands::Kick { player, reason } => {
                players::kick(context, &player, reason).await
            }
        },
        Commands::ApiKeys(cmd) => match cmd {
            ApiKeyCommands::List => api_keys::list(context).await,
            ApiKeyCommands::Create(args) => {
                api_keys::create(context, &args.name, args.expires_in_days, &args.permissions).await
            }
            ApiKeyCommands::Revoke { id, force } => api_keys::revoke(context, &id, force).await,
        },
        Commands::Nodes(cmd) => match cmd {
            NodesCommands::List(pagination) => nodes::list_paginated(context, &pagination).await,
            NodesCommands::Get { id } => nodes::get(context, &id).await,
            NodesCommands::Create(args) => nodes::create(context, &args).await,
            NodesCommands::Update(args) => nodes::update(context, &args).await,
            NodesCommands::Delete { id, force } => nodes::delete(context, &id, force).await,
            NodesCommands::Cordon { id, reason } => nodes::cordon(context, &id, reason).await,
            NodesCommands::Drain(args) => nodes::drain(context, &args).await,
            NodesCommands::Undrain { id } => nodes::undrain(context, &id).await,
            NodesCommands::Token { id } => nodes::token(context, &id).await,
            NodesCommands::Health { id, deep } => nodes::health(context, &id, deep).await,
            NodesCommands::Connections => nodes::connections(context).await,
        },
        Commands::Settings(cmd) => match cmd {
            SettingsCommands::List { category } => settings::list(context, category).await,
            SettingsCommands::Get { key } => settings::get(context, &key).await,
            SettingsCommands::Set { key, value, string } => {
                settings::set(context, &key, &value, string).await
            }
        },
        Commands::Setup(cmd) => match cmd {
            SetupCommands::Status => setup::status(context).await,
            SetupCommands::Complete(args) => setup::complete(context, &args).await,
        },
        Commands::Audit(cmd) => match cmd {
            AuditCommands::List(args) => audit::list(context, &args).await,
        },
        Commands::Backups(cmd) => match cmd {
            BackupsCommands::List { server } => backups::list(context, &server).await,
            BackupsCommands::Create(args) => backups::create(context, &args).await,
            BackupsCommands::Restore(args) => backups::restore(context, &args).await,
            BackupsCommands::Download(args) => backups::download(context, &args).await,
            BackupsCommands::Delete {
                server,
                snapshot_id,
                force,
            } => backups::delete(context, &server, &snapshot_id, force).await,
            BackupsCommands::PanelExport { output } => {
                backups::panel_export(context, output.as_deref()).await
            }
        },
        Commands::Console(cmd) => match cmd {
            ConsoleCommands::Attach(args) => console::attach(context, &args).await,
        },
        Commands::Logs(cmd) => match cmd {
            LogsCommands::Server {
                id,
                lines,
                offset,
                follow,
            } => logs::server_paginated(context, &id, lines, offset, follow).await,
            LogsCommands::System {
                lines,
                offset,
                follow,
            } => logs::system_paginated(context, lines, offset, follow).await,
        },
        Commands::Maintenance(cmd) => match cmd {
            MaintenanceCommands::Jobs(pagination) => {
                maintenance::jobs_paginated(context, &pagination).await
            }
            MaintenanceCommands::Cleanup { force } => maintenance::cleanup(context, force).await,
        },
        Commands::Top(args) => top::run(context, &args).await,
        Commands::Deploy(args) => deploy::run(context, &args).await,
        Commands::Alerts(cmd) => match cmd {
            AlertsCommands::List => alerts::list(context).await,
            AlertsCommands::Create(args) => alerts::create(context, &args).await,
            AlertsCommands::Delete { id, force } => alerts::delete(context, &id, force).await,
            AlertsCommands::Test { id } => alerts::test_channel(context, &id).await,
            AlertsCommands::Deliveries { limit } => alerts::deliveries(context, limit).await,
        },
        Commands::Schedules(cmd) => match cmd {
            SchedulesCommands::List => schedules::list(context).await,
            SchedulesCommands::Create(args) => schedules::create(context, &args).await,
            SchedulesCommands::Delete { id, force } => schedules::delete(context, &id, force).await,
            SchedulesCommands::Run { id } => schedules::run_now(context, &id).await,
            SchedulesCommands::Runs { id, limit } => schedules::runs(context, &id, limit).await,
        },
        Commands::Status => system::status(context).await,
        Commands::Health => system::health(context).await,
        Commands::Doctor => system::doctor(context).await,
        Commands::Mcp(args) => mcp::run(context, &args).await,
        Commands::Update(args) => update::run(context, &args).await,
        Commands::Completions(args) => completions::run(args.shell),
        Commands::Version => system::version(context).await,
    }
}

fn finish_execution(result: Result<()>, json_output: bool) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            tracing::error!(error = %err, exit_code = err.exit_code_u8(), "command failed");
            if json_output {
                let payload = err.to_json_value();
                if let Ok(serialized) = serde_json::to_string(&payload) {
                    eprintln!("{}", serialized);
                }
            } else {
                let suppress_error_output = matches!(err, CliError::NotImplemented(_));
                if !suppress_error_output {
                    eprintln!("{}", err);
                }
            }
            err.exit_code()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{dispatch, finish_execution};
    use crate::cli::{Cli, CommandContext, GlobalArgs};
    use crate::error::CliError;
    use clap::Parser;
    use std::process::ExitCode;
    use tempfile::tempdir;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn test_ctx(host: String, config_path: std::path::PathBuf) -> CommandContext {
        CommandContext::new(GlobalArgs {
            host: Some(host),
            config: Some(config_path),
            json: true,
            quiet: true,
            no_color: true,
            yes: true,
            dry_run: true,
            ..Default::default()
        })
    }

    #[test]
    fn finish_execution_returns_clean_exit_codes() {
        assert_eq!(finish_execution(Ok(()), false), ExitCode::SUCCESS);
        assert_eq!(finish_execution(Ok(()), true), ExitCode::SUCCESS);
        assert_eq!(
            finish_execution(Err(CliError::Api("boom".to_string())), false),
            ExitCode::from(1)
        );
        assert_eq!(
            finish_execution(Err(CliError::Config("bad arg".to_string())), true),
            ExitCode::from(2)
        );
        assert_eq!(
            finish_execution(Err(CliError::Auth("expired".to_string())), false),
            ExitCode::from(3)
        );
        assert_eq!(
            finish_execution(Err(CliError::Forbidden("denied".to_string())), true),
            ExitCode::from(3)
        );
        assert_eq!(
            finish_execution(Err(CliError::NotFound("missing".to_string())), true),
            ExitCode::from(4)
        );
        assert_eq!(
            finish_execution(Err(CliError::Network("refused".to_string())), false),
            ExitCode::from(5)
        );
        assert_eq!(
            finish_execution(Err(CliError::NotImplemented("scaffold".to_string())), false),
            ExitCode::from(1)
        );
        assert_eq!(
            finish_execution(Err(CliError::Interrupted("ctrl+c".to_string())), false),
            ExitCode::from(130)
        );
        assert_eq!(
            finish_execution(Err(CliError::Interrupted("ctrl+c".to_string())), true),
            ExitCode::from(130)
        );
    }

    #[tokio::test]
    async fn dispatch_routes_public_and_context_commands_cleanly() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/health"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "status": "ok",
                "timestamp": "2026-05-01T10:00:00Z"
            })))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/setup/status"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "success": true,
                "data": { "setupRequired": false, "adminExists": true }
            })))
            .mount(&server)
            .await;

        let dir = tempdir().unwrap();
        let config_path = dir.path().join("config.json");
        let ctx = test_ctx(server.uri(), config_path);

        for argv in [
            vec!["aecli", "version"],
            vec!["aecli", "completions", "bash"],
            vec!["aecli", "health"],
            vec!["aecli", "setup", "status"],
            vec!["aecli", "context", "list"],
            vec![
                "aecli",
                "context",
                "add",
                "dev",
                "http://localhost:3001",
                "--use",
            ],
            vec!["aecli", "context", "show"],
            vec!["aecli", "context", "use", "dev"],
            vec!["aecli", "context", "remove", "dev", "--force"],
            vec!["aecli", "mcp", "config"],
            vec!["aecli", "mcp", "print-config", "--client", "cursor"],
            vec!["aecli", "logout"],
        ] {
            let parsed = Cli::parse_from(argv);
            dispatch(parsed.command, &ctx).await.unwrap();
        }
    }

    #[tokio::test]
    async fn dispatch_routes_all_authenticated_command_arms() {
        let server = MockServer::start().await;
        let dir = tempdir().unwrap();
        let config_path = dir.path().join("config.json");
        // Unauthenticated context causes every auth-gated command arm to execute its handler
        // and fail cleanly at auth validation (without touching any external host).
        let ctx = test_ctx(server.uri(), config_path);

        let commands_requiring_auth: Vec<Vec<&str>> = vec![
            vec!["aecli", "whoami"],
            vec!["aecli", "sessions", "list"],
            vec!["aecli", "sessions", "revoke", "sess_1"],
            vec!["aecli", "sessions", "revoke-all"],
            vec!["aecli", "users", "list"],
            vec!["aecli", "users", "get", "user_1"],
            vec!["aecli", "servers", "create", "--name", "srv-a"],
            vec![
                "aecli", "servers", "update", "srv_1", "--memory", "4096", "--cores", "4",
            ],
            vec!["aecli", "servers", "list"],
            vec!["aecli", "servers", "get", "srv_1"],
            vec!["aecli", "servers", "start", "srv_1"],
            vec!["aecli", "servers", "stop", "srv_1"],
            vec!["aecli", "servers", "restart", "srv_1"],
            vec!["aecli", "servers", "kill", "srv_1"],
            vec!["aecli", "servers", "command", "srv_1", "list"],
            vec!["aecli", "servers", "broadcast", "srv_1", "Restarting soon"],
            vec!["aecli", "servers", "proxy-children", "list", "p_1"],
            vec!["aecli", "servers", "proxy-children", "attach", "p_1", "c_1"],
            vec![
                "aecli",
                "servers",
                "proxy-children",
                "detach",
                "p_1",
                "c_1",
                "--force",
            ],
            vec!["aecli", "servers", "proxy-children", "resync", "p_1"],
            vec!["aecli", "servers", "delete", "srv_1", "--force"],
            vec!["aecli", "templates", "list"],
            vec!["aecli", "templates", "get", "tpl_1"],
            vec!["aecli", "templates", "create", "--name", "tpl-a"],
            vec!["aecli", "templates", "delete", "tpl_1", "--force"],
            vec!["aecli", "templates", "upload-zip", "tpl_1", "bundle.zip"],
            vec!["aecli", "templates", "entrypoint", "tpl_1", "server.jar"],
            vec!["aecli", "templates", "sync", "tpl_1", "--all"],
            vec!["aecli", "templates", "diff", "tpl_1"],
            vec!["aecli", "templates", "rollout-stale", "tpl_1"],
            vec!["aecli", "groups", "list"],
            vec!["aecli", "groups", "get", "grp_1"],
            vec![
                "aecli",
                "groups",
                "create",
                "--name",
                "g1",
                "--template",
                "tpl_1",
            ],
            vec!["aecli", "groups", "update", "grp_1", "--name", "g2"],
            vec![
                "aecli", "groups", "scale", "grp_1", "--min", "1", "--max", "2",
            ],
            vec!["aecli", "groups", "rollout", "grp_1"],
            vec!["aecli", "groups", "rollout-cancel", "grp_1"],
            vec!["aecli", "groups", "drain", "grp_1"],
            vec!["aecli", "groups", "drain-cancel", "grp_1"],
            vec!["aecli", "groups", "heal-reset", "grp_1"],
            vec!["aecli", "groups", "delete", "grp_1", "--force"],
            vec!["aecli", "files", "list", "--server", "srv_1"],
            vec![
                "aecli",
                "files",
                "read",
                "--server",
                "srv_1",
                "server.properties",
            ],
            vec![
                "aecli",
                "files",
                "write",
                "--server",
                "srv_1",
                "a.txt",
                "--content",
                "ok",
            ],
            vec!["aecli", "files", "upload", "--server", "srv_1", "local.txt"],
            vec![
                "aecli",
                "files",
                "download",
                "--server",
                "srv_1",
                "remote.txt",
            ],
            vec![
                "aecli", "files", "delete", "--server", "srv_1", "a.txt", "--force",
            ],
            vec!["aecli", "files", "mkdir", "--server", "srv_1", "plugins"],
            vec!["aecli", "plugins", "list"],
            vec!["aecli", "plugins", "prefetch", "aero"],
            vec!["aecli", "plugins", "pin", "aero", "v1.2.3"],
            vec![
                "aecli",
                "plugins",
                "scope",
                "signs",
                "--mode",
                "scoped",
                "--group-types",
                "LOBBY",
            ],
            vec!["aecli", "plugins", "rollback", "aero"],
            vec!["aecli", "plugins", "check-updates"],
            vec!["aecli", "plugins", "audit"],
            vec!["aecli", "plugins", "cache", "delete", "aero", "v1.0.0"],
            vec!["aecli", "plugins", "cache", "clear", "aero"],
            vec!["aecli", "plugins", "custom", "list"],
            vec![
                "aecli",
                "plugins",
                "custom",
                "add",
                "--id",
                "src_2",
                "--provider",
                "github",
                "--repo",
                "org/repo",
                "--asset-prefix",
                "PAPER=plug-",
            ],
            vec!["aecli", "plugins", "custom", "update", "src_1"],
            vec!["aecli", "plugins", "custom", "delete", "src_1", "--force"],
            vec!["aecli", "plugins", "custom", "prefetch", "src_1"],
            vec!["aecli", "plugins", "custom", "install", "src_1", "srv_1"],
            vec!["aecli", "aero", "players", "srv_1"],
            vec!["aecli", "aero", "kick", "srv_1", "uuid-1"],
            vec![
                "aecli",
                "aero",
                "transfer",
                "srv_1",
                "uuid-1",
                "--proxy-server",
                "lobby",
            ],
            vec!["aecli", "aero", "rotate-tokens", "srv_1"],
            vec!["aecli", "players", "list"],
            vec![
                "aecli",
                "players",
                "transfer",
                "550e8400-e29b-41d4-a716-446655440000",
                "--group",
                "grp_1",
            ],
            vec![
                "aecli",
                "players",
                "kick",
                "550e8400-e29b-41d4-a716-446655440000",
                "--reason",
                "maintenance",
            ],
            vec!["aecli", "api-keys", "list"],
            vec!["aecli", "api-keys", "create", "--name", "ci"],
            vec!["aecli", "api-keys", "revoke", "key_1"],
            vec!["aecli", "nodes", "list"],
            vec!["aecli", "nodes", "get", "node_1"],
            vec![
                "aecli",
                "nodes",
                "create",
                "--name",
                "n1",
                "--hostname",
                "n1.example.com",
            ],
            vec!["aecli", "nodes", "update", "node_1", "--name", "n2"],
            vec!["aecli", "nodes", "delete", "node_1", "--force"],
            vec!["aecli", "nodes", "cordon", "node_1"],
            vec!["aecli", "nodes", "drain", "node_1"],
            vec!["aecli", "nodes", "undrain", "node_1"],
            vec!["aecli", "nodes", "token", "node_1"],
            vec!["aecli", "nodes", "health", "node_1"],
            vec!["aecli", "nodes", "connections"],
            vec!["aecli", "settings", "list"],
            vec!["aecli", "settings", "get", "site.name"],
            vec!["aecli", "settings", "set", "site.name", "Aelion"],
            vec!["aecli", "audit", "list"],
            vec!["aecli", "backups", "list", "--server", "srv_1"],
            vec!["aecli", "backups", "create", "--server", "srv_1"],
            vec![
                "aecli", "backups", "restore", "--server", "srv_1", "snap_1", "--force",
            ],
            vec![
                "aecli", "backups", "delete", "--server", "srv_1", "snap_1", "--force",
            ],
            vec![
                "aecli",
                "backups",
                "download",
                "--server",
                "srv_1",
                "snap_1",
                "-o",
                "out.tar.gz",
            ],
            vec!["aecli", "backups", "panel-export"],
            vec!["aecli", "top", "--once"],
            vec!["aecli", "deploy", "grp_1", "--dir", "nonexistent-dir"],
            vec!["aecli", "alerts", "list"],
            vec![
                "aecli",
                "alerts",
                "create",
                "--name",
                "ops",
                "--type",
                "discord",
                "--url",
                "https://discord.com/api/webhooks/1/tok",
                "--event",
                "node.offline",
            ],
            vec!["aecli", "alerts", "delete", "ch_1", "--force"],
            vec!["aecli", "alerts", "test", "ch_1"],
            vec!["aecli", "alerts", "deliveries"],
            vec!["aecli", "schedules", "list"],
            vec![
                "aecli",
                "schedules",
                "create",
                "--name",
                "nightly",
                "--cron",
                "0 4 * * *",
                "--target-type",
                "fleet",
                "--action",
                "plugin_update_check",
            ],
            vec!["aecli", "schedules", "delete", "sch_1", "--force"],
            vec!["aecli", "schedules", "run", "sch_1"],
            vec!["aecli", "schedules", "runs", "sch_1"],
            vec!["aecli", "console", "attach", "srv_1"],
            vec!["aecli", "logs", "server", "srv_1"],
            vec!["aecli", "logs", "system"],
            vec!["aecli", "maintenance", "jobs"],
            vec!["aecli", "maintenance", "cleanup"],
            vec!["aecli", "status"],
            vec!["aecli", "doctor"],
            vec!["aecli", "login", "--api-key", "ak_invalid"],
            vec![
                "aecli",
                "setup",
                "complete",
                "--token",
                "tok_1",
                "--admin-email",
                "admin@example.com",
            ],
        ];

        for argv in commands_requiring_auth {
            let parsed = Cli::parse_from(argv);
            // We only assert that dispatch reaches the command handler and returns cleanly
            // without panicking (some commands return Err(Auth/Api/NotImplemented), doctor may Ok).
            let _ = dispatch(parsed.command, &ctx).await;
        }
    }
}
