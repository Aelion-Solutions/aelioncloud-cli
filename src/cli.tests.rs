use super::{
    AeroCommands, ApiKeyCommands, AuditCommands, BackupsCommands, Cli, CommandContext, Commands,
    ConsoleCommands, ContextCommands, CustomPluginsCommands, FilesCommands, GlobalArgs,
    GroupsCommands, LoginArgs, LogsCommands, MaintenanceCommands, NodesCommands,
    PluginCacheCommands, PluginsCommands, ProxyChildrenCommands, ServersCommands, SessionsCommands,
    SettingsCommands, SetupCommands, SetupCompleteArgs, TemplatesCommands, UpdateArgs,
    UsersCommands,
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
        Commands::Console(ConsoleCommands::Attach { .. })
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "logs", "server", "srv_1", "--lines", "50"]).command,
        Commands::Logs(LogsCommands::Server { lines: 50, .. })
    ));
    assert!(matches!(
        Cli::parse_from(["aecli", "maintenance", "cleanup"]).command,
        Commands::Maintenance(MaintenanceCommands::Cleanup)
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
        .load_config_with_env(|key| match key {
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
        .load_config_with_env(|key| match key {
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
        .load_config_for_login_with_env(|_| None)
        .unwrap_err();
    assert!(err.to_string().contains("Profile 'prod' not found"));

    // 4. load_config_for_login with unknown profile + AELION_HOST auto-creates profile.
    let created = missing_profile_ctx
        .load_config_for_login_with_env(|key| match key {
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
        .load_config_for_login_with_env(|_| None)
        .unwrap();
    assert_eq!(preserved.host, "https://prod.example.com");

    let existing_override_ctx = CommandContext::new(GlobalArgs {
        config: Some(config_path.clone()),
        profile: Some("prod".to_string()),
        host: Some("https://prod-eu.example.com".to_string()),
        ..Default::default()
    });
    let updated = existing_override_ctx
        .load_config_for_login_with_env(|_| None)
        .unwrap();
    assert_eq!(updated.host, "https://prod-eu.example.com");

    // 6. Default login config works both with and without --host override, and errors on missing profile in load_config.
    let default_login = ctx_host.load_config_for_login_with_env(|_| None).unwrap();
    assert_eq!(default_login.host, "http://127.0.0.1:4001");

    let default_no_host = ctx.load_config_for_login().unwrap();
    assert_eq!(default_no_host.host, "https://prod.example.com");

    let bad_profile_ctx = CommandContext::new(GlobalArgs {
        config: Some(config_path.clone()),
        profile: Some("does-not-exist".to_string()),
        ..Default::default()
    });
    assert!(bad_profile_ctx.load_config_with_env(|_| None).is_err());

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
