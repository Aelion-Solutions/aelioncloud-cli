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

    not_implemented(
        context,
        "console attach",
        serde_json::json!({ "id": trimmed }),
    )
}

#[cfg(test)]
#[path = "console.tests.rs"]
mod tests;
