use colored::Colorize;
use thiserror::Error;

#[derive(Error, Debug)]
pub enum CliError {
    #[error("{} {}", "✗".red(), .0)]
    Api(String),

    #[error("{} {}", "✗".red(), .0)]
    Auth(String),

    #[error("{} {}", "✗".red(), .0)]
    Config(String),

    #[error("{} {}", "✗".red(), .0)]
    Network(String),

    #[error("{} {}", "✗".red(), .0)]
    General(String),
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
                        "Authentication failed. Please run 'aelion login' to log in again.".to_string()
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
        CliError::Config(format!("JSON Error: {}", err))
    }
}

impl From<std::io::Error> for CliError {
    fn from(err: std::io::Error) -> Self {
        CliError::Config(format!("IO Error: {}", err))
    }
}

pub type Result<T> = std::result::Result<T, CliError>;
