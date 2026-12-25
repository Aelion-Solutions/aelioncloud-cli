use super::attach;
use crate::cli::{CommandContext, GlobalArgs};
use crate::commands::test_support::init_test_output;
use crate::error::CliError;
use tempfile::tempdir;

fn make_context(json: bool) -> CommandContext {
    let dir = tempdir().unwrap();
    CommandContext::new(GlobalArgs {
        host: Some("http://127.0.0.1:3001".to_string()),
        config: Some(dir.path().join("config.json")),
        json,
        quiet: true,
        no_color: true,
        ..Default::default()
    })
}

#[tokio::test]
async fn attach_returns_not_implemented_in_json_and_human_modes() {
    init_test_output();

    for json in [true, false] {
        let ctx = make_context(json);
        let err = attach(&ctx, "srv_1").await.unwrap_err();
        match err {
            CliError::NotImplemented(msg) => {
                assert!(msg.contains("console attach"), "unexpected message: {msg}");
            }
            other => panic!("expected NotImplemented, got {other:?}"),
        }
    }
}

#[tokio::test]
async fn attach_trims_valid_id_before_returning_not_implemented() {
    init_test_output();

    let ctx = make_context(true);
    let err = attach(&ctx, "  srv_42  ").await.unwrap_err();
    assert!(matches!(err, CliError::NotImplemented(_)));
}

#[tokio::test]
async fn attach_rejects_empty_traversal_and_control_char_ids() {
    init_test_output();

    let ctx = make_context(true);
    for invalid in ["", "   ", ".", "..", "srv\n1", "srv\r1", "srv\0null"] {
        let err = attach(&ctx, invalid).await.unwrap_err();
        assert!(
            matches!(err, CliError::Config(_)),
            "expected Config error for {invalid:?}, got {err:?}"
        );
    }
}
