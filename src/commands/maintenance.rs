use crate::cli::CommandContext;
use crate::error::Result;
use crate::utils::not_implemented;

pub async fn jobs(context: &CommandContext) -> Result<()> {
    not_implemented(context, "maintenance jobs", serde_json::json!({}))
}

pub async fn cleanup(context: &CommandContext) -> Result<()> {
    not_implemented(context, "maintenance cleanup", serde_json::json!({}))
}
