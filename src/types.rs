mod api_error_envelope {
    typify::import_types!(schema = "schemas/cli-sdk/CliApiErrorEnvelope.schema.json");
}

mod login_request {
    typify::import_types!(schema = "schemas/cli-sdk/CliLoginRequest.schema.json");
}

mod public_health {
    typify::import_types!(schema = "schemas/cli-sdk/CliPublicHealth.schema.json");
}

pub use api_error_envelope::Root as ApiErrorEnvelope;
pub use login_request::Root as LoginRequest;
pub use public_health::Root as PublicHealth;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fmt;

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct RoleDetails {
    pub id: String,
    pub slug: String,
    pub name: String,
    pub color: Option<String>,
    pub hierarchy: Option<f64>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct User {
    pub id: String,
    pub username: String,
    pub email: Option<String>,
    #[serde(rename = "firstName")]
    pub first_name: Option<String>,
    #[serde(rename = "lastName")]
    pub last_name: Option<String>,
    #[serde(rename = "avatarUrl")]
    pub avatar_url: Option<String>,
    pub role: Option<String>,
    #[serde(rename = "roleDetails")]
    pub role_details: Option<RoleDetails>,
    #[serde(default)]
    pub permissions: Vec<String>,
    #[serde(rename = "createdAt")]
    pub created_at: Option<String>,
    #[serde(rename = "updatedAt")]
    pub updated_at: Option<String>,
    #[serde(rename = "lastLogin")]
    pub last_login: Option<String>,
    #[serde(rename = "isActive")]
    pub is_active: Option<bool>,
    #[serde(rename = "twoFactorEnabled")]
    pub two_factor_enabled: Option<bool>,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct LoginResponse {
    #[serde(default, rename = "accessToken")]
    pub access_token: String,
    #[serde(rename = "refreshToken")]
    pub refresh_token: Option<String>,
    #[serde(rename = "expiresAt")]
    pub expires_at: Option<String>,
    #[serde(rename = "refreshExpiresAt")]
    pub refresh_expires_at: Option<String>,
    pub user: Option<User>,
    #[serde(rename = "requiresTwoFactor")]
    pub requires_two_factor: Option<bool>,
    #[serde(rename = "requiresTwoFactorSetup")]
    pub requires_two_factor_setup: Option<bool>,
    #[serde(rename = "twoFactorToken")]
    pub two_factor_token: Option<String>,
    #[serde(rename = "recoveryKey")]
    pub recovery_key: Option<String>,
}

impl fmt::Debug for LoginResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LoginResponse")
            .field(
                "access_token",
                &if self.access_token.is_empty() {
                    ""
                } else {
                    "[REDACTED]"
                },
            )
            .field(
                "refresh_token",
                &self.refresh_token.as_ref().map(|_| "[REDACTED]"),
            )
            .field("expires_at", &self.expires_at)
            .field("refresh_expires_at", &self.refresh_expires_at)
            .field("user", &self.user)
            .field("requires_two_factor", &self.requires_two_factor)
            .field("requires_two_factor_setup", &self.requires_two_factor_setup)
            .field(
                "two_factor_token",
                &self.two_factor_token.as_ref().map(|_| "[REDACTED]"),
            )
            .field(
                "recovery_key",
                &self.recovery_key.as_ref().map(|_| "[REDACTED]"),
            )
            .finish()
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ServerGroupRef {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Server {
    pub id: String,
    pub name: String,
    #[serde(rename = "groupId")]
    pub group_id: Option<String>,
    pub group: Option<ServerGroupRef>,
    #[serde(rename = "nodeId")]
    pub node_id: Option<String>,
    #[serde(default, rename = "type")]
    pub type_: String,
    pub software: Option<String>,
    pub version: Option<String>,
    #[serde(rename = "customJarUrl")]
    pub custom_jar_url: Option<String>,
    #[serde(rename = "proxyMode")]
    pub proxy_mode: Option<bool>,
    pub status: String,
    #[serde(rename = "liveStatus")]
    pub live_status: Option<String>,
    #[serde(rename = "lastError")]
    pub last_error: Option<String>,
    #[serde(rename = "managementType")]
    pub management_type: Option<String>,
    #[serde(rename = "currentPlayers")]
    pub current_players: Option<f64>,
    #[serde(rename = "maxPlayers")]
    pub max_players: Option<f64>,
    pub memory: Option<f64>,
    pub disk: Option<f64>,
    pub cores: Option<f64>,
    pub port: Option<f64>,
    #[serde(rename = "templateId")]
    pub template_id: Option<String>,
    #[serde(rename = "javaPath")]
    pub java_path: Option<String>,
    #[serde(default, rename = "jvmArgs")]
    pub jvm_args: Vec<String>,
    #[serde(default, rename = "serverArgs")]
    pub server_args: Vec<String>,
    pub environment: Option<Value>,
    #[serde(rename = "autoStart")]
    pub auto_start: Option<bool>,
    #[serde(rename = "autoStartOnBoot")]
    pub auto_start_on_boot: Option<bool>,
    #[serde(rename = "restartOnCrash")]
    pub restart_on_crash: Option<bool>,
    #[serde(rename = "maxRestarts")]
    pub max_restarts: Option<f64>,
    #[serde(rename = "startedAt")]
    pub started_at: Option<String>,
    #[serde(rename = "stoppedAt")]
    pub stopped_at: Option<String>,
    #[serde(rename = "createdAt")]
    pub created_at: String,
    #[serde(rename = "updatedAt")]
    pub updated_at: Option<String>,
}

impl Server {
    pub fn effective_status(&self) -> &str {
        self.live_status.as_deref().unwrap_or(&self.status)
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct CreateServerRequest {
    pub name: String,
    #[serde(rename = "nodeId", skip_serializing_if = "Option::is_none")]
    pub node_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub software: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub port: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disk: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cores: Option<f64>,
    #[serde(rename = "maxPlayers", skip_serializing_if = "Option::is_none")]
    pub max_players: Option<i32>,
    #[serde(rename = "templateId", skip_serializing_if = "Option::is_none")]
    pub template_id: Option<String>,
    #[serde(rename = "proxyMode", skip_serializing_if = "Option::is_none")]
    pub proxy_mode: Option<bool>,
    #[serde(rename = "javaPath", skip_serializing_if = "Option::is_none")]
    pub java_path: Option<String>,
    #[serde(rename = "jvmArgs", skip_serializing_if = "Vec::is_empty")]
    pub jvm_args: Vec<String>,
    #[serde(rename = "serverArgs", skip_serializing_if = "Vec::is_empty")]
    pub server_args: Vec<String>,
    #[serde(rename = "autoStart", skip_serializing_if = "Option::is_none")]
    pub auto_start: Option<bool>,
    #[serde(rename = "autoStartOnBoot", skip_serializing_if = "Option::is_none")]
    pub auto_start_on_boot: Option<bool>,
    #[serde(rename = "restartOnCrash", skip_serializing_if = "Option::is_none")]
    pub restart_on_crash: Option<bool>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ConsoleCommandRequest {
    #[serde(rename = "serverId")]
    pub server_id: String,
    pub command: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ConsoleCommandResult {
    #[serde(default)]
    pub success: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ProxyRelation {
    pub id: String,
    #[serde(rename = "parentId")]
    pub parent_id: String,
    #[serde(rename = "childId")]
    pub child_id: String,
    pub role: String,
    #[serde(rename = "configName")]
    pub config_name: Option<String>,
    #[serde(default, rename = "registryName")]
    pub registry_name: String,
    #[serde(rename = "addressOverride")]
    pub address_override: Option<String>,
    #[serde(default)]
    pub address: String,
    #[serde(default, rename = "childName")]
    pub child_name: String,
    #[serde(default, rename = "childStatus")]
    pub child_status: String,
    #[serde(default, rename = "parentName")]
    pub parent_name: String,
    #[serde(default, rename = "createdAt")]
    pub created_at: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ProxyRelationEdge {
    #[serde(rename = "parentId")]
    pub parent_id: String,
    #[serde(rename = "childId")]
    pub child_id: String,
    #[serde(default, rename = "parentName")]
    pub parent_name: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ProxyChildrenResponse {
    #[serde(default)]
    pub children: Vec<ProxyRelation>,
    #[serde(default, rename = "occupiedBackends")]
    pub occupied_backends: Vec<ProxyRelationEdge>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ProxySyncResult {
    #[serde(default)]
    pub count: i64,
    #[serde(default, rename = "activeCount")]
    pub active_count: i64,
    #[serde(default, rename = "aeroApplied")]
    pub aero_applied: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct AttachProxyChildRequest {
    #[serde(rename = "childId")]
    pub child_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    #[serde(rename = "configName", skip_serializing_if = "Option::is_none")]
    pub config_name: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct NodeResources {
    pub cpu: Option<f64>,
    #[serde(rename = "cpuCores")]
    pub cpu_cores: Option<f64>,
    pub memory: Option<f64>,
    pub disk: Option<f64>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct NodeAllocatedResources {
    pub cpu: Option<f64>,
    pub memory: Option<f64>,
    pub disk: Option<f64>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Node {
    pub id: String,
    pub name: String,
    pub hostname: Option<String>,
    pub status: Option<String>,
    #[serde(rename = "liveStatus")]
    pub live_status: Option<String>,
    #[serde(rename = "isDraining")]
    pub is_draining: Option<bool>,
    #[serde(rename = "drainReason")]
    pub drain_reason: Option<String>,
    pub location: Option<String>,
    pub port: Option<f64>,
    #[serde(default)]
    pub tags: Vec<Value>,
    pub resources: Option<NodeResources>,
    #[serde(rename = "allocatedResources")]
    pub allocated_resources: Option<NodeAllocatedResources>,
    #[serde(rename = "isConnected")]
    pub is_connected: Option<bool>,
    #[serde(rename = "isRegistered")]
    pub is_registered: Option<bool>,
    #[serde(rename = "heartbeatCount")]
    pub heartbeat_count: Option<f64>,
    #[serde(rename = "missedHeartbeats")]
    pub missed_heartbeats: Option<f64>,
    #[serde(rename = "lastHeartbeat")]
    pub last_heartbeat: Option<String>,
    #[serde(rename = "portRangeStart")]
    pub port_range_start: Option<f64>,
    #[serde(rename = "portRangeEnd")]
    pub port_range_end: Option<f64>,
    #[serde(rename = "maxAllocatableRam")]
    pub max_allocatable_ram: Option<f64>,
    #[serde(rename = "maxAllocatableDisk")]
    pub max_allocatable_disk: Option<f64>,
    #[serde(rename = "maxAllocatableCores")]
    pub max_allocatable_cores: Option<f64>,
    #[serde(rename = "reservedRam")]
    pub reserved_ram: Option<f64>,
    #[serde(rename = "reservedDisk")]
    pub reserved_disk: Option<f64>,
    #[serde(rename = "reservedCores")]
    pub reserved_cores: Option<f64>,
    #[serde(rename = "createdAt")]
    pub created_at: String,
    #[serde(rename = "updatedAt")]
    pub updated_at: Option<String>,
}

impl Node {
    pub fn effective_status(&self) -> &str {
        if let Some(live) = self.live_status.as_deref() {
            if !live.is_empty() {
                return live;
            }
        }
        if let Some(status) = self.status.as_deref() {
            if !status.is_empty() {
                return status;
            }
        }
        if self.is_connected.unwrap_or(false) {
            "online"
        } else {
            "offline"
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct CreateNodeResources {
    pub memory: i64,
    pub disk: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct CreateNodeRequest {
    pub name: String,
    pub hostname: String,
    pub resources: CreateNodeResources,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub location: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct NodeRegistrationToken {
    pub token: String,
    #[serde(rename = "expiresAt")]
    pub expires_at: Option<String>,
    pub instructions: Option<String>,
}

impl fmt::Debug for NodeRegistrationToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NodeRegistrationToken")
            .field(
                "token",
                &if self.token.is_empty() {
                    ""
                } else {
                    "[REDACTED]"
                },
            )
            .field("expires_at", &self.expires_at)
            .field("instructions", &self.instructions)
            .finish()
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct NodeConnectionEntry {
    #[serde(rename = "nodeId")]
    pub node_id: String,
    #[serde(rename = "lastHeartbeat")]
    pub last_heartbeat: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct NodeConnectionsStatus {
    #[serde(default, rename = "connectedNodeIds")]
    pub connected_node_ids: Vec<String>,
    #[serde(default)]
    pub connections: Vec<NodeConnectionEntry>,
    #[serde(default, rename = "totalConnected")]
    pub total_connected: usize,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct DaemonHealthResult {
    #[serde(default)]
    pub healthy: bool,
    #[serde(default)]
    pub checks: Value,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, Value>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct DetailedHealthDatabase {
    pub connected: Option<bool>,
    #[serde(rename = "responseTime")]
    pub response_time: Option<f64>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct DetailedHealthIssue {
    pub severity: Option<String>,
    pub message: Option<String>,
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct DetailedHealth {
    pub status: String,
    pub uptime: Option<f64>,
    pub version: Option<String>,
    #[serde(rename = "nodeVersion")]
    pub node_version: Option<String>,
    pub database: Option<DetailedHealthDatabase>,
    #[serde(rename = "connectedNodes")]
    pub connected_nodes: Option<f64>,
    #[serde(rename = "totalNodes")]
    pub total_nodes: Option<f64>,
    #[serde(rename = "activeServers")]
    pub active_servers: Option<f64>,
    #[serde(rename = "totalServers")]
    pub total_servers: Option<f64>,
    #[serde(rename = "statusIssues")]
    pub status_issues: Option<Vec<DetailedHealthIssue>>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct TemplateUsageCount {
    #[serde(default)]
    pub servers: i64,
    #[serde(default)]
    pub groups: i64,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct TemplateNodeSync {
    #[serde(rename = "nodeId")]
    pub node_id: String,
    #[serde(default, rename = "nodeName")]
    pub node_name: String,
    #[serde(default)]
    pub status: String,
    #[serde(rename = "syncedAt")]
    pub synced_at: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Template {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    #[serde(rename = "serverSoftware")]
    pub server_software: Option<String>,
    #[serde(rename = "minecraftVersion")]
    pub minecraft_version: Option<String>,
    pub category: Option<String>,
    #[serde(default, rename = "type")]
    pub type_: String,
    pub version: Option<String>,
    #[serde(rename = "entryPointJar")]
    pub entry_point_jar: Option<String>,
    #[serde(default, rename = "totalSize")]
    pub total_size: i64,
    #[serde(default, rename = "fileCount")]
    pub file_count: i64,
    pub checksum: Option<String>,
    #[serde(default)]
    pub revision: i64,
    #[serde(default, rename = "createdAt")]
    pub created_at: String,
    #[serde(rename = "updatedAt")]
    pub updated_at: Option<String>,
    #[serde(rename = "usageCount")]
    pub usage_count: Option<TemplateUsageCount>,
    #[serde(default, rename = "nodeSync")]
    pub node_sync: Vec<TemplateNodeSync>,
    #[serde(default, rename = "allowedNodeIds")]
    pub allowed_node_ids: Vec<String>,
    #[serde(rename = "defaultConfig")]
    pub default_config: Option<Value>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct TemplateFileMeta {
    pub path: String,
    #[serde(default)]
    pub size: i64,
    #[serde(default)]
    pub checksum: String,
    #[serde(default, rename = "uploadedAt")]
    pub uploaded_at: String,
    #[serde(default, rename = "isDirectory")]
    pub is_directory: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct TemplateFilesResult {
    #[serde(default, rename = "uploadedCount")]
    pub uploaded_count: i64,
    #[serde(default)]
    pub files: Vec<TemplateFileMeta>,
    #[serde(default, rename = "totalSize")]
    pub total_size: i64,
    #[serde(default, rename = "fileCount")]
    pub file_count: i64,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct TemplateSyncResult {
    #[serde(rename = "jobId")]
    pub job_id: String,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct GroupScalingConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default, rename = "minInstances")]
    pub min_instances: i32,
    #[serde(default, rename = "maxInstances")]
    pub max_instances: i32,
    #[serde(default, rename = "minNonEmpty")]
    pub min_non_empty: i32,
    #[serde(
        rename = "targetPlayersPerServer",
        skip_serializing_if = "Option::is_none"
    )]
    pub target_players_per_server: Option<i32>,
    #[serde(rename = "scalingMetric", skip_serializing_if = "Option::is_none")]
    pub scaling_metric: Option<String>,
    #[serde(rename = "scaleUpThreshold", skip_serializing_if = "Option::is_none")]
    pub scale_up_threshold: Option<i32>,
    #[serde(rename = "scaleDownThreshold", skip_serializing_if = "Option::is_none")]
    pub scale_down_threshold: Option<i32>,
    #[serde(rename = "evaluationPeriod", skip_serializing_if = "Option::is_none")]
    pub evaluation_period: Option<i32>,
    #[serde(rename = "cooldownPeriod", skip_serializing_if = "Option::is_none")]
    pub cooldown_period: Option<i32>,
    #[serde(rename = "scaleUpIncrement", skip_serializing_if = "Option::is_none")]
    pub scale_up_increment: Option<i32>,
    #[serde(rename = "scaleDownIncrement", skip_serializing_if = "Option::is_none")]
    pub scale_down_increment: Option<i32>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct GroupNodeSelector {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(
        default,
        rename = "excludeNodes",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub exclude_nodes: Vec<String>,
    #[serde(
        default,
        rename = "preferredNodes",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub preferred_nodes: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct GroupTemplateRef {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub revision: i32,
    #[serde(default, rename = "fileCount")]
    pub file_count: i32,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ServerGroup {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    #[serde(default, rename = "type")]
    pub type_: String,
    #[serde(default, rename = "templateId")]
    pub template_id: String,
    pub template: Option<GroupTemplateRef>,
    #[serde(default)]
    pub scaling: GroupScalingConfig,
    #[serde(default, rename = "serverConfig")]
    pub server_config: Value,
    #[serde(rename = "nodeSelector")]
    pub node_selector: Option<GroupNodeSelector>,
    #[serde(default, rename = "playerDistribution")]
    pub player_distribution: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub servers: Vec<String>,
    #[serde(default)]
    pub mode: String,
    #[serde(default, rename = "createdAt")]
    pub created_at: String,
    #[serde(rename = "updatedAt")]
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ServerFileEntry {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub path: String,
    #[serde(default, rename = "type")]
    pub type_: String,
    #[serde(default)]
    pub size: i64,
    pub modified: Option<String>,
    pub permissions: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct FileContentResponse {
    pub path: Option<String>,
    #[serde(default)]
    pub content: String,
    pub encoding: Option<String>,
    pub size: Option<i64>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct SetupStatus {
    #[serde(rename = "setupRequired")]
    pub setup_required: bool,
    #[serde(rename = "adminExists")]
    pub admin_exists: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct SetupCompleteResult {
    pub message: Option<String>,
    pub admin: Option<Value>,
    #[serde(rename = "redirectTo")]
    pub redirect_to: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct AuditLogList {
    #[serde(default)]
    pub logs: Vec<AuditLogEntry>,
    #[serde(default)]
    pub total: usize,
    #[serde(default)]
    pub limit: usize,
    #[serde(default)]
    pub offset: usize,
    #[serde(default, rename = "hasMore")]
    pub has_more: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct AuditLogEntry {
    pub id: String,
    #[serde(rename = "userId")]
    pub user_id: Option<String>,
    pub username: Option<String>,
    #[serde(default)]
    pub action: String,
    #[serde(default)]
    pub resource: String,
    #[serde(rename = "resourceId")]
    pub resource_id: Option<String>,
    pub details: Option<Value>,
    #[serde(rename = "ipAddress")]
    pub ip_address: Option<String>,
    #[serde(rename = "userAgent")]
    pub user_agent: Option<String>,
    #[serde(default)]
    pub timestamp: String,
    #[serde(rename = "createdAt")]
    pub created_at: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ServerBackup {
    #[serde(default)]
    pub id: String,
    #[serde(rename = "snapshotId")]
    pub snapshot_id: Option<String>,
    #[serde(rename = "serverId")]
    pub server_id: Option<String>,
    #[serde(rename = "serverName")]
    pub server_name: Option<String>,
    pub timestamp: Option<String>,
    pub size: Option<i64>,
    #[serde(default)]
    pub compressed: bool,
    pub path: Option<String>,
    pub status: Option<String>,
    #[serde(rename = "offsiteStatus")]
    pub offsite_status: Option<String>,
    #[serde(rename = "restoredAt")]
    pub restored_at: Option<String>,
    #[serde(rename = "createdAt")]
    pub created_at: Option<String>,
}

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

#[derive(Deserialize, Serialize)]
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

impl fmt::Debug for CreatedApiKeyInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CreatedApiKeyInfo")
            .field("id", &self.id)
            .field("name", &self.name)
            .field(
                "key",
                &if self.key.is_empty() {
                    ""
                } else {
                    "[REDACTED]"
                },
            )
            .field("key_prefix", &self.key_prefix)
            .field("permissions", &self.permissions)
            .field("expires_at", &self.expires_at)
            .field("last_used_at", &self.last_used_at)
            .field("created_at", &self.created_at)
            .finish()
    }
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
    pub context: Option<Value>,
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

#[derive(Debug, Deserialize, Serialize)]
pub struct JobInfo {
    pub id: String,
    #[serde(rename = "type")]
    pub type_: String,
    pub status: String,
    pub priority: i32,
    pub payload: Value,
    pub result: Option<Value>,
    pub error: Option<String>,
    #[serde(rename = "resourceType")]
    pub resource_type: Option<String>,
    #[serde(rename = "resourceId")]
    pub resource_id: Option<String>,
    pub progress: i32,
    #[serde(rename = "createdAt")]
    pub created_at: String,
    #[serde(rename = "startedAt")]
    pub started_at: Option<String>,
    #[serde(rename = "completedAt")]
    pub completed_at: Option<String>,
    #[serde(rename = "createdBy")]
    pub created_by: Option<String>,
    pub attempts: i32,
    #[serde(rename = "maxAttempts")]
    pub max_attempts: i32,
    #[serde(rename = "queueName")]
    pub queue_name: String,
    #[serde(rename = "cancelRequestedAt")]
    pub cancel_requested_at: Option<String>,
    #[serde(rename = "cancelRequestedBy")]
    pub cancel_requested_by: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct JobCleanupResult {
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default, alias = "deleted")]
    pub count: i64,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct RestConsoleCommandRequest {
    pub command: String,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct RestConsoleCommandResponse {
    #[serde(default)]
    pub success: bool,
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct AelionPluginsResponse {
    #[serde(default)]
    pub packages: Vec<AelionPluginPackage>,
    #[serde(default)]
    pub aero: Option<PluginCacheStatus>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct AelionPluginPackage {
    pub id: String,
    #[serde(rename = "displayName", default)]
    pub display_name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub role: String,
    #[serde(default)]
    pub availability: String,
    #[serde(rename = "defaultGithubRepo", default)]
    pub default_github_repo: String,
    #[serde(default)]
    pub softwares: Vec<String>,
    #[serde(default)]
    pub status: Option<PluginCacheStatus>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct PluginCacheStatus {
    #[serde(default)]
    pub enabled: bool,
    #[serde(rename = "pinnedVersion", default)]
    pub pinned_version: String,
    #[serde(default)]
    pub tracking: String,
    #[serde(rename = "selectedVersion", default)]
    pub selected_version: String,
    #[serde(rename = "latestRemoteVersion", default)]
    pub latest_remote_version: Option<String>,
    #[serde(rename = "githubRepo", default)]
    pub github_repo: String,
    #[serde(rename = "tokenConfigured", default)]
    pub token_configured: bool,
    #[serde(rename = "cachedVersions", default)]
    pub cached_versions: Vec<String>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct PluginPrefetchResponse {
    #[serde(rename = "jobId")]
    pub job_id: String,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct CustomPluginSourcesResponse {
    #[serde(default)]
    pub sources: Vec<CustomPluginSource>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct CustomPluginSource {
    pub id: String,
    #[serde(rename = "displayName", default)]
    pub display_name: String,
    #[serde(rename = "githubRepo", default)]
    pub github_repo: String,
    #[serde(rename = "pinnedVersion", default)]
    pub pinned_version: Option<String>,
    #[serde(rename = "tokenEnv", default)]
    pub token_env: Option<String>,
    #[serde(rename = "tokenConfigured", default)]
    pub token_configured: bool,
    #[serde(default)]
    pub softwares: Vec<String>,
    #[serde(default)]
    pub enabled: bool,
    #[serde(rename = "autoInstall", default)]
    pub auto_install: bool,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct CustomPluginPrefetchResponse {
    #[serde(rename = "sourceId")]
    pub source_id: String,
    #[serde(default)]
    pub results: Value,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct CustomPluginInstallResponse {
    #[serde(rename = "sourceId")]
    pub source_id: String,
    #[serde(rename = "serverId")]
    pub server_id: String,
    #[serde(default)]
    pub written: bool,
    #[serde(default)]
    pub filename: String,
    #[serde(default)]
    pub version: String,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct AeroPlayersResponse {
    #[serde(default)]
    pub players: Vec<AeroPlayerEntry>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct AeroPlayerEntry {
    pub uuid: String,
    pub name: String,
}

#[derive(Debug, Serialize)]
pub struct AeroTransferRequest {
    pub uuid: String,
    #[serde(rename = "proxyServerName", skip_serializing_if = "Option::is_none")]
    pub proxy_server_name: Option<String>,
    #[serde(rename = "serverId", skip_serializing_if = "Option::is_none")]
    pub server_id: Option<String>,
    #[serde(rename = "serverName", skip_serializing_if = "Option::is_none")]
    pub server_name: Option<String>,
    #[serde(rename = "groupId", skip_serializing_if = "Option::is_none")]
    pub group_id: Option<String>,
    #[serde(rename = "groupName", skip_serializing_if = "Option::is_none")]
    pub group_name: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct AeroTransferResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(rename = "proxyServerName", default)]
    pub proxy_server_name: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct AeroRotateTokensResponse {
    #[serde(default)]
    pub rotated: bool,
    #[serde(default)]
    pub prefix: Option<String>,
    #[serde(rename = "controlPort", default)]
    pub control_port: Option<i32>,
}

#[cfg(test)]
#[path = "types.tests.rs"]
mod tests;
