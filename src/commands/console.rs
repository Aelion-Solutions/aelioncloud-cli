use crate::cli::CommandContext;
use crate::error::{CliError, Result};
use crate::utils::not_implemented;

pub async fn attach(context: &CommandContext, id: &str) -> Result<()> {
    let trimmed = id.trim();
    if trimmed.is_empty() {
        return Err(CliError::Config("Server ID cannot be empty".to_string()));
    }
    if trimmed == "." || trimmed == ".." || trimmed.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return Err(CliError::Config("Server ID is invalid".to_string()));
    }

    let send_hint = format!("aecli servers command {} <command>", trimmed);
    let logs_hint = format!("aecli logs server {} --lines 100", trimmed);
    let message = format!(
        "console attach is not yet implemented for interactive streaming. Use '{}' to run a command, '{}' to view recent logs, or open the server console in the web panel.",
        send_hint, logs_hint
    );

    not_implemented(
        context,
        "console attach",
        serde_json::json!({
            "id": trimmed,
            "streamingSupported": false,
            "alternatives": [send_hint, logs_hint],
            "message": message,
        }),
        Some(&message),
    )
}

#[cfg(test)]
#[path = "console.tests.rs"]
mod tests;
