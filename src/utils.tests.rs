use super::{
    append_pagination_params, confirm_action_with, create_spinner, create_spinner_with,
    create_table, dry_run_or_not_implemented, format_bytes, format_date, format_pagination_footer,
    format_status, init_output, not_implemented, output_options, print_dry_run, print_dry_run_with,
    print_error, print_info, print_info_with, print_json, print_pagination_footer, print_section,
    print_section_with, print_success, print_success_with, print_warn, print_warn_with,
    scaffold_payload, should_enable_color, truncate, OutputOptions,
};
use crate::cli::{CommandContext, GlobalArgs, PaginationArgs};
use crate::error::CliError;
use crate::types::PaginationMeta;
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
    let error = not_implemented(&json_ctx, "users list", serde_json::json!({}), None).unwrap_err();
    assert!(matches!(error, CliError::NotImplemented(_)));

    let text_ctx = CommandContext::new(GlobalArgs {
        json: false,
        ..Default::default()
    });
    let error = not_implemented(
        &text_ctx,
        "users list",
        serde_json::json!({}),
        Some("custom guidance"),
    )
    .unwrap_err();
    assert!(matches!(error, CliError::NotImplemented(ref msg) if msg == "custom guidance"));

    let quiet_ctx = CommandContext::new(GlobalArgs {
        json: false,
        quiet: true,
        ..Default::default()
    });
    let error = not_implemented(&quiet_ctx, "users list", serde_json::json!({}), None).unwrap_err();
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

    // Dropping an unfinished Spinner must automatically finish and clear it (e.g., on Ctrl+C).
    let auto_cleared = create_spinner(true, "auto-clear on drop");
    let inner_handle = auto_cleared.clone();
    assert!(!inner_handle.is_finished());
    drop(auto_cleared);
    assert!(inner_handle.is_finished());

    let color_opts = OutputOptions {
        quiet: false,
        json: false,
        color: true,
    };
    let colored_spinner = create_spinner_with(&color_opts, true, "colored");
    colored_spinner.finish_and_clear();

    print_json(&serde_json::json!({ "ok": true }));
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

#[test]
fn should_enable_color_respects_flags_json_no_color_env_and_tty() {
    assert!(should_enable_color(false, false, None, true));
    assert!(should_enable_color(false, false, Some(""), true));
    assert!(!should_enable_color(true, false, None, true));
    assert!(!should_enable_color(false, true, None, true));
    assert!(!should_enable_color(false, false, Some("1"), true));
    assert!(!should_enable_color(false, false, Some("true"), true));
    assert!(!should_enable_color(false, false, None, false));
}

#[test]
fn confirm_action_with_fails_loudly_in_non_tty_and_json_modes_without_force_or_yes() {
    let default_ctx = CommandContext::new(GlobalArgs::default());
    let yes_ctx = CommandContext::new(GlobalArgs {
        yes: true,
        ..Default::default()
    });
    let json_ctx = CommandContext::new(GlobalArgs {
        json: true,
        ..Default::default()
    });

    // --force or --yes short-circuits without prompting even in non-TTY / JSON mode
    assert!(confirm_action_with(
        &default_ctx,
        true,
        "Delete?".into(),
        false,
        false,
        |_, _| { unreachable!("--force must not prompt") }
    )
    .unwrap());
    assert!(
        confirm_action_with(&yes_ctx, false, "Delete?".into(), false, false, |_, _| {
            unreachable!("--yes must not prompt")
        })
        .unwrap()
    );

    // Non-TTY without --yes/--force MUST fail loudly with Config error (exit code 2)
    let non_tty_err = confirm_action_with(
        &default_ctx,
        false,
        "Delete?".into(),
        false,
        false,
        |_, _| unreachable!("non-TTY must fail before prompting"),
    )
    .unwrap_err();
    assert!(matches!(non_tty_err, CliError::Config(_)));
    assert!(non_tty_err.to_string().contains("--yes or --force"));

    // --json without --yes/--force MUST also fail loudly even on a TTY
    let json_err = confirm_action_with(&json_ctx, false, "Delete?".into(), false, true, |_, _| {
        unreachable!("json mode must not prompt")
    })
    .unwrap_err();
    assert!(matches!(json_err, CliError::Config(_)));

    // Interactive TTY invokes prompt callback
    assert!(confirm_action_with(
        &default_ctx,
        false,
        "Delete?".into(),
        false,
        true,
        |_, _| Ok(true)
    )
    .unwrap());
    assert!(!confirm_action_with(
        &default_ctx,
        false,
        "Delete?".into(),
        false,
        true,
        |_, _| Ok(false)
    )
    .unwrap());
}

#[test]
fn dry_run_table_and_warn_helpers_cover_human_json_and_quiet_modes() {
    let human_opts = OutputOptions {
        quiet: false,
        json: false,
        color: false,
    };
    let quiet_opts = OutputOptions {
        quiet: true,
        json: false,
        color: false,
    };
    let human_ctx = CommandContext::new(GlobalArgs {
        dry_run: true,
        no_color: true,
        ..Default::default()
    });
    let json_ctx = CommandContext::new(GlobalArgs {
        dry_run: true,
        json: true,
        no_color: true,
        ..Default::default()
    });
    let quiet_ctx = CommandContext::new(GlobalArgs {
        dry_run: true,
        quiet: true,
        no_color: true,
        ..Default::default()
    });

    let payload = serde_json::json!({
        "dryRun": true,
        "command": "servers.delete",
        "id": "srv_1",
        "force": true,
        "count": 2,
        "optional": null,
        "nested": { "a": 1 }
    });
    print_dry_run_with(
        &human_opts,
        &human_ctx,
        "Would delete server srv_1",
        &payload,
    );
    print_dry_run_with(
        &human_opts,
        &json_ctx,
        "Would delete server srv_1",
        &payload,
    );
    print_dry_run_with(
        &quiet_opts,
        &quiet_ctx,
        "Would delete server srv_1",
        &payload,
    );
    print_dry_run(&json_ctx, "Would delete server srv_1", &payload);

    print_warn("watch out Bearer secret-warn-tok");
    print_warn_with(&human_opts, "watch out Bearer secret-warn-tok");
    print_warn_with(&quiet_opts, "suppressed");

    let mut table = create_table();
    table.set_titles(prettytable::row!["ID", "Name"]);
    table.add_row(prettytable::row!["srv_full_untruncated_id", "Lobby"]);
    let rendered = table.to_string();
    assert!(rendered.contains("srv_full_untruncated_id"));
    assert!(!rendered.contains('|'));
}

#[test]
fn pagination_params_and_footer_cover_all_cases() {
    let mut params = Vec::new();
    append_pagination_params(
        &mut params,
        &PaginationArgs {
            limit: Some(50),
            offset: Some(100),
        },
    )
    .unwrap();
    assert_eq!(
        params,
        vec![("limit", "50".to_string()), ("offset", "100".to_string())]
    );

    assert!(matches!(
        append_pagination_params(
            &mut Vec::new(),
            &PaginationArgs {
                limit: Some(0),
                offset: None
            }
        ),
        Err(CliError::Config(_))
    ));
    assert!(matches!(
        append_pagination_params(
            &mut Vec::new(),
            &PaginationArgs {
                limit: Some(501),
                offset: None
            }
        ),
        Err(CliError::Config(_))
    ));

    // Unpaginated full list -> None
    assert_eq!(
        format_pagination_footer(
            10,
            &PaginationMeta {
                total: 10,
                limit: 10,
                offset: 0,
                has_more: false,
            }
        ),
        None
    );
    // Empty total -> None
    assert_eq!(
        format_pagination_footer(
            0,
            &PaginationMeta {
                total: 0,
                limit: 50,
                offset: 0,
                has_more: false,
            }
        ),
        None
    );
    // First page with more
    let page1 = PaginationMeta {
        total: 234,
        limit: 50,
        offset: 0,
        has_more: true,
    };
    assert_eq!(
        format_pagination_footer(50, &page1).as_deref(),
        Some("Showing 1-50 of 234 (pass --offset 50 for next page)")
    );
    // Final page
    let last_page = PaginationMeta {
        total: 234,
        limit: 50,
        offset: 200,
        has_more: false,
    };
    assert_eq!(
        format_pagination_footer(34, &last_page).as_deref(),
        Some("Showing 201-234 of 234")
    );
    // Offset past end
    let past_end = PaginationMeta {
        total: 234,
        limit: 50,
        offset: 300,
        has_more: false,
    };
    assert_eq!(
        format_pagination_footer(0, &past_end).as_deref(),
        Some("Showing 0 of 234 (offset 300)")
    );

    print_pagination_footer(50, Some(&page1));
    print_pagination_footer(10, None);
}

#[test]
fn sanitize_terminal_text_strips_ansi_csi_osc_dcs_and_control_sequences() {
    use super::sanitize_terminal_text;

    let osc_bel = "hello \x1b]52;c;cHduZWQ=\x07world";
    assert_eq!(sanitize_terminal_text(osc_bel), "hello world");

    let osc_st = "prefix\x1b]0;Evil Title\x1b\\suffix";
    assert_eq!(sanitize_terminal_text(osc_st), "prefixsuffix");

    let csi = "\x1b[31mERROR\x1b[0m \x1b[2J\x1b[Hok";
    assert_eq!(sanitize_terminal_text(csi), "ERROR ok");

    let c1 = "safe\u{009d}0;title\u{009c}\u{009b}31mtext\r\x07\x08\x7f\tline\nnext";
    assert_eq!(sanitize_terminal_text(c1), "safetext\tline\nnext");
}
