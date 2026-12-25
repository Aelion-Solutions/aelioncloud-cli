use super::{
    create_spinner, create_spinner_with, dry_run_or_not_implemented, format_bytes, format_date,
    format_status, init_output, not_implemented, output_options, print_error, print_info,
    print_info_with, print_json, print_not_implemented, print_not_implemented_with, print_section,
    print_section_with, print_success, print_success_with, scaffold_payload, truncate,
    OutputOptions,
};
use crate::cli::{CommandContext, GlobalArgs};
use crate::error::CliError;
use serde::Serialize;

#[test]
fn format_status_covers_all_known_and_unknown_values() {
    assert!(format_status("online").contains("ONLINE"));
    assert!(format_status("ONLINE").contains("ONLINE"));
    assert!(format_status("offline").contains("OFFLINE"));
    assert!(format_status("starting").contains("STARTING"));
    assert!(format_status("stopping").contains("STOPPING"));
    assert!(format_status("running").contains("RUNNING"));
    assert!(format_status("stopped").contains("STOPPED"));
    assert!(format_status("error").contains("ERROR"));
    assert!(format_status("custom").contains("CUSTOM"));
}

#[test]
fn format_date_formats_rfc3339_and_falls_back_on_invalid_input() {
    let formatted = format_date("2026-05-01T10:30:00Z");
    assert!(formatted.contains("2026"));
    assert!(formatted.contains('/'));
    assert_eq!(format_date("not-a-date"), "not-a-date");
}

#[test]
fn format_bytes_scales_units_and_handles_negative_values() {
    assert_eq!(format_bytes(0), "0.00 B");
    assert_eq!(format_bytes(512), "512.00 B");
    assert_eq!(format_bytes(2048), "2.00 KB");
    assert_eq!(format_bytes(1024 * 1024), "1.00 MB");
    assert_eq!(format_bytes(1024 * 1024 * 1024), "1.00 GB");
    assert_eq!(format_bytes(1024_i64.pow(4)), "1.00 TB");
    assert_eq!(format_bytes(-2048), "-2.00 KB");
}

#[test]
fn truncate_shortens_ascii_utf8_and_small_limits_without_panicking() {
    assert_eq!(truncate("abcdef", 4), "a...");
    assert_eq!(truncate("abc", 4), "abc");
    assert_eq!(truncate("abcd", 4), "abcd");
    assert_eq!(truncate("abcdef", 3), "abc");
    assert_eq!(truncate("abcdef", 2), "ab");
    assert_eq!(truncate("abcdef", 0), "");

    // Multi-byte UTF-8 characters must never panic on byte boundary slicing.
    assert_eq!(truncate("héllo🌍world", 6), "hél...");
    assert_eq!(truncate("héllo", 5), "héllo");
    assert_eq!(truncate("🌍🌎🌏🌕", 2), "🌍🌎");
}

#[test]
fn scaffold_payload_marks_command_as_scaffolded() {
    let payload = scaffold_payload("users list", serde_json::json!({ "page": 1 }));
    assert_eq!(payload["status"], "scaffolded");
    assert_eq!(payload["command"], "users list");
    assert_eq!(payload["details"]["page"], 1);
}

#[test]
fn not_implemented_returns_expected_error_in_json_and_text_modes() {
    let json_ctx = CommandContext::new(GlobalArgs {
        json: true,
        ..Default::default()
    });
    let error = not_implemented(&json_ctx, "users list", serde_json::json!({})).unwrap_err();
    assert!(matches!(error, CliError::NotImplemented(_)));

    let text_ctx = CommandContext::new(GlobalArgs {
        json: false,
        ..Default::default()
    });
    let error = not_implemented(&text_ctx, "users list", serde_json::json!({})).unwrap_err();
    assert!(matches!(error, CliError::NotImplemented(_)));
}

#[test]
fn dry_run_short_circuits_scaffold_error_and_executes_fallback() {
    let dry_ctx = CommandContext::new(GlobalArgs {
        json: true,
        dry_run: true,
        ..Default::default()
    });
    assert!(dry_run_or_not_implemented(&dry_ctx, "servers create", serde_json::json!({})).is_ok());

    let live_ctx = CommandContext::new(GlobalArgs {
        json: true,
        dry_run: false,
        ..Default::default()
    });
    assert!(matches!(
        dry_run_or_not_implemented(&live_ctx, "servers create", serde_json::json!({})),
        Err(CliError::NotImplemented(_))
    ));
}

#[test]
fn spinner_and_output_helpers_work_without_panicking() {
    init_output(GlobalArgs {
        quiet: false,
        json: false,
        no_color: true,
        ..Default::default()
    });
    let _opts = output_options();

    let hidden = create_spinner(false, "disabled");
    assert!(hidden.is_hidden());
    hidden.finish_and_clear();

    let active = create_spinner(true, "working");
    active.finish_and_clear();

    let color_opts = OutputOptions {
        quiet: false,
        json: false,
        color: true,
    };
    let colored_spinner = create_spinner_with(&color_opts, true, "colored");
    colored_spinner.finish_and_clear();

    print_json(&serde_json::json!({ "ok": true }));
    print_not_implemented("demo");
    print_not_implemented_with(&color_opts, "demo");
    print_success("completed");
    print_success_with(&color_opts, "completed");
    print_info("info message");
    print_info_with(&color_opts, "info message");
    print_section("Summary");
    print_section_with(&color_opts, "Summary");
    print_error("failed with Bearer secret-token-123");

    struct FailingSerialize;
    impl Serialize for FailingSerialize {
        fn serialize<S: serde::Serializer>(&self, _s: S) -> std::result::Result<S::Ok, S::Error> {
            Err(serde::ser::Error::custom("intentional failure"))
        }
    }
    print_json(&FailingSerialize);
}
