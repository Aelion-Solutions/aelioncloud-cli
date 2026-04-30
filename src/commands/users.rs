use crate::cli::CommandContext;
use crate::error::Result;
use crate::utils::not_implemented;

pub async fn list(context: &CommandContext) -> Result<()> {
    not_implemented(context, "users list", serde_json::json!({}))
}

pub async fn get(context: &CommandContext, id: &str) -> Result<()> {
    not_implemented(context, "users get", serde_json::json!({ "id": id }))
}
