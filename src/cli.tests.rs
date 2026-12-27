use super::{
    non_empty_env, spinner_enabled_for, AeroCommands, ApiKeyCommands, AuditCommands,
    BackupsCommands, Cli, CommandContext, Commands, CompletionsArgs, ConsoleCommands,
    ContextCommands, CustomPluginsCommands, FilesCommands, GlobalArgs, GroupsCommands, LoginArgs,
    LogsCommands, MaintenanceCommands, McpArgs, McpCommands, McpConfigClient, NodesCommands,
    PlayersCommands, PluginCacheCommands, PluginsCommands, ProxyChildrenCommands, ServersCommands,
    SessionsCommands, SettingsCommands, SetupCommands, SetupCompleteArgs, TemplatesCommands,
    UpdateArgs, UsersCommands,
};
use crate::config::{AuthKind, Config};
use clap::Parser;
use tempfile::tempdir;

#[test]
fn parse_global_flags_and_server_list_command() {
    let cli = Cli::parse_from([
        "aecli",
        "--json",
        "--quiet",
        "-vv",
        "--no-color",
        "--profile",
        "staging",
        "--host",
        "http://localhost:3001",
        "servers",
        "list",
        "--node",
        "node_1",
        "--group",
        "grp_1",
        "--type",
        "paper",
        "--status",
        "online",
    ]);

    assert!(cli.global.json);
    assert!(cli.global.quiet);
    assert_eq!(cli.global.verbose, 2);
    assert!(cli.global.no_color);
    assert_eq!(cli.global.profile.as_deref(), Some("staging"));
    assert_eq!(cli.global.host.as_deref(), Some("http://localhost:3001"));
    match cli.command {
        Commands::Servers(ServersCommands::List(args)) => {
            assert_eq!(args.node.as_deref(), Some("node_1"));
            assert_eq!(args.group.as_deref(), Some("grp_1"));
            assert_eq!(args.server_type.as_deref(), Some("paper"));
            assert_eq!(args.status.as_deref(), Some("online"));
        }
        _ => panic!("expected server list command"),
    }
}

#[test]
fn parse_server_create_full_schema_flags() {
    let cli = Cli::parse_from([
        "aecli",
        "servers",
        "create",
        "--name",
        "lobby-1",
        "--node",
        "node_1",
        "--software",
        "paper",
        "--version",
        "1.21.4",
        "--port",
        "25565",
        "--memory",
        "4096",
        "--max-players",
        "100",
        "--template",
        "tpl_1",
        "--java-path",
        "/usr/bin/java",
        "--jvm-arg",
        "-Xms2G",
        "--jvm-arg",
        "-XX:+UseG1GC",
        "--server-arg",
        "nogui",
        "--auto-start",
        "--auto-start-on-boot",
        "--restart-on-crash",
    ]);

    match cli.command {
        Commands::Servers(ServersCommands::Create(args)) => {
            assert_eq!(args.name, "lobby-1");
            assert_eq!(args.node.as_deref(), Some("node_1"));
            assert_eq!(args.software.as_deref(), Some("paper"));
            assert_eq!(args.version.as_deref(), Some("1.21.4"));
            assert_eq!(args.port, Some(25565));
            assert_eq!(args.memory, Some(4096));
            assert_eq!(args.max_players, Some(100));
            assert_eq!(args.template.as_deref(), Some("tpl_1"));
            assert_eq!(args.java_path.as_deref(), Some("/usr/bin/java"));
            assert_eq!(args.jvm_args, vec!["-Xms2G", "-XX:+UseG1GC"]);
            assert_eq!(args.server_args, vec!["nogui"]);
            assert!(args.auto_start);
            assert!(args.auto_start_on_boot);
            assert!(args.restart_on_crash);
        }
        _ => panic!("expected server create command"),
    }
}

#[test]
fn parse_server_command_and_proxy_children() {
    let cli = Cli::parse_from([
        "aecli", "servers", "command", "srv_1", "say", "hello", "world",
    ]);
    match cli.command {
        Commands::Servers(ServersCommands::Command { id, command }) => {
            assert_eq!(id, "srv_1");
            assert_eq!(command, vec!["say", "hello", "world"]);
        }
        _ => panic!("expected server command"),
    }

    let cli = Cli::parse_from([
        "aecli",
        "servers",
        "proxy-children",
        "attach",
        "proxy_1",
        "lobby_1",
        "--role",
        "lobby",
        "--config-name",
        "lobby-1",
    ]);
    match cli.command {
        Commands::Servers(ServersCommands::ProxyChildren(ProxyChildrenCommands::Attach {
            proxy_id,
            child_id,
            role,
            config_name,
        })) => {
            assert_eq!(proxy_id, "proxy_1");
            assert_eq!(child_id, "lobby_1");
            assert_eq!(role.as_deref(), Some("lobby"));
            assert_eq!(config_name.as_deref(), Some("lobby-1"));
        }
        _ => panic!("expected proxy-children attach command"),
    }
}

#[test]
fn parse_all_command_groups_and_aliases() {
    assert!(matches!(
        Cli::parse_from(["aecli", "context", "ls"]).command,
        Commands::Context(ContextCommands::List)
    ));
    assert!(matches!(
        Cli::parse_from([
            "aecli",
            "context",
            "add",
            "prod",
            "https://panel.example.com",
            "--use"
        ])
        .command,
        Commands::Context(ContextCommands::Add { activate: true, .. })
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "sessions", "ls"]).command,
        Commands::Sessions(SessionsCommands::List)
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "users", "get", "u_1"]).command,
        Commands::Users(UsersCommands::Get { .. })
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "templates", "sync", "tpl_1", "--all"]).command,
        Commands::Templates(TemplatesCommands::Sync { all: true, .. })
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "groups", "scale", "grp_1", "--min", "2", "--max", "6"]).command,
        Commands::Groups(GroupsCommands::Scale(_))
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "groups", "rollout", "grp_1", "--mode", "gradual"]).command,
        Commands::Groups(GroupsCommands::Rollout(ref args)) if args.id == "grp_1" && args.mode == "gradual"
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "files", "list", "--server", "srv_1", "/"]).command,
        Commands::Files(FilesCommands::List { .. })
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "plugins", "cache", "rm", "aero", "v1.0.0"]).command,
        Commands::Plugins(PluginsCommands::Cache(PluginCacheCommands::Delete { .. }))
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "plugins", "custom", "install", "src_1", "srv_1"]).command,
        Commands::Plugins(PluginsCommands::Custom(
            CustomPluginsCommands::Install { .. }
        ))
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "aero", "players", "srv_1"]).command,
        Commands::Aero(AeroCommands::Players { .. })
    ));
    assert!(matches!(
        Cli::parse_from([
            "aecli",
            "api-keys",
            "create",
            "--name",
            "ci",
            "--permission",
            "servers.read"
        ])
        .command,
        Commands::ApiKeys(ApiKeyCommands::Create(_))
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "nodes", "connections"]).command,
        Commands::Nodes(NodesCommands::Connections)
    ));
    assert!(matches!(
        Cli::parse_from([
            "aecli",
            "settings",
            "set",
            "features.maintenanceMode",
            "true"
        ])
        .command,
        Commands::Settings(SettingsCommands::Set { .. })
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "setup", "status"]).command,
        Commands::Setup(SetupCommands::Status)
    ));
    assert!(matches!(
        Cli::parse_from([
            "aecli",
            "audit",
            "list",
            "--limit",
            "25",
            "--resource",
            "servers"
        ])
        .command,
        Commands::Audit(AuditCommands::List(_))
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "backups", "list", "--server", "srv_1"]).command,
        Commands::Backups(BackupsCommands::List { .. })
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "console", "attach", "srv_1"]).command,
        Commands::Console(ConsoleCommands::Attach(_))
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "logs", "server", "srv_1", "--lines", "50"]).command,
        Commands::Logs(LogsCommands::Server { lines: 50, .. })
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "maintenance", "cleanup"]).command,
        Commands::Maintenance(MaintenanceCommands::Cleanup { force: false })
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "maintenance", "cleanup", "--force"]).command,
        Commands::Maintenance(MaintenanceCommands::Cleanup { force: true })
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "completions", "bash"]).command,
        Commands::Completions(CompletionsArgs {
            shell: clap_complete::Shell::Bash
        })
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "completions", "powershell"]).command,
        Commands::Completions(CompletionsArgs {
            shell: clap_complete::Shell::PowerShell
        })
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "status"]).command,
        Commands::Status
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "health"]).command,
        Commands::Health
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "doctor"]).command,
        Commands::Doctor
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "version"]).command,
        Commands::Version
    ));
}

#[test]
fn conflicting_flags_are_rejected_by_clap() {
    assert!(Cli::try_parse_from([
        "aecli",
        "files",
        "list",
        "--server",
        "srv_1",
        "--template",
        "tpl_1"
    ])
    .is_err());

    assert!(Cli::try_parse_from([
        "aecli",
        "files",
        "write",
        "--server",
        "srv_1",
        "a.txt",
        "--content",
        "hi",
        "--stdin"
    ])
    .is_err());
}

#[test]
fn parse_server_delete_force_flag() {
    let cli = Cli::parse_from(["aecli", "servers", "delete", "srv_123", "--force"]);

    match cli.command {
        Commands::Servers(ServersCommands::Delete { id, force }) => {
            assert_eq!(id, "srv_123");
            assert!(force);
        }
        _ => panic!("expected server delete command"),
    }
}

#[test]
fn parse_login_api_key_mode_and_redact_sensitive_args_debug() {
    let cli = Cli::parse_from([
        "aecli",
        "login",
        "--username",
        "alice",
        "--password",
        "super-secret-pw",
        "--api-key",
        "ak_test_secret_key",
    ]);

    match cli.command {
        Commands::Login(args) => {
            let dbg = format!("{:?}", args);
            assert!(!dbg.contains("super-secret-pw"));
            assert!(!dbg.contains("ak_test_secret_key"));
            assert!(dbg.contains("[REDACTED]"));
            assert_eq!(args.username.as_deref(), Some("alice"));
            assert_eq!(args.api_key.as_deref(), Some("ak_test_secret_key"));
        }
        _ => panic!("expected login command"),
    }

    let setup = SetupCompleteArgs {
        token: "bootstrap-secret-token".to_string(),
        admin_username: "admin".to_string(),
        admin_email: "admin@example.com".to_string(),
        admin_password: Some("admin-secret-pw".to_string()),
        current_password: Some("old-secret-pw".to_string()),
        site_name: None,
        site_description: None,
        frontend_url: None,
        backend_url: None,
        allow_registration: None,
        two_factor: None,
        max_login_attempts: None,
    };
    let setup_dbg = format!("{:?}", setup);
    assert!(!setup_dbg.contains("bootstrap-secret-token"));
    assert!(!setup_dbg.contains("admin-secret-pw"));
    assert!(!setup_dbg.contains("old-secret-pw"));
    assert!(setup_dbg.contains("[REDACTED]"));

    let mut empty_setup = setup;
    empty_setup.token.clear();
    empty_setup.admin_password = None;
    empty_setup.current_password = None;
    assert!(!format!("{:?}", empty_setup).contains("[REDACTED]"));

    let _empty_login = format!("{:?}", LoginArgs::default());
}

#[test]
fn parse_update_command_flags() {
    let cli = Cli::parse_from(["aecli", "update"]);
    match cli.command {
        Commands::Update(UpdateArgs {
            check,
            version,
            allow_unsigned,
            ..
        }) => {
            assert!(!check);
            assert!(version.is_none());
            assert!(!allow_unsigned);
        }
        _ => panic!("expected update command"),
    }

    let cli = Cli::parse_from([
        "aecli",
        "--json",
        "--dry-run",
        "--yes",
        "update",
        "--check",
        "--version",
        "v0.1.42",
        "--allow-unsigned",
    ]);
    assert!(cli.global.json);
    assert!(cli.global.dry_run);
    assert!(cli.global.yes);
    match cli.command {
        Commands::Update(UpdateArgs {
            check,
            version,
            allow_unsigned,
            ..
        }) => {
            assert!(check);
            assert_eq!(version.as_deref(), Some("v0.1.42"));
            assert!(allow_unsigned);
        }
        _ => panic!("expected update command"),
    }
}

#[test]
fn command_context_exposes_global_preferences() {
    let context = CommandContext::new(GlobalArgs {
        json: true,
        dry_run: true,
        yes: true,
        ..Default::default()
    });

    assert!(!context.spinner_enabled());
    assert!(context.json_output());
    assert!(context.dry_run());
    assert!(context.skip_confirmations());
    assert!(context.global().json);
    assert!(context.config_path().is_none());

    assert!(spinner_enabled_for(false, false, true));
    assert!(!spinner_enabled_for(true, false, true));
    assert!(!spinner_enabled_for(false, true, true));
    assert!(!spinner_enabled_for(false, false, false));
}

#[test]
fn parse_context_flag_alias_singular_command_aliases_and_after_help() {
    let cli = Cli::parse_from(["aecli", "--context", "prod", "server", "ls"]);
    assert_eq!(cli.global.profile.as_deref(), Some("prod"));
    assert!(matches!(
        cli.command,
        Commands::Servers(ServersCommands::List(_))
    ));

    assert!(matches!(
        Cli::parse_from(["aecli", "ctx", "ls"]).command,
        Commands::Context(ContextCommands::List)
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "node", "ls"]).command,
        Commands::Nodes(NodesCommands::List(_))
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "group", "ls"]).command,
        Commands::Groups(GroupsCommands::List(_))
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "template", "ls"]).command,
        Commands::Templates(TemplatesCommands::List(_))
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "backup", "ls", "--server", "srv_1"]).command,
        Commands::Backups(BackupsCommands::List { .. })
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "plugin", "ls"]).command,
        Commands::Plugins(PluginsCommands::List)
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "user", "ls"]).command,
        Commands::Users(UsersCommands::List(_))
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "session", "ls"]).command,
        Commands::Sessions(SessionsCommands::List)
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "api-key", "revoke", "k_1", "--force"]).command,
        Commands::ApiKeys(ApiKeyCommands::Revoke { ref id, force: true }) if id == "k_1"
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "file", "ls", "--server", "srv_1"]).command,
        Commands::Files(FilesCommands::List { .. })
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "setting", "ls"]).command,
        Commands::Settings(SettingsCommands::List { .. })
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "log", "system"]).command,
        Commands::Logs(LogsCommands::System { .. })
    ));

    use clap::CommandFactory;
    let help = Cli::command().render_long_help().to_string();
    assert!(help.contains("Examples:"));
    assert!(help.contains("completions"));
}

#[test]
fn command_context_env_precedence_and_profile_login_flows() {
    let dir = tempdir().unwrap();
    let config_path = dir.path().join("config.json");

    // Seed saved config with a refresh token to verify env overrides clear stale refresh_token.
    let mut base = Config::default();
    base.set_host("http://localhost:3001").unwrap();
    base.token = Some("saved-jwt".to_string());
    base.refresh_token = Some("saved-refresh".to_string());
    base.save_with_path(Some(config_path.as_path())).unwrap();

    // 1. AELION_HOST applies when --host is omitted; AELION_API_KEY overrides AELION_TOKEN & clears refresh_token.
    let ctx = CommandContext::new(GlobalArgs {
        config: Some(config_path.clone()),
        ..Default::default()
    });
    let loaded = ctx
        .load_config_with_env(&|key| match key {
            "AELION_HOST" => Some("https://panel.example.com".to_string()),
            "AELION_API_KEY" => Some("env-api-key".to_string()),
            "AELION_TOKEN" => Some("env-jwt".to_string()),
            _ => None,
        })
        .unwrap();
    assert_eq!(loaded.host, "https://panel.example.com");
    assert_eq!(loaded.token.as_deref(), Some("env-api-key"));
    assert_eq!(loaded.auth_kind(), AuthKind::ApiKey);
    assert!(loaded.refresh_token.is_none());

    // 2. Empty AELION_API_KEY falls through to AELION_TOKEN; --host overrides AELION_HOST.
    let ctx_host = CommandContext::new(GlobalArgs {
        config: Some(config_path.clone()),
        host: Some("http://127.0.0.1:4001".to_string()),
        ..Default::default()
    });
    let loaded_jwt = ctx_host
        .load_config_with_env(&|key| match key {
            "AELION_HOST" => Some("https://panel.example.com".to_string()),
            "AELION_TOKEN" => Some("env-jwt-only".to_string()),
            _ => None,
        })
        .unwrap();
    assert_eq!(loaded_jwt.host, "http://127.0.0.1:4001");
    assert_eq!(loaded_jwt.token.as_deref(), Some("env-jwt-only"));
    assert_eq!(loaded_jwt.auth_kind(), AuthKind::Jwt);
    assert!(loaded_jwt.refresh_token.is_none());

    // 3. load_config_for_login with unknown profile without host errors cleanly.
    let missing_profile_ctx = CommandContext::new(GlobalArgs {
        config: Some(config_path.clone()),
        profile: Some("prod".to_string()),
        ..Default::default()
    });
    let err = missing_profile_ctx
        .load_config_for_login_with_env(&|_| None)
        .unwrap_err();
    assert!(err.to_string().contains("Profile 'prod' not found"));

    // 4. load_config_for_login with unknown profile + AELION_HOST auto-creates profile.
    let created = missing_profile_ctx
        .load_config_for_login_with_env(&|key| match key {
            "AELION_HOST" => Some("https://prod.example.com".to_string()),
            _ => None,
        })
        .unwrap();
    assert_eq!(created.selected_profile.as_deref(), Some("prod"));
    assert_eq!(created.host, "https://prod.example.com");
    missing_profile_ctx.save_config(&created).unwrap();

    // 5. Existing profile loads its saved host with and without --host override.
    let existing_no_override = CommandContext::new(GlobalArgs {
        config: Some(config_path.clone()),
        profile: Some("prod".to_string()),
        ..Default::default()
    });
    let preserved = existing_no_override
        .load_config_for_login_with_env(&|_| None)
        .unwrap();
    assert_eq!(preserved.host, "https://prod.example.com");

    let existing_override_ctx = CommandContext::new(GlobalArgs {
        config: Some(config_path.clone()),
        profile: Some("prod".to_string()),
        host: Some("https://prod-eu.example.com".to_string()),
        ..Default::default()
    });
    let updated = existing_override_ctx
        .load_config_for_login_with_env(&|_| None)
        .unwrap();
    assert_eq!(updated.host, "https://prod-eu.example.com");

    // 6. Default login config works both with and without --host override, and errors on missing profile in load_config.
    let default_login = ctx_host.load_config_for_login_with_env(&|_| None).unwrap();
    assert_eq!(default_login.host, "http://127.0.0.1:4001");

    let default_no_host = ctx.load_config_for_login().unwrap();
    assert_eq!(default_no_host.host, "https://prod.example.com");

    let bad_profile_ctx = CommandContext::new(GlobalArgs {
        config: Some(config_path.clone()),
        profile: Some("does-not-exist".to_string()),
        ..Default::default()
    });
    assert!(bad_profile_ctx.load_config_with_env(&|_| None).is_err());

    // Clap command definition builds cleanly without conflicting short/long args.
    use clap::CommandFactory;
    Cli::command().debug_assert();

    // Clean up saved tokens.
    let mut cleaner = Config::load_with_path(Some(config_path.as_path())).unwrap();
    cleaner
        .clear_with_path(Some(config_path.as_path()))
        .unwrap();
}

#[test]
fn command_context_requires_auth_and_accepts_authenticated_config() {
    let temp_dir = tempfile::tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");
    let context = CommandContext::new(GlobalArgs {
        config: Some(config_path.clone()),
        ..Default::default()
    });

    let error = context.require_auth().unwrap_err();
    assert!(error.to_string().contains("You must be logged in"));

    let mut authed = Config::default();
    authed.set_host("http://localhost:3001").unwrap();
    authed.token = Some("valid-session-token".to_string());
    context.save_config(&authed).unwrap();

    let verified = context.require_auth().unwrap();
    assert!(verified.is_authenticated());

    let mut cleaner = verified;
    cleaner
        .clear_with_path(Some(config_path.as_path()))
        .unwrap();
}

#[test]
fn non_empty_env_and_command_context_error_paths() {
    // PATH is present on all supported OSes; unknown key returns None.
    assert!(non_empty_env("PATH").is_some());
    assert!(non_empty_env("AELION_CLI_DEFINITELY_UNSET_ENV_VAR_9999").is_none());

    let dir = tempdir().unwrap();
    let config_path = dir.path().join("config.json");

    // Invalid --host rejected in load_config_with_env, require_auth, and load_config_for_login_with_env.
    let bad_host_ctx = CommandContext::new(GlobalArgs {
        config: Some(config_path.clone()),
        host: Some("ftp://bad.example.com".to_string()),
        ..Default::default()
    });
    assert!(bad_host_ctx.load_config_with_env(&|_| None).is_err());
    assert!(bad_host_ctx.require_auth().is_err());
    assert!(bad_host_ctx
        .load_config_for_login_with_env(&|_| None)
        .is_err());

    // Invalid AELION_HOST env rejected in load_config_with_env.
    let env_bad_host_ctx = CommandContext::new(GlobalArgs {
        config: Some(config_path.clone()),
        ..Default::default()
    });
    assert!(env_bad_host_ctx
        .load_config_with_env(&|key| match key {
            "AELION_HOST" => Some("http://203.0.113.5".to_string()),
            _ => None,
        })
        .is_err());

    // Invalid profile name rejected in load_config_for_login_with_env.
    let bad_profile_name_ctx = CommandContext::new(GlobalArgs {
        config: Some(config_path.clone()),
        profile: Some("../bad".to_string()),
        host: Some("https://panel.example.com".to_string()),
        ..Default::default()
    });
    assert!(bad_profile_name_ctx
        .load_config_for_login_with_env(&|_| None)
        .is_err());

    // Invalid host when auto-creating a profile or overriding an existing profile.
    let bad_new_profile_ctx = CommandContext::new(GlobalArgs {
        config: Some(config_path.clone()),
        profile: Some("staging".to_string()),
        host: Some("http://203.0.113.5".to_string()),
        ..Default::default()
    });
    assert!(bad_new_profile_ctx
        .load_config_for_login_with_env(&|_| None)
        .is_err());

    let mut cfg = Config::default();
    cfg.upsert_profile("staging", "https://staging.example.com", true)
        .unwrap();
    cfg.save_with_path(Some(config_path.as_path())).unwrap();
    assert!(bad_new_profile_ctx
        .load_config_for_login_with_env(&|_| None)
        .is_err());

    // Unreadable config path (directory instead of file) surfaces error through load_config_for_login_with_env.
    let dir_as_config = dir.path().join("not-a-file");
    std::fs::create_dir(&dir_as_config).unwrap();
    let bad_profile_io_ctx = CommandContext::new(GlobalArgs {
        config: Some(dir_as_config.clone()),
        profile: Some("staging".to_string()),
        ..Default::default()
    });
    assert!(bad_profile_io_ctx
        .load_config_for_login_with_env(&|_| None)
        .is_err());
    let bad_default_io_ctx = CommandContext::new(GlobalArgs {
        config: Some(dir_as_config),
        ..Default::default()
    });
    assert!(bad_default_io_ctx
        .load_config_for_login_with_env(&|_| None)
        .is_err());
}

#[test]
fn parse_defaults_aliases_hyphen_values_and_subcommands() {
    // Context subcommands & aliases
    assert!(matches!(
        Cli::parse_from(["aecli", "context", "add", "dev"]).command,
        Commands::Context(ContextCommands::Add {
            ref name,
            host: None,
            activate: false,
        }) if name == "dev"
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "context", "use", "dev"]).command,
        Commands::Context(ContextCommands::Use { ref name }) if name == "dev"
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "context", "rm", "dev", "-f"]).command,
        Commands::Context(ContextCommands::Remove { ref name, force: true }) if name == "dev"
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "context", "show", "dev"]).command,
        Commands::Context(ContextCommands::Show { name: Some(ref n) }) if n == "dev"
    ));

    // Auth/session/user subcommands
    assert!(matches!(
        Cli::parse_from(["aecli", "logout"]).command,
        Commands::Logout
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "whoami"]).command,
        Commands::Whoami
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "sessions", "revoke", "s_1"]).command,
        Commands::Sessions(SessionsCommands::Revoke { ref id, force: false }) if id == "s_1"
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "sessions", "revoke", "s_1", "--force"]).command,
        Commands::Sessions(SessionsCommands::Revoke { ref id, force: true }) if id == "s_1"
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "sessions", "revoke-all"]).command,
        Commands::Sessions(SessionsCommands::RevokeAll { force: false })
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "sessions", "revoke-all", "-f"]).command,
        Commands::Sessions(SessionsCommands::RevokeAll { force: true })
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "users", "ls"]).command,
        Commands::Users(UsersCommands::List(_))
    ));

    // Servers lifecycle, proxy-children, hyphenated console commands, disk/cores/proxy-mode
    match Cli::parse_from([
        "aecli",
        "servers",
        "create",
        "--name",
        "proxy-1",
        "--disk",
        "10240",
        "--cores",
        "2.5",
        "--proxy-mode",
    ])
    .command
    {
        Commands::Servers(ServersCommands::Create(args)) => {
            assert_eq!(args.disk, Some(10240));
            assert_eq!(args.cores, Some(2.5));
            assert!(args.proxy_mode);
        }
        _ => panic!("expected servers create"),
    }
    assert!(matches!(
        Cli::parse_from(["aecli", "servers", "get", "s1"]).command,
        Commands::Servers(ServersCommands::Get { .. })
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "servers", "start", "s1"]).command,
        Commands::Servers(ServersCommands::Start { .. })
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "servers", "stop", "s1"]).command,
        Commands::Servers(ServersCommands::Stop { .. })
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "servers", "restart", "s1"]).command,
        Commands::Servers(ServersCommands::Restart { .. })
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "servers", "kill", "s1"]).command,
        Commands::Servers(ServersCommands::Kill { .. })
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "servers", "command", "s1", "tp", "-10", "64", "-20"]).command,
        Commands::Servers(ServersCommands::Command { ref command, .. }) if command == &["tp", "-10", "64", "-20"]
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "servers", "proxy-children", "ls", "p1"]).command,
        Commands::Servers(ServersCommands::ProxyChildren(ProxyChildrenCommands::List { ref proxy_id })) if proxy_id == "p1"
    ));
    assert!(matches!(
        Cli::parse_from([
            "aecli",
            "servers",
            "proxy-children",
            "detach",
            "p1",
            "c1",
            "-f"
        ])
        .command,
        Commands::Servers(ServersCommands::ProxyChildren(
            ProxyChildrenCommands::Detach { force: true, .. }
        ))
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "servers", "proxy-children", "resync", "p1"]).command,
        Commands::Servers(ServersCommands::ProxyChildren(ProxyChildrenCommands::Resync { ref proxy_id })) if proxy_id == "p1"
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "servers", "rm", "s1", "-f"]).command,
        Commands::Servers(ServersCommands::Delete { force: true, .. })
    ));

    // Templates defaults, --version alias, repeatable flags, upload-zip, entrypoint, sync
    match Cli::parse_from([
        "aecli",
        "templates",
        "create",
        "--name",
        "lobby",
        "--version",
        "1.21.4",
        "--type",
        "lobby",
        "--jvm-arg",
        "-Xmx2G",
        "--allowed-node",
        "n1",
        "--allowed-node",
        "n2",
    ])
    .command
    {
        Commands::Templates(TemplatesCommands::Create(args)) => {
            assert_eq!(args.memory, 2048);
            assert_eq!(args.mc_version.as_deref(), Some("1.21.4"));
            assert_eq!(args.template_type.as_deref(), Some("lobby"));
            assert_eq!(args.jvm_args, vec!["-Xmx2G"]);
            assert_eq!(args.allowed_nodes, vec!["n1", "n2"]);
        }
        _ => panic!("expected templates create"),
    }
    assert!(matches!(
        Cli::parse_from([
            "aecli",
            "templates",
            "upload-zip",
            "t1",
            "pack.zip",
            "--clear"
        ])
        .command,
        Commands::Templates(TemplatesCommands::UploadZip { clear: true, .. })
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "templates", "entrypoint", "t1", "--clear"]).command,
        Commands::Templates(TemplatesCommands::Entrypoint {
            jar: None,
            clear: true,
            ..
        })
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "templates", "sync", "t1", "--node", "n1", "--node", "n2"]).command,
        Commands::Templates(TemplatesCommands::Sync { all: false, ref nodes, .. }) if nodes == &["n1", "n2"]
    ));

    // Groups defaults & rollout default mode
    match Cli::parse_from([
        "aecli",
        "groups",
        "create",
        "--name",
        "bedwars",
        "--template",
        "tpl_1",
        "--disabled",
        "--node-tag",
        "eu",
        "--preferred-node",
        "n1",
    ])
    .command
    {
        Commands::Groups(GroupsCommands::Create(args)) => {
            assert_eq!(args.group_type, "game");
            assert_eq!(args.min, 1);
            assert_eq!(args.max, 3);
            assert_eq!(args.min_non_empty, 0);
            assert_eq!(args.scale_up_threshold, 75);
            assert_eq!(args.scale_down_threshold, 25);
            assert_eq!(args.cooldown, 60);
            assert_eq!(args.memory, 2048);
            assert_eq!(args.max_players, 20);
            assert_eq!(args.player_distribution, "balance");
            assert!(args.disabled);
            assert_eq!(args.node_tags, vec!["eu"]);
            assert_eq!(args.preferred_nodes, vec!["n1"]);
        }
        _ => panic!("expected groups create"),
    }
    assert!(matches!(
        Cli::parse_from(["aecli", "groups", "rollout", "g1"]).command,
        Commands::Groups(GroupsCommands::Rollout(ref args)) if args.mode == "full"
    ));

    // Files subcommands & hyphenated inline content
    assert!(matches!(
        Cli::parse_from(["aecli", "files", "write", "--template", "t1", "a.yml", "--content", "-flag: true"]).command,
        Commands::Files(FilesCommands::Write { content: Some(ref c), .. }) if c == "-flag: true"
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "files", "download", "--server", "s1", "a.yml", "-o", "out.yml"])
            .command,
        Commands::Files(FilesCommands::Download {
            output: Some(_),
            ..
        })
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "files", "rm", "--server", "s1", "a.yml", "-f"]).command,
        Commands::Files(FilesCommands::Delete { force: true, .. })
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "files", "mkdir", "--server", "s1", "plugins/sub"]).command,
        Commands::Files(FilesCommands::Mkdir { .. })
    ));

    // Nodes defaults, tags, deep health; Settings hyphenated value; Audit defaults; Backups flags; Logs defaults
    match Cli::parse_from([
        "aecli",
        "nodes",
        "create",
        "--name",
        "eu-1",
        "--hostname",
        "10.0.0.1",
        "--tag",
        "ssd",
    ])
    .command
    {
        Commands::Nodes(NodesCommands::Create(args)) => {
            assert_eq!(args.memory, 8192);
            assert_eq!(args.disk, 51200);
            assert_eq!(args.tags, vec!["ssd"]);
        }
        _ => panic!("expected nodes create"),
    }
    assert!(matches!(
        Cli::parse_from(["aecli", "nodes", "health", "n1", "--deep"]).command,
        Commands::Nodes(NodesCommands::Health { deep: true, .. })
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "settings", "set", "servers.offset", "-5", "--string"]).command,
        Commands::Settings(SettingsCommands::Set { ref value, string: true, .. }) if value == "-5"
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "plugins", "cache", "clear", "aero"]).command,
        Commands::Plugins(PluginsCommands::Cache(PluginCacheCommands::Clear { ref mode, .. })) if mode == "unused"
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "aero", "kick", "s1", "uuid-1", "--message", "bye"]).command,
        Commands::Aero(AeroCommands::Kick { message: Some(ref m), .. }) if m == "bye"
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "aero", "transfer", "s1", "uuid-1", "--group", "g1"]).command,
        Commands::Aero(AeroCommands::Transfer(ref args)) if args.group.as_deref() == Some("g1")
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "aero", "rotate-tokens", "s1"]).command,
        Commands::Aero(AeroCommands::RotateTokens { .. })
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "setup", "complete", "--token", "tok", "--admin-email", "a@b.c", "--allow-registration", "true"]).command,
        Commands::Setup(SetupCommands::Complete(ref args)) if args.admin_username == "admin" && args.allow_registration == Some(true)
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "audit", "ls", "--action", "server.start", "--action", "server.stop"]).command,
        Commands::Audit(AuditCommands::List(ref args)) if args.limit == 50 && args.offset == 0 && args.actions.len() == 2
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "backups", "create", "-s", "s1", "--no-worlds", "--include-logs", "--include-cache", "--no-compress"]).command,
        Commands::Backups(BackupsCommands::Create(ref args)) if args.no_worlds && args.include_logs && args.include_cache && args.no_compress
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "backups", "restore", "-s", "s1", "snap_1", "--no-pre-snapshot", "--no-auto-start", "-f"]).command,
        Commands::Backups(BackupsCommands::Restore(ref args)) if args.no_pre_snapshot && args.no_auto_start && args.force
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "backups", "panel-export", "-o", "panel.json"]).command,
        Commands::Backups(BackupsCommands::PanelExport { output: Some(_) })
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "logs", "system", "--follow"]).command,
        Commands::Logs(LogsCommands::System {
            lines: 100,
            offset: None,
            follow: true
        })
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "maintenance", "jobs"]).command,
        Commands::Maintenance(MaintenanceCommands::Jobs(_))
    ));

    // MCP default serve, explicit serve, flags, and config/print-config
    let mcp_default = Cli::parse_from(["aecli", "mcp"]);
    assert!(mcp_default.command.is_mcp_serve());
    assert!(matches!(
        mcp_default.command,
        Commands::Mcp(McpArgs {
            command: None,
            ref serve
        }) if !serve.allow_mutations && !serve.read_only
    ));

    let mcp_serve = Cli::parse_from([
        "aecli",
        "mcp",
        "serve",
        "--allow-mutations",
        "--max-log-lines",
        "500",
        "--max-file-bytes",
        "524288",
    ]);
    assert!(mcp_serve.command.is_mcp_serve());
    match mcp_serve.command {
        Commands::Mcp(McpArgs {
            command: Some(McpCommands::Serve(sub)),
            ..
        }) => {
            assert!(sub.allow_mutations);
            assert_eq!(sub.max_log_lines, Some(500));
            assert_eq!(sub.max_file_bytes, Some(524_288));
        }
        _ => panic!("expected mcp serve"),
    }

    let mcp_read_only = Cli::parse_from(["aecli", "mcp", "--read-only"]);
    assert!(mcp_read_only.command.is_mcp_serve());
    assert!(matches!(
        mcp_read_only.command,
        Commands::Mcp(McpArgs {
            command: None,
            ref serve
        }) if serve.read_only && !serve.allow_mutations
    ));

    let mcp_cfg = Cli::parse_from([
        "aecli",
        "mcp",
        "config",
        "--client",
        "claude",
        "--allow-mutations",
        "--profile",
        "prod",
    ]);
    assert!(!mcp_cfg.command.is_mcp_serve());
    assert_eq!(mcp_cfg.global.profile.as_deref(), Some("prod"));
    assert!(matches!(
        mcp_cfg.command,
        Commands::Mcp(McpArgs {
            command: Some(McpCommands::Config(ref cfg)),
            ..
        }) if cfg.client == McpConfigClient::Claude && cfg.allow_mutations
    ));

    let mcp_print_cfg = Cli::parse_from(["aecli", "mcp", "print-config", "--client", "cursor"]);
    assert!(!mcp_print_cfg.command.is_mcp_serve());
    assert!(matches!(
        mcp_print_cfg.command,
        Commands::Mcp(McpArgs {
            command: Some(McpCommands::Config(ref cfg)),
            ..
        }) if cfg.client == McpConfigClient::Cursor && !cfg.allow_mutations
    ));
}

#[test]
fn invalid_cli_invocations_return_clap_errors() {
    for bad_argv in [
        vec!["aecli"],
        vec!["aecli", "unknown-subcommand"],
        vec!["aecli", "servers", "create"],
        vec![
            "aecli",
            "servers",
            "create",
            "--name",
            "s1",
            "--memory",
            "not-a-number",
        ],
        vec!["aecli", "servers", "command", "s1"],
        vec!["aecli", "logs", "system", "--lines", "-10"],
        vec![
            "aecli",
            "setup",
            "complete",
            "--token",
            "t",
            "--admin-email",
            "a@b.c",
            "--allow-registration",
            "maybe",
        ],
        vec![
            "aecli", "files", "write", "--server", "s1", "a.txt", "--file", "in.txt", "--stdin",
        ],
        vec![
            "aecli",
            "files",
            "write",
            "--server",
            "s1",
            "a.txt",
            "--content",
            "hi",
            "--file",
            "in.txt",
        ],
        vec!["aecli", "backups", "list"],
        vec!["aecli", "mcp", "serve", "--allow-mutations", "--read-only"],
        vec!["aecli", "mcp", "config", "--client", "unknown"],
    ] {
        assert!(
            Cli::try_parse_from(&bad_argv).is_err(),
            "expected clap error for {:?}",
            bad_argv
        );
    }
}

#[test]
fn parse_streaming_pagination_and_multi_provider_custom_plugin_flags() {
    match Cli::parse_from([
        "aecli",
        "console",
        "attach",
        "srv_42",
        "--read-only",
        "--lines",
        "25",
    ])
    .command
    {
        Commands::Console(ConsoleCommands::Attach(args)) => {
            assert_eq!(args.id, "srv_42");
            assert!(args.read_only);
            assert_eq!(args.lines, Some(25));
        }
        _ => panic!("expected console attach"),
    }

    match Cli::parse_from([
        "aecli", "logs", "server", "srv_1", "--limit", "40", "--offset", "20", "--follow",
    ])
    .command
    {
        Commands::Logs(LogsCommands::Server {
            id,
            lines,
            offset,
            follow,
        }) => {
            assert_eq!(id, "srv_1");
            assert_eq!(lines, 40);
            assert_eq!(offset, Some(20));
            assert!(follow);
        }
        _ => panic!("expected logs server"),
    }

    match Cli::parse_from([
        "aecli", "servers", "list", "--limit", "50", "--offset", "100",
    ])
    .command
    {
        Commands::Servers(ServersCommands::List(args)) => {
            assert_eq!(args.pagination.limit, Some(50));
            assert_eq!(args.pagination.offset, Some(100));
        }
        _ => panic!("expected servers list"),
    }

    match Cli::parse_from(["aecli", "nodes", "list", "--limit", "10", "--offset", "5"]).command {
        Commands::Nodes(NodesCommands::List(page)) => {
            assert_eq!(page.limit, Some(10));
            assert_eq!(page.offset, Some(5));
        }
        _ => panic!("expected nodes list"),
    }

    match Cli::parse_from(["aecli", "groups", "list", "--limit", "25"]).command {
        Commands::Groups(GroupsCommands::List(page)) => assert_eq!(page.limit, Some(25)),
        _ => panic!("expected groups list"),
    }

    match Cli::parse_from(["aecli", "templates", "list", "--offset", "15"]).command {
        Commands::Templates(TemplatesCommands::List(page)) => assert_eq!(page.offset, Some(15)),
        _ => panic!("expected templates list"),
    }

    match Cli::parse_from(["aecli", "users", "list", "--limit", "20"]).command {
        Commands::Users(UsersCommands::List(page)) => assert_eq!(page.limit, Some(20)),
        _ => panic!("expected users list"),
    }

    match Cli::parse_from([
        "aecli",
        "maintenance",
        "jobs",
        "--limit",
        "30",
        "--offset",
        "60",
    ])
    .command
    {
        Commands::Maintenance(MaintenanceCommands::Jobs(page)) => {
            assert_eq!(page.limit, Some(30));
            assert_eq!(page.offset, Some(60));
        }
        _ => panic!("expected maintenance jobs"),
    }

    match Cli::parse_from([
        "aecli",
        "plugins",
        "custom",
        "add",
        "--id",
        "my-mvn",
        "--provider",
        "maven",
        "--maven-repo-url",
        "https://maven.example.com/private",
        "--group-id",
        "com.example",
        "--artifact",
        "PAPER=my-plugin",
        "--classifier",
        "shaded",
        "--username",
        "secret-user",
        "--token",
        "secret-token",
    ])
    .command
    {
        Commands::Plugins(PluginsCommands::Custom(CustomPluginsCommands::Add(args))) => {
            let dbg = format!("{:?}", args);
            assert!(!dbg.contains("secret-user"));
            assert!(!dbg.contains("secret-token"));
            assert!(dbg.contains("[REDACTED]"));
            assert_eq!(args.id, "my-mvn");
            assert_eq!(args.provider.as_str(), "maven");
        }
        _ => panic!("expected plugins custom add"),
    }

    match Cli::parse_from([
        "aecli",
        "plugins",
        "custom",
        "update",
        "my-fj",
        "--provider",
        "forgejo",
        "--base-url",
        "https://git.example.com",
        "--repo",
        "team/plug",
        "--token",
        "secret-fj-token",
        "--clear-username",
    ])
    .command
    {
        Commands::Plugins(PluginsCommands::Custom(CustomPluginsCommands::Update(args))) => {
            let dbg = format!("{:?}", args);
            assert!(!dbg.contains("secret-fj-token"));
            assert!(dbg.contains("[REDACTED]"));
            assert_eq!(args.source_id, "my-fj");
            assert!(args.clear_username);
        }
        _ => panic!("expected plugins custom update"),
    }

    assert!(matches!(
        Cli::parse_from(["aecli", "plugins", "custom", "rm", "my-fj", "--force"]).command,
        Commands::Plugins(PluginsCommands::Custom(CustomPluginsCommands::Delete {
            force: true,
            ..
        }))
    ));
}

#[test]
fn parse_wave_b_expansion_commands_and_flags() {
    use super::{AlertsCommands, SchedulesCommands};

    // aecli top
    match Cli::parse_from([
        "aecli",
        "top",
        "--node",
        "node_1",
        "--group",
        "grp_1",
        "--interval",
        "500",
        "--once",
    ])
    .command
    {
        Commands::Top(args) => {
            assert_eq!(args.node.as_deref(), Some("node_1"));
            assert_eq!(args.group.as_deref(), Some("grp_1"));
            assert_eq!(args.interval, 500);
            assert!(args.once);
        }
        _ => panic!("expected top command"),
    }

    // aecli deploy
    match Cli::parse_from([
        "aecli", "deploy", "grp_1", "--dir", "./tpl", "--mode", "full", "--watch", "--clear",
    ])
    .command
    {
        Commands::Deploy(args) => {
            assert_eq!(args.group_id, "grp_1");
            assert_eq!(args.dir, std::path::PathBuf::from("./tpl"));
            assert_eq!(args.mode, "full");
            assert!(args.watch);
            assert!(args.clear);
        }
        _ => panic!("expected deploy command"),
    }

    // aecli templates diff
    match Cli::parse_from(["aecli", "templates", "diff", "tpl_1", "--dir", "./local"]).command {
        Commands::Templates(TemplatesCommands::Diff { id, dir }) => {
            assert_eq!(id, "tpl_1");
            assert_eq!(dir, Some(std::path::PathBuf::from("./local")));
        }
        _ => panic!("expected templates diff"),
    }

    // aecli nodes cordon / drain / undrain
    assert!(matches!(
        Cli::parse_from(["aecli", "nodes", "cordon", "n1", "--reason", "maint"]).command,
        Commands::Nodes(NodesCommands::Cordon { .. })
    ));
    match Cli::parse_from([
        "aecli",
        "nodes",
        "drain",
        "n1",
        "--reason",
        "patch",
        "--stop-standalone",
        "--watch",
        "--timeout",
        "600",
    ])
    .command
    {
        Commands::Nodes(NodesCommands::Drain(args)) => {
            assert_eq!(args.id, "n1");
            assert!(args.stop_standalone);
            assert!(args.watch);
            assert_eq!(args.timeout, 600);
        }
        _ => panic!("expected nodes drain"),
    }
    assert!(matches!(
        Cli::parse_from(["aecli", "nodes", "undrain", "n1"]).command,
        Commands::Nodes(NodesCommands::Undrain { .. })
    ));

    // aecli groups drain / drain-cancel / rollout-cancel / heal-reset
    assert!(matches!(
        Cli::parse_from(["aecli", "groups", "drain", "g1", "--kick-message", "bye"]).command,
        Commands::Groups(GroupsCommands::Drain { .. })
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "groups", "drain-cancel", "g1"]).command,
        Commands::Groups(GroupsCommands::DrainCancel { .. })
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "groups", "rollout-cancel", "g1"]).command,
        Commands::Groups(GroupsCommands::RolloutCancel { .. })
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "groups", "heal-reset", "g1"]).command,
        Commands::Groups(GroupsCommands::HealReset { .. })
    ));

    // aecli servers stop / restart --drain
    match Cli::parse_from([
        "aecli",
        "servers",
        "restart",
        "s1",
        "--drain",
        "--countdown",
        "45",
        "--transfer-group",
        "g_lobby",
        "--message",
        "restarting",
    ])
    .command
    {
        Commands::Servers(ServersCommands::Restart(args)) => {
            assert_eq!(args.id, "s1");
            assert!(args.drain);
            assert_eq!(args.countdown, 45);
            assert_eq!(args.transfer_group.as_deref(), Some("g_lobby"));
            assert_eq!(args.message.as_deref(), Some("restarting"));
        }
        _ => panic!("expected servers restart"),
    }

    // aecli plugins pin / scope / rollback / check-updates / audit
    assert!(matches!(
        Cli::parse_from(["aecli", "plugins", "pin", "aero", "latest"]).command,
        Commands::Plugins(PluginsCommands::Pin { .. })
    ));
    match Cli::parse_from([
        "aecli",
        "plugins",
        "scope",
        "signs",
        "--mode",
        "scoped",
        "--group-types",
        "LOBBY,HUB",
        "--tags",
        "eu",
    ])
    .command
    {
        Commands::Plugins(PluginsCommands::Scope(args)) => {
            assert_eq!(args.id, "signs");
            assert_eq!(args.mode, "scoped");
            assert_eq!(args.group_types, vec!["LOBBY", "HUB"]);
            assert_eq!(args.tags, vec!["eu"]);
        }
        _ => panic!("expected plugins scope"),
    }
    assert!(matches!(
        Cli::parse_from(["aecli", "plugins", "rollback", "aero", "--rollout"]).command,
        Commands::Plugins(PluginsCommands::Rollback(_))
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "plugins", "check-updates"]).command,
        Commands::Plugins(PluginsCommands::CheckUpdates)
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "plugins", "audit"]).command,
        Commands::Plugins(PluginsCommands::Audit)
    ));

    // aecli backups download
    match Cli::parse_from([
        "aecli",
        "backups",
        "download",
        "--server",
        "s1",
        "snap_1",
        "-o",
        "backup.tar.gz",
    ])
    .command
    {
        Commands::Backups(BackupsCommands::Download(args)) => {
            assert_eq!(args.server, "s1");
            assert_eq!(args.snapshot_id, "snap_1");
            assert_eq!(args.output, std::path::PathBuf::from("backup.tar.gz"));
        }
        _ => panic!("expected backups download"),
    }

    // aecli update fleet flags
    match Cli::parse_from(["aecli", "update", "--check-all", "--channel", "rc"]).command {
        Commands::Update(args) => {
            assert!(args.check_all);
            assert_eq!(args.channel.as_deref(), Some("rc"));
        }
        _ => panic!("expected update --check-all"),
    }
    match Cli::parse_from([
        "aecli",
        "update",
        "--all-nodes",
        "--rolling",
        "--drain",
        "--channel",
        "stable",
    ])
    .command
    {
        Commands::Update(args) => {
            assert!(args.all_nodes);
            assert!(args.rolling);
            assert!(args.drain);
        }
        _ => panic!("expected update --all-nodes"),
    }
    match Cli::parse_from(["aecli", "update", "--panel", "--dry-run"]).command {
        Commands::Update(args) => {
            assert!(args.panel);
        }
        _ => panic!("expected update --panel"),
    }

    // aecli alerts
    assert!(matches!(
        Cli::parse_from(["aecli", "alerts", "list"]).command,
        Commands::Alerts(AlertsCommands::List)
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "alerts", "test", "ch_1"]).command,
        Commands::Alerts(AlertsCommands::Test { .. })
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "alerts", "deliveries", "--limit", "10"]).command,
        Commands::Alerts(AlertsCommands::Deliveries { limit: 10 })
    ));

    // aecli schedules
    assert!(matches!(
        Cli::parse_from(["aecli", "schedules", "list"]).command,
        Commands::Schedules(SchedulesCommands::List)
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "schedules", "run", "sch_1"]).command,
        Commands::Schedules(SchedulesCommands::Run { .. })
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "schedules", "runs", "sch_1", "--limit", "15"]).command,
        Commands::Schedules(SchedulesCommands::Runs { limit: 15, .. })
    ));

    // aecli players
    match Cli::parse_from([
        "aecli", "players", "list", "--server", "srv_1", "--group", "grp_1", "--search", "Steve",
    ])
    .command
    {
        Commands::Players(PlayersCommands::List(args)) => {
            assert_eq!(args.server.as_deref(), Some("srv_1"));
            assert_eq!(args.group.as_deref(), Some("grp_1"));
            assert_eq!(args.search.as_deref(), Some("Steve"));
        }
        _ => panic!("expected players list"),
    }
    match Cli::parse_from([
        "aecli",
        "players",
        "transfer",
        "Steve",
        "--group",
        "grp_lobby",
    ])
    .command
    {
        Commands::Players(PlayersCommands::Transfer(args)) => {
            assert_eq!(args.player, "Steve");
            assert_eq!(args.group.as_deref(), Some("grp_lobby"));
            assert!(args.server.is_none());
        }
        _ => panic!("expected players transfer"),
    }
    match Cli::parse_from([
        "aecli",
        "player",
        "kick",
        "Steve",
        "--reason",
        "Scheduled restart",
    ])
    .command
    {
        Commands::Players(PlayersCommands::Kick { player, reason }) => {
            assert_eq!(player, "Steve");
            assert_eq!(reason.as_deref(), Some("Scheduled restart"));
        }
        _ => panic!("expected players kick"),
    }
    assert!(
        Cli::try_parse_from([
            "aecli", "players", "transfer", "Steve", "--server", "srv_1", "--group", "grp_1"
        ])
        .is_err(),
        "players transfer must reject combining --server and --group"
    );

    // aecli servers broadcast
    match Cli::parse_from([
        "aecli",
        "servers",
        "broadcast",
        "srv_1",
        "Maintenance",
        "--type",
        "title",
        "--subtitle",
        "In 60 seconds",
    ])
    .command
    {
        Commands::Servers(ServersCommands::Broadcast(args)) => {
            assert_eq!(args.id, "srv_1");
            assert_eq!(args.message, "Maintenance");
            assert_eq!(args.broadcast_type, "title");
            assert_eq!(args.subtitle.as_deref(), Some("In 60 seconds"));
        }
        _ => panic!("expected servers broadcast"),
    }

    // aecli templates rollout-stale
    match Cli::parse_from([
        "aecli",
        "templates",
        "rollout-stale",
        "tpl_1",
        "--mode",
        "full",
    ])
    .command
    {
        Commands::Templates(TemplatesCommands::RolloutStale { id, mode }) => {
            assert_eq!(id, "tpl_1");
            assert_eq!(mode, "full");
        }
        _ => panic!("expected templates rollout-stale"),
    }

    // aecli mcp --proxy-remote & config --proxy-remote
    let mcp_proxy = Cli::parse_from(["aecli", "mcp", "--proxy-remote"]);
    assert!(mcp_proxy.command.is_mcp_serve());
    assert!(matches!(
        mcp_proxy.command,
        Commands::Mcp(McpArgs {
            command: None,
            ref serve
        }) if serve.proxy_remote
    ));
    let mcp_cfg_proxy = Cli::parse_from(["aecli", "mcp", "config", "--proxy-remote"]);
    assert!(!mcp_cfg_proxy.command.is_mcp_serve());
    assert!(matches!(
        mcp_cfg_proxy.command,
        Commands::Mcp(McpArgs {
            command: Some(McpCommands::Config(ref cfg)),
            ..
        }) if cfg.proxy_remote
    ));
}

#[test]
fn parse_server_update_flags_and_redact_env_debug() {
    let cli = Cli::parse_from([
        "aecli", "servers", "update", "srv-1", "--memory", "4096", "--cores", "4",
    ]);
    match cli.command {
        Commands::Servers(ServersCommands::Update(args)) => {
            assert_eq!(args.id, "srv-1");
            assert_eq!(args.memory, Some(4096));
            assert_eq!(args.cores, Some(4.0));
            assert_eq!(args.disk, None);
            assert!(!args.restart);
            assert!(!args.drain);
            assert_eq!(args.countdown, 30);
        }
        _ => panic!("expected server update command"),
    }

    let cli_full = Cli::parse_from([
        "aecli",
        "server",
        "update",
        "srv-2",
        "--name",
        "Lobby-2",
        "--memory",
        "8192",
        "--cores",
        "2.5",
        "--disk",
        "20480",
        "--max-players",
        "120",
        "--proxy-mode",
        "true",
        "--auto-start",
        "true",
        "--auto-start-on-boot",
        "false",
        "--restart-on-crash",
        "true",
        "--max-restarts",
        "5",
        "--jvm-arg",
        "-XX:+UseG1GC",
        "--server-arg",
        "--nogui",
        "--env",
        "SERVER_REGION=eu-central",
        "--env",
        "API_SECRET=super-secret-value",
        "--restart",
        "--drain",
        "--countdown",
        "45",
        "--transfer-group",
        "grp_lobby",
        "--message",
        "Applying resource update",
    ]);
    match cli_full.command {
        Commands::Servers(ServersCommands::Update(args)) => {
            assert_eq!(args.id, "srv-2");
            assert_eq!(args.name.as_deref(), Some("Lobby-2"));
            assert_eq!(args.memory, Some(8192));
            assert_eq!(args.cores, Some(2.5));
            assert_eq!(args.disk, Some(20480));
            assert_eq!(args.max_players, Some(120));
            assert_eq!(args.proxy_mode, Some(true));
            assert_eq!(args.auto_start, Some(true));
            assert_eq!(args.auto_start_on_boot, Some(false));
            assert_eq!(args.restart_on_crash, Some(true));
            assert_eq!(args.max_restarts, Some(5));
            assert_eq!(args.jvm_args, vec!["-XX:+UseG1GC"]);
            assert_eq!(args.server_args, vec!["--nogui"]);
            assert_eq!(
                args.env,
                vec![
                    "SERVER_REGION=eu-central".to_string(),
                    "API_SECRET=super-secret-value".to_string(),
                ]
            );
            assert!(args.restart);
            assert!(args.drain);
            assert_eq!(args.countdown, 45);
            assert_eq!(args.transfer_group.as_deref(), Some("grp_lobby"));
            assert_eq!(args.message.as_deref(), Some("Applying resource update"));

            let dbg = format!("{:?}", args);
            assert!(dbg.contains("SERVER_REGION=[REDACTED]"));
            assert!(dbg.contains("API_SECRET=[REDACTED]"));
            assert!(!dbg.contains("super-secret-value"));
        }
        _ => panic!("expected server update command"),
    }
}
