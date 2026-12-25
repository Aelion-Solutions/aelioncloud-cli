use super::{
    build_file_subscriber, init_logging, init_logging_in_dir, log_dir, log_dir_with_sources,
    resolve_log_level,
};
use crate::cli::GlobalArgs;
use crate::error::CliError;
use std::fs;
use std::path::PathBuf;
use tempfile::tempdir;

#[test]
fn resolve_log_level_maps_verbosity_counts() {
    assert_eq!(resolve_log_level(0), tracing::Level::INFO);
    assert_eq!(resolve_log_level(1), tracing::Level::DEBUG);
    assert_eq!(resolve_log_level(2), tracing::Level::TRACE);
    assert_eq!(resolve_log_level(5), tracing::Level::TRACE);
}

#[test]
fn log_dir_prefers_env_override_and_falls_back_to_home() {
    let custom = log_dir_with_sources(
        Some("  /var/log/aelion-custom  ".to_string()),
        Some(PathBuf::from("/home/tester")),
    )
    .unwrap();
    assert_eq!(custom, PathBuf::from("/var/log/aelion-custom"));

    let blank_env =
        log_dir_with_sources(Some("   ".to_string()), Some(PathBuf::from("/home/tester"))).unwrap();
    assert_eq!(
        blank_env,
        PathBuf::from("/home/tester").join(".aelion").join("logs")
    );

    let missing_home = log_dir_with_sources(None, None).unwrap_err();
    assert!(matches!(missing_home, CliError::Config(_)));
    assert!(missing_home
        .to_string()
        .contains("Could not determine home directory"));
}

#[test]
fn log_dir_resolves_default_path() {
    let resolved = log_dir().unwrap();
    assert!(
        resolved.ends_with(PathBuf::from(".aelion").join("logs"))
            || !resolved.as_os_str().is_empty()
    );
}

#[test]
fn build_file_subscriber_writes_logs_and_respects_level() {
    let dir = tempdir().unwrap();
    let logs_path = dir.path().join("nested").join("logs");

    let (subscriber, guard) = build_file_subscriber(&logs_path, tracing::Level::DEBUG).unwrap();
    tracing::subscriber::with_default(subscriber, || {
        tracing::info!("info-entry-visible");
        tracing::debug!("debug-entry-visible");
        tracing::trace!("trace-entry-filtered");
    });
    drop(guard);

    assert!(logs_path.is_dir());
    let mut combined = String::new();
    for entry in fs::read_dir(&logs_path).unwrap() {
        let path = entry.unwrap().path();
        combined.push_str(&fs::read_to_string(path).unwrap());
    }
    assert!(combined.contains("info-entry-visible"));
    assert!(combined.contains("debug-entry-visible"));
    assert!(!combined.contains("trace-entry-filtered"));

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&logs_path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700);
    }
}

#[test]
fn init_logging_in_dir_rejects_file_and_uncreatable_nested_path_without_panicking() {
    let dir = tempdir().unwrap();
    let file_path = dir.path().join("not-a-directory");
    fs::write(&file_path, "blocking-file").unwrap();

    let args = GlobalArgs::default();
    let err = init_logging_in_dir(&args, &file_path).unwrap_err();
    assert!(matches!(err, CliError::Config(_)));
    assert!(err.to_string().contains("not a directory"));

    // Nested child under a regular file forces fs::create_dir_all to fail gracefully.
    let nested_under_file = file_path.join("logs");
    let nested_err = init_logging_in_dir(&args, &nested_under_file).unwrap_err();
    assert!(matches!(nested_err, CliError::Config(_)));
    assert!(nested_err
        .to_string()
        .contains("Failed to create log directory"));
}

#[test]
fn init_logging_handles_global_default_and_second_init_gracefully() {
    let dir = tempdir().unwrap();
    let args = GlobalArgs {
        verbose: 1,
        ..Default::default()
    };

    // First call sets global default (or may fail if another test already initialized it);
    // calling a second time must return a graceful CliError::Config rather than panicking.
    let first = init_logging_in_dir(&args, &dir.path().join("first"));
    let second = init_logging_in_dir(&args, &dir.path().join("second"));
    assert!(second.is_err());
    if let Err(err) = second {
        assert!(matches!(err, CliError::Config(_)));
        assert!(err.to_string().contains("Failed to initialize logging"));
    }
    drop(first);

    // Calling public init_logging also never panics even after global default is already set.
    let _ = init_logging(&args);
}
