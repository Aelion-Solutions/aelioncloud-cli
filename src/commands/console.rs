use crate::cli::CommandContext;
use crate::error::Result;
use crate::utils::not_implemented;

pub async fn attach(context: &CommandContext, id: &str) -> Result<()> {
    not_implemented(context, "console attach", serde_json::json!({ "id": id }))
}
