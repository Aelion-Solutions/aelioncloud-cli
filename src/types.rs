mod api_error_envelope {
    typify::import_types!(schema = "schemas/cli-sdk/CliApiErrorEnvelope.schema.json");
}

mod login_request {
    typify::import_types!(schema = "schemas/cli-sdk/CliLoginRequest.schema.json");
}

mod login_response {
    typify::import_types!(schema = "schemas/cli-sdk/CliLoginResponse.schema.json");
}

mod user {
    typify::import_types!(schema = "schemas/cli-sdk/CliUser.schema.json");
}

mod server {
    typify::import_types!(schema = "schemas/cli-sdk/CliServer.schema.json");
}

mod node {
    typify::import_types!(schema = "schemas/cli-sdk/CliNode.schema.json");
}

mod node_health {
    typify::import_types!(schema = "schemas/cli-sdk/CliNodeHealth.schema.json");
}

mod public_health {
    typify::import_types!(schema = "schemas/cli-sdk/CliPublicHealth.schema.json");
}

mod detailed_health {
    typify::import_types!(schema = "schemas/cli-sdk/CliDetailedHealth.schema.json");
}

pub use api_error_envelope::Root as ApiErrorEnvelope;
pub use detailed_health::Root as DetailedHealth;
pub use login_request::Root as LoginRequest;
pub use login_response::Root as LoginResponse;
pub use node::Root as Node;
pub use public_health::Root as PublicHealth;
pub use server::Root as Server;
pub use user::Root as User;

use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize, Serialize)]
pub struct SessionInfo {
    pub id: String,
    #[serde(rename = "deviceName")]
    pub device_name: Option<String>,
    #[serde(rename = "ipAddress")]
    pub ip_address: Option<String>,
    #[serde(rename = "lastUsedAt")]
    pub last_used_at: String,
    #[serde(rename = "createdAt")]
    pub created_at: String,
    #[serde(rename = "expiresAt")]
    pub expires_at: String,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct ApiKeyInfo {
    pub id: String,
    pub name: String,
    #[serde(rename = "keyPrefix")]
    pub key_prefix: String,
    pub permissions: Vec<String>,
    #[serde(rename = "expiresAt")]
    pub expires_at: Option<String>,
    #[serde(rename = "lastUsedAt")]
    pub last_used_at: Option<String>,
    #[serde(rename = "createdAt")]
    pub created_at: String,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct CreatedApiKeyInfo {
    pub id: String,
    pub name: String,
    pub key: String,
    #[serde(rename = "keyPrefix")]
    pub key_prefix: String,
    pub permissions: Vec<String>,
    #[serde(rename = "expiresAt")]
    pub expires_at: Option<String>,
    #[serde(rename = "lastUsedAt")]
    pub last_used_at: Option<String>,
    #[serde(rename = "createdAt")]
    pub created_at: String,
}

#[derive(Debug, Serialize)]
pub struct CreateApiKeyRequest {
    pub name: String,
    pub permissions: Vec<String>,
    #[serde(rename = "expiresAt")]
    pub expires_at: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct SystemLogList {
    pub logs: Vec<SystemLogEntry>,
    pub total: usize,
    pub limit: usize,
    pub offset: usize,
    #[serde(rename = "hasMore")]
    pub has_more: bool,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct SystemLogEntry {
    pub id: String,
    pub source: String,
    pub level: String,
    pub message: String,
    pub context: Option<serde_json::Value>,
    #[serde(rename = "stackTrace", alias = "stack")]
    pub stack_trace: Option<String>,
    #[serde(rename = "nodeId")]
    pub node_id: Option<String>,
    #[serde(rename = "serverId")]
    pub server_id: Option<String>,
    #[serde(rename = "userId")]
    pub user_id: Option<String>,
    #[serde(rename = "sessionId")]
    pub session_id: Option<String>,
    pub timestamp: String,
}

