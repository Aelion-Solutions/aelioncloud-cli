use super::{
    AuditCommands, BackupsCommands, Cli, CommandContext, Commands, ContextCommands, FilesCommands,
    GlobalArgs, GroupsCommands, LoginArgs, NodesCommands, ProxyChildrenCommands, ServersCommands,
    SettingsCommands, SetupCommands, TemplatesCommands, UpdateArgs,
};
use clap::Parser;

#[test]
fn parse_global_flags_and_server_list_command() {
    let cli = Cli::parse_from([
        "aecli",
        "--json",
        "--quiet",
        "--profile",
        "staging",
        "--host",
        "http://localhost:3001",
        "servers",
        "list",
    ]);

    assert!(cli.global.json);
    assert!(cli.global.quiet);
    assert_eq!(cli.global.profile.as_deref(), Some("staging"));
    assert_eq!(cli.global.host.as_deref(), Some("http://localhost:3001"));
    assert!(matches!(
        cli.command,
        Commands::Servers(ServersCommands::List(_))
    ));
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
fn parse_new_command_groups() {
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
fn parse_login_api_key_mode() {
    let cli = Cli::parse_from(["aecli", "login", "--api-key", "aelion_test_key"]);

    match cli.command {
        Commands::Login(LoginArgs {
            api_key,
            username,
            password,
        }) => {
            assert_eq!(api_key.as_deref(), Some("aelion_test_key"));
            assert!(username.is_none());
            assert!(password.is_none());
        }
        _ => panic!("expected login command"),
    }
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
}

#[test]
fn command_context_requires_auth_when_missing_token() {
    let temp_dir = tempfile::tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");
    let context = CommandContext::new(GlobalArgs {
        config: Some(config_path),
        ..Default::default()
    });

    let error = context.require_auth().unwrap_err();
    assert!(error.to_string().contains("You must be logged in"));
}
