use crate::cli::GlobalArgs;
use crate::error::{CliError, Result};
use std::fs;
use std::path::PathBuf;
use tracing_appender::non_blocking::WorkerGuard;
use tracing_subscriber::fmt;

pub fn init_logging(args: &GlobalArgs) -> Result<WorkerGuard> {
    let log_dir = log_dir()?;
    fs::create_dir_all(&log_dir)?;

    let file_appender = tracing_appender::rolling::daily(&log_dir, "aelion.log");
    let (writer, guard) = tracing_appender::non_blocking(file_appender);

    let max_level = match args.verbose {
        0 => tracing::Level::INFO,
        1 => tracing::Level::DEBUG,
        _ => tracing::Level::TRACE,
    };

    let subscriber = fmt()
        .with_writer(writer)
        .with_ansi(false)
        .with_max_level(max_level)
        .with_target(false)
        .with_thread_ids(false)
        .with_thread_names(false)
        .finish();

    tracing::subscriber::set_global_default(subscriber)
        .map_err(|err| CliError::Config(format!("Failed to initialize logging: {}", err)))?;

    tracing::debug!(log_dir = %log_dir.display(), ?max_level, "logging initialized");

    Ok(guard)
}

pub fn log_dir() -> Result<PathBuf> {
    let home_dir = dirs::home_dir()
        .ok_or_else(|| CliError::Config("Could not determine home directory".to_string()))?;
    Ok(home_dir.join(".aelion").join("logs"))
}
