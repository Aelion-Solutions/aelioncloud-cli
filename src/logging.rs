use crate::cli::GlobalArgs;
use crate::error::{CliError, Result};
use std::fs;
use std::path::{Path, PathBuf};
use tracing_appender::non_blocking::WorkerGuard;
use tracing_appender::rolling::{RollingFileAppender, Rotation};
use tracing_subscriber::fmt;

pub fn resolve_log_level(verbose: u8) -> tracing::Level {
    match verbose {
        0 => tracing::Level::INFO,
        1 => tracing::Level::DEBUG,
        _ => tracing::Level::TRACE,
    }
}

pub fn init_logging(args: &GlobalArgs) -> Result<WorkerGuard> {
    let log_dir = log_dir()?;
    init_logging_in_dir(args, &log_dir)
}

pub fn init_logging_in_dir(args: &GlobalArgs, log_dir: &Path) -> Result<WorkerGuard> {
    let max_level = resolve_log_level(args.verbose);
    let (subscriber, guard) = build_file_subscriber(log_dir, max_level)?;

    tracing::subscriber::set_global_default(subscriber)
        .map_err(|err| CliError::Config(format!("Failed to initialize logging: {}", err)))?;

    tracing::debug!(log_dir = %log_dir.display(), ?max_level, "logging initialized");

    Ok(guard)
}

fn log_io_error(context: &str, log_dir: &Path, err: impl std::fmt::Display) -> CliError {
    CliError::Config(format!("{} '{}': {}", context, log_dir.display(), err))
}

pub(crate) fn build_file_subscriber(
    log_dir: &Path,
    max_level: tracing::Level,
) -> Result<(impl tracing::Subscriber + Send + Sync, WorkerGuard)> {
    prepare_log_dir(log_dir)?;

    let file_appender = RollingFileAppender::builder()
        .rotation(Rotation::DAILY)
        .filename_prefix("aelion.log")
        .build(log_dir)
        .map_err(|err| log_io_error("Failed to initialize log file in", log_dir, err))?;
    harden_log_file_permissions(log_dir)?;
    let (writer, guard) = tracing_appender::non_blocking(file_appender);

    let subscriber = fmt()
        .with_writer(writer)
        .with_ansi(false)
        .with_max_level(max_level)
        .with_target(false)
        .with_thread_ids(false)
        .with_thread_names(false)
        .finish();

    Ok((subscriber, guard))
}

fn prepare_log_dir(log_dir: &Path) -> Result<()> {
    if log_dir.exists() && !log_dir.is_dir() {
        return Err(CliError::Config(format!(
            "Log directory path '{}' exists and is not a directory",
            log_dir.display()
        )));
    }

    fs::create_dir_all(log_dir)
        .map_err(|err| log_io_error("Failed to create log directory", log_dir, err))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(log_dir, fs::Permissions::from_mode(0o700)).map_err(|err| {
            log_io_error("Failed to secure log directory permissions", log_dir, err)
        })?;
    }

    Ok(())
}

fn harden_log_file_permissions(log_dir: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for entry in fs::read_dir(log_dir)
            .map_err(|err| log_io_error("Failed to inspect log directory", log_dir, err))?
        {
            let entry =
                entry.map_err(|err| log_io_error("Failed to read log entry in", log_dir, err))?;
            let path = entry.path();
            let name = entry.file_name();
            if name.to_string_lossy().starts_with("aelion.log") {
                let meta = fs::symlink_metadata(&path)
                    .map_err(|err| log_io_error("Failed to stat log file", &path, err))?;
                if meta.is_file() {
                    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).map_err(
                        |err| log_io_error("Failed to secure log file permissions", &path, err),
                    )?;
                }
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = log_dir;
    }
    Ok(())
}

pub fn log_dir() -> Result<PathBuf> {
    log_dir_with_sources(std::env::var("AELION_LOG_DIR").ok(), dirs::home_dir())
}

pub(crate) fn log_dir_with_sources(
    env_override: Option<String>,
    home_dir: Option<PathBuf>,
) -> Result<PathBuf> {
    if let Some(custom) = env_override {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            return Ok(PathBuf::from(trimmed));
        }
    }

    let home_dir = home_dir
        .ok_or_else(|| CliError::Config("Could not determine home directory".to_string()))?;
    Ok(home_dir.join(".aelion").join("logs"))
}

#[cfg(test)]
#[path = "logging.tests.rs"]
mod tests;
