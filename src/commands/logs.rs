use crate::cli::CommandContext;
use crate::error::Result;
use crate::utils::not_implemented;

pub async fn server(context: &CommandContext, id: &str, lines: usize, follow: bool) -> Result<()> {
    not_implemented(
        context,
        "logs server",
        serde_json::json!({
            "id": id,
            "lines": lines,
            "follow": follow,
        }),
    )
}

pub async fn system(context: &CommandContext, lines: usize, follow: bool) -> Result<()> {
    not_implemented(
        context,
        "logs system",
        serde_json::json!({
            "lines": lines,
            "follow": follow,
        }),
    )
}
