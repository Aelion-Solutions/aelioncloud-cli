use colored::Colorize;
use thiserror::Error;

#[derive(Error, Debug)]
pub enum CliError {
    #[error("{} {}", "error".red().bold(), .0)]
    Api(String),

    #[error("{} {}", "error".red().bold(), .0)]
    Auth(String),

    #[error("{} {}", "error".red().bold(), .0)]
    Config(String),

    #[error("{} {}", "error".red().bold(), .0)]
    Network(String),

    #[error("{} {}", "error".red().bold(), .0)]
    Json(String),

    #[error("{} {}", "warn".yellow().bold(), .0)]
    NotImplemented(String),
}

impl From<reqwest::Error> for CliError {
    fn from(err: reqwest::Error) -> Self {
        if err.is_connect() {
            CliError::Network(
                "Unable to connect to the server. Please check your connection and host configuration.".to_string()
            )
        } else if err.is_status() {
            if let Some(status) = err.status() {
                if status == 401 {
                    CliError::Auth(
                        "Authentication failed. Please run 'aelion login' to log in again."
                            .to_string(),
                    )
                } else {
                    CliError::Api(format!("API Error: {}", status))
                }
            } else {
                CliError::Api(format!("API Error: {}", err))
            }
        } else {
            CliError::Network(format!("Network Error: {}", err))
        }
    }
}

impl From<serde_json::Error> for CliError {
    fn from(err: serde_json::Error) -> Self {
        CliError::Json(format!("JSON Error: {}", err))
    }
}

impl From<std::io::Error> for CliError {
    fn from(err: std::io::Error) -> Self {
        CliError::Config(format!("IO Error: {}", err))
    }
}

pub type Result<T> = std::result::Result<T, CliError>;

#[cfg(test)]
#[path = "error.tests.rs"]
mod tests;
