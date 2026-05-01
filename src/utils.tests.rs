use super::{
    dry_run_or_not_implemented, format_bytes, format_date, format_status, not_implemented,
    scaffold_payload, truncate,
};
use crate::cli::{CommandContext, GlobalArgs};
use crate::error::CliError;

#[test]
fn format_status_covers_known_and_unknown_values() {
    assert!(format_status("online").contains("ONLINE"));
    assert!(format_status("stopped").contains("STOPPED"));
    assert!(format_status("custom").contains("CUSTOM"));
}

#[test]
fn format_date_returns_original_for_invalid_input() {
    assert_eq!(format_date("not-a-date"), "not-a-date");
}

#[test]
fn format_bytes_scales_units() {
    assert_eq!(format_bytes(512), "512.00 B");
    assert_eq!(format_bytes(2048), "2.00 KB");
    assert_eq!(format_bytes(1024 * 1024), "1.00 MB");
}

#[test]
fn truncate_shortens_long_strings() {
    assert_eq!(truncate("abcdef", 4), "a...");
    assert_eq!(truncate("abc", 4), "abc");
}

#[test]
fn scaffold_payload_marks_command_as_scaffolded() {
    let payload = scaffold_payload("users list", serde_json::json!({ "page": 1 }));
    assert_eq!(payload["status"], "scaffolded");
    assert_eq!(payload["command"], "users list");
}

#[test]
fn not_implemented_returns_expected_error() {
    let context = CommandContext::new(GlobalArgs {
        json: true,
        ..Default::default()
    });

    let error = not_implemented(&context, "users list", serde_json::json!({})).unwrap_err();
    assert!(matches!(error, CliError::NotImplemented(_)));
}

#[test]
fn dry_run_short_circuits_scaffold_error() {
    let context = CommandContext::new(GlobalArgs {
        json: true,
        dry_run: true,
        ..Default::default()
    });

    assert!(dry_run_or_not_implemented(&context, "servers create", serde_json::json!({})).is_ok());
}
