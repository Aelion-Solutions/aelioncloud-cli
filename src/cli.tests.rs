use super::{Cli, CommandContext, Commands, GlobalArgs, LoginArgs, ServersCommands};
use clap::Parser;

#[test]
fn parse_global_flags_and_server_list_command() {
    let cli = Cli::parse_from([
        "aecli",
        "--json",
        "--quiet",
        "--host",
        "http://localhost:3001",
        "servers",
        "list",
    ]);

    assert!(cli.global.json);
    assert!(cli.global.quiet);
    assert_eq!(cli.global.host.as_deref(), Some("http://localhost:3001"));
    assert!(matches!(cli.command, Commands::Servers(ServersCommands::List)));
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
