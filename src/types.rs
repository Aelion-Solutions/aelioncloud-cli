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
use std::collections::BTreeMap;
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct PaginationMeta {
    pub total: usize,
    pub limit: usize,
    pub offset: usize,
    #[serde(rename = "hasMore")]
    pub has_more: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaginatedResponse<T> {
    pub data: T,
    pub pagination: Option<PaginationMeta>,
}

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
    #[serde(rename = "templateRevision")]
    pub template_revision: Option<i64>,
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

#[derive(Clone, Default, Serialize, PartialEq)]
pub struct UpdateServerRequest {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(rename = "proxyMode", skip_serializing_if = "Option::is_none")]
    pub proxy_mode: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disk: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cores: Option<f64>,
    #[serde(rename = "maxPlayers", skip_serializing_if = "Option::is_none")]
    pub max_players: Option<i32>,
    #[serde(rename = "autoStart", skip_serializing_if = "Option::is_none")]
    pub auto_start: Option<bool>,
    #[serde(rename = "autoStartOnBoot", skip_serializing_if = "Option::is_none")]
    pub auto_start_on_boot: Option<bool>,
    #[serde(rename = "restartOnCrash", skip_serializing_if = "Option::is_none")]
    pub restart_on_crash: Option<bool>,
    #[serde(rename = "maxRestarts", skip_serializing_if = "Option::is_none")]
    pub max_restarts: Option<i32>,
    #[serde(rename = "jvmArgs", skip_serializing_if = "Option::is_none")]
    pub jvm_args: Option<Vec<String>>,
    #[serde(rename = "serverArgs", skip_serializing_if = "Option::is_none")]
    pub server_args: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub environment: Option<BTreeMap<String, String>>,
}

impl UpdateServerRequest {
    pub fn is_empty(&self) -> bool {
        self.name.is_none()
            && self.proxy_mode.is_none()
            && self.memory.is_none()
            && self.disk.is_none()
            && self.cores.is_none()
            && self.max_players.is_none()
            && self.auto_start.is_none()
            && self.auto_start_on_boot.is_none()
            && self.restart_on_crash.is_none()
            && self.max_restarts.is_none()
            && self.jvm_args.is_none()
            && self.server_args.is_none()
            && self.environment.is_none()
    }
}

impl fmt::Debug for UpdateServerRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let env_keys: Option<Vec<&str>> = self
            .environment
            .as_ref()
            .map(|map| map.keys().map(String::as_str).collect());
        f.debug_struct("UpdateServerRequest")
            .field("name", &self.name)
            .field("proxy_mode", &self.proxy_mode)
            .field("memory", &self.memory)
            .field("disk", &self.disk)
            .field("cores", &self.cores)
            .field("max_players", &self.max_players)
            .field("auto_start", &self.auto_start)
            .field("auto_start_on_boot", &self.auto_start_on_boot)
            .field("restart_on_crash", &self.restart_on_crash)
            .field("max_restarts", &self.max_restarts)
            .field("jvm_args", &self.jvm_args)
            .field("server_args", &self.server_args)
            .field("environment_keys", &env_keys)
            .finish()
    }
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
    #[serde(
        default,
        rename = "healCircuitOpen",
        skip_serializing_if = "Option::is_none"
    )]
    pub heal_circuit_open: Option<bool>,
    #[serde(rename = "capacityDrain", skip_serializing_if = "Option::is_none")]
    pub capacity_drain: Option<Value>,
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
    #[serde(default, rename = "templateDeploy")]
    pub template_deploy: Option<GroupTemplateDeploy>,
    #[serde(default, rename = "templateDrift")]
    pub template_drift: Option<GroupTemplateDrift>,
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

#[derive(Debug, Clone, Serialize)]
pub struct ConsoleOpenRequest {
    #[serde(rename = "serverId")]
    pub server_id: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct ConsoleLine {
    #[serde(rename = "serverId", default)]
    pub server_id: String,
    #[serde(default)]
    pub timestamp: String,
    #[serde(rename = "type", default)]
    pub line_type: Option<Value>,
    #[serde(default)]
    pub content: String,
}

impl ConsoleLine {
    pub fn normalized_type(&self) -> &'static str {
        match &self.line_type {
            Some(Value::String(s)) => match s.to_ascii_uppercase().as_str() {
                "CONSOLE_LINE_STDERR" | "STDERR" => "stderr",
                "CONSOLE_LINE_SYSTEM" | "SYSTEM" => "system",
                "CONSOLE_LINE_COMMAND" | "COMMAND" => "command",
                _ => "stdout",
            },
            Some(Value::Number(n)) => match n.as_u64() {
                Some(2) => "stderr",
                Some(3) => "system",
                Some(4) => "command",
                _ => "stdout",
            },
            _ => "stdout",
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct ConsoleHistory {
    #[serde(default)]
    pub lines: Vec<ConsoleLine>,
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct RpcErrorDetail {
    #[serde(default)]
    pub code: String,
    #[serde(default)]
    pub message: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct ConsoleEvent {
    pub line: Option<ConsoleLine>,
    pub history: Option<ConsoleHistory>,
    pub error: Option<RpcErrorDetail>,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct SubscribeLogsFilter {
    #[serde(rename = "serverId", skip_serializing_if = "Option::is_none")]
    pub server_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct SubscribeLogsRequest {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filter: Option<SubscribeLogsFilter>,
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct StreamLogEntry {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub source: Option<Value>,
    #[serde(default)]
    pub level: Option<Value>,
    #[serde(default)]
    pub message: String,
    #[serde(default)]
    pub context: Option<Value>,
    #[serde(rename = "stackTrace", default)]
    pub stack_trace: Option<String>,
    #[serde(rename = "nodeId", default)]
    pub node_id: Option<String>,
    #[serde(rename = "serverId", default)]
    pub server_id: Option<String>,
    #[serde(rename = "userId", default)]
    pub user_id: Option<String>,
    #[serde(default)]
    pub timestamp: String,
}

impl StreamLogEntry {
    pub fn normalized_level(&self) -> String {
        match &self.level {
            Some(Value::String(s)) => s
                .trim()
                .strip_prefix("LOG_LEVEL_")
                .unwrap_or(s.trim())
                .to_ascii_lowercase(),
            Some(Value::Number(n)) => match n.as_u64() {
                Some(1) => "debug".to_string(),
                Some(2) => "info".to_string(),
                Some(3) => "warn".to_string(),
                Some(4) => "error".to_string(),
                Some(5) => "fatal".to_string(),
                _ => "info".to_string(),
            },
            _ => "info".to_string(),
        }
    }

    pub fn normalized_source(&self) -> String {
        match &self.source {
            Some(Value::String(s)) => s
                .trim()
                .strip_prefix("LOG_SOURCE_")
                .unwrap_or(s.trim())
                .to_ascii_lowercase(),
            Some(Value::Number(n)) => match n.as_u64() {
                Some(1) => "backend".to_string(),
                Some(2) => "daemon".to_string(),
                Some(3) => "database".to_string(),
                Some(4) => "api".to_string(),
                Some(5) => "rpc".to_string(),
                Some(6) => "client".to_string(),
                Some(7) => "node".to_string(),
                Some(8) => "server".to_string(),
                Some(9) => "jobs".to_string(),
                Some(10) => "system".to_string(),
                _ => "system".to_string(),
            },
            _ => "system".to_string(),
        }
    }

    pub fn into_system_log_entry(self) -> SystemLogEntry {
        let level = self.normalized_level();
        let source = self.normalized_source();
        SystemLogEntry {
            id: self.id,
            source,
            level,
            message: self.message,
            context: self.context,
            stack_trace: self.stack_trace,
            node_id: self.node_id,
            server_id: self.server_id,
            user_id: self.user_id,
            session_id: None,
            timestamp: self.timestamp,
        }
    }
}

#[derive(Debug, Deserialize, Serialize)]
pub struct CustomPluginSourcesResponse {
    #[serde(default)]
    pub sources: Vec<CustomPluginSource>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct CustomPluginSourceResponse {
    pub source: CustomPluginSource,
}

fn default_custom_plugin_provider() -> String {
    "github".to_string()
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct CustomPluginSource {
    pub id: String,
    #[serde(rename = "displayName", default)]
    pub display_name: String,
    #[serde(default = "default_custom_plugin_provider")]
    pub provider: String,
    #[serde(rename = "githubRepo", default)]
    pub github_repo: String,
    #[serde(rename = "baseUrl", default)]
    pub base_url: Option<String>,
    #[serde(default)]
    pub repo: Option<String>,
    #[serde(rename = "mavenRepoUrl", default)]
    pub maven_repo_url: Option<String>,
    #[serde(rename = "groupId", default)]
    pub group_id: Option<String>,
    #[serde(default)]
    pub artifacts: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    pub classifier: Option<String>,
    #[serde(rename = "pinnedVersion", default)]
    pub pinned_version: Option<String>,
    #[serde(rename = "usernameEnv", default)]
    pub username_env: Option<String>,
    #[serde(rename = "usernameConfigured", default)]
    pub username_configured: bool,
    #[serde(rename = "tokenEnv", default)]
    pub token_env: Option<String>,
    #[serde(rename = "tokenConfigured", default)]
    pub token_configured: bool,
    #[serde(default)]
    pub softwares: Vec<String>,
    #[serde(rename = "assetPrefixes", default)]
    pub asset_prefixes: std::collections::BTreeMap<String, String>,
    #[serde(rename = "cleanupPrefix", default)]
    pub cleanup_prefix: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    pub enabled: bool,
    #[serde(rename = "autoInstall", default)]
    pub auto_install: bool,
}

impl CustomPluginSource {
    pub fn effective_provider(&self) -> &str {
        let trimmed = self.provider.trim();
        if trimmed.is_empty() {
            "github"
        } else {
            trimmed
        }
    }

    pub fn display_target(&self) -> String {
        match self.effective_provider() {
            "forgejo" => {
                let repo = self
                    .repo
                    .as_deref()
                    .filter(|v| !v.trim().is_empty())
                    .unwrap_or(&self.github_repo);
                match self.base_url.as_deref().filter(|v| !v.trim().is_empty()) {
                    Some(base) if !repo.is_empty() => {
                        format!("{}/{}", base.trim_end_matches('/'), repo)
                    }
                    Some(base) => base.to_string(),
                    None => repo.to_string(),
                }
            }
            "maven" => {
                let group = self.group_id.as_deref().unwrap_or_default();
                match self
                    .maven_repo_url
                    .as_deref()
                    .filter(|v| !v.trim().is_empty())
                {
                    Some(url) if !group.is_empty() => format!("{} ({})", group, url),
                    Some(url) => url.to_string(),
                    None => group.to_string(),
                }
            }
            _ => self.github_repo.clone(),
        }
    }
}

#[derive(Clone, Serialize)]
pub struct CustomPluginSourceUpsertRequest {
    pub id: String,
    #[serde(rename = "displayName")]
    pub display_name: String,
    pub provider: String,
    #[serde(rename = "githubRepo", skip_serializing_if = "Option::is_none")]
    pub github_repo: Option<String>,
    #[serde(rename = "baseUrl", skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    #[serde(rename = "mavenRepoUrl", skip_serializing_if = "Option::is_none")]
    pub maven_repo_url: Option<String>,
    #[serde(rename = "groupId", skip_serializing_if = "Option::is_none")]
    pub group_id: Option<String>,
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub artifacts: std::collections::BTreeMap<String, String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub classifier: Option<String>,
    #[serde(rename = "pinnedVersion", skip_serializing_if = "Option::is_none")]
    pub pinned_version: Option<String>,
    #[serde(rename = "usernameEnv", skip_serializing_if = "Option::is_none")]
    pub username_env: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(rename = "tokenEnv", skip_serializing_if = "Option::is_none")]
    pub token_env: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
    #[serde(rename = "clearToken", skip_serializing_if = "Option::is_none")]
    pub clear_token: Option<bool>,
    #[serde(rename = "clearUsername", skip_serializing_if = "Option::is_none")]
    pub clear_username: Option<bool>,
    pub softwares: Vec<String>,
    #[serde(
        rename = "assetPrefixes",
        skip_serializing_if = "std::collections::BTreeMap::is_empty"
    )]
    pub asset_prefixes: std::collections::BTreeMap<String, String>,
    #[serde(
        rename = "cleanupPrefix",
        skip_serializing_if = "std::collections::BTreeMap::is_empty"
    )]
    pub cleanup_prefix: std::collections::BTreeMap<String, String>,
    pub enabled: bool,
    #[serde(rename = "autoInstall")]
    pub auto_install: bool,
}

impl fmt::Debug for CustomPluginSourceUpsertRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CustomPluginSourceUpsertRequest")
            .field("id", &self.id)
            .field("display_name", &self.display_name)
            .field("provider", &self.provider)
            .field("github_repo", &self.github_repo)
            .field("base_url", &self.base_url)
            .field("repo", &self.repo)
            .field("maven_repo_url", &self.maven_repo_url)
            .field("group_id", &self.group_id)
            .field("artifacts", &self.artifacts)
            .field("classifier", &self.classifier)
            .field("pinned_version", &self.pinned_version)
            .field("username_env", &self.username_env)
            .field("username", &self.username.as_ref().map(|_| "[REDACTED]"))
            .field("token_env", &self.token_env)
            .field("token", &self.token.as_ref().map(|_| "[REDACTED]"))
            .field("clear_token", &self.clear_token)
            .field("clear_username", &self.clear_username)
            .field("softwares", &self.softwares)
            .field("asset_prefixes", &self.asset_prefixes)
            .field("cleanup_prefix", &self.cleanup_prefix)
            .field("enabled", &self.enabled)
            .field("auto_install", &self.auto_install)
            .finish()
    }
}

impl CustomPluginSourceUpsertRequest {
    pub fn redacted_for_display(&self) -> Value {
        let mut val = serde_json::to_value(self).unwrap_or(Value::Null);
        if let Some(obj) = val.as_object_mut() {
            if obj.get("token").is_some_and(|v| !v.is_null()) {
                obj.insert("token".to_string(), Value::String("[REDACTED]".to_string()));
            }
            if obj.get("username").is_some_and(|v| !v.is_null()) {
                obj.insert(
                    "username".to_string(),
                    Value::String("[REDACTED]".to_string()),
                );
            }
        }
        val
    }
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

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct NetworkPlayerEntry {
    pub uuid: String,
    #[serde(default, alias = "name")]
    pub username: String,
    #[serde(default, rename = "serverId")]
    pub server_id: Option<String>,
    #[serde(default, rename = "serverName")]
    pub server_name: Option<String>,
    #[serde(default, rename = "groupId")]
    pub group_id: Option<String>,
    #[serde(default, rename = "groupName")]
    pub group_name: Option<String>,
    #[serde(default, rename = "proxyServerId")]
    pub proxy_server_id: Option<String>,
    #[serde(default, rename = "proxyServerName")]
    pub proxy_server_name: Option<String>,
    #[serde(default, rename = "pingMs")]
    pub ping_ms: Option<i64>,
    #[serde(default, rename = "protocolVersion")]
    pub protocol_version: Option<i64>,
    #[serde(default, rename = "connectedAt")]
    pub connected_at: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct NetworkPlayersResponse {
    #[serde(default)]
    pub total: usize,
    #[serde(default)]
    pub players: Vec<NetworkPlayerEntry>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PlayerTransferRequest {
    #[serde(rename = "targetServerId", skip_serializing_if = "Option::is_none")]
    pub target_server_id: Option<String>,
    #[serde(rename = "targetGroupId", skip_serializing_if = "Option::is_none")]
    pub target_group_id: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct PlayerTransferResponse {
    #[serde(default)]
    pub transferred: bool,
    #[serde(default)]
    pub target: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PlayerKickRequest {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct PlayerKickResponse {
    #[serde(default)]
    pub kicked: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ServerBroadcastRequest {
    #[serde(rename = "type")]
    pub broadcast_type: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subtitle: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct TemplateRolloutStaleResponse {
    #[serde(default, rename = "triggeredGroups")]
    pub triggered_groups: Vec<Value>,
    #[serde(default, rename = "skippedGroups")]
    pub skipped_groups: Vec<Value>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct GroupTemplateRolloutActive {
    #[serde(default)]
    pub mode: String,
    #[serde(default, rename = "targetTemplateId")]
    pub target_template_id: String,
    #[serde(default, rename = "targetRevision")]
    pub target_revision: i64,
    #[serde(default, rename = "startedAt")]
    pub started_at: String,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct GroupTemplatePendingRollout {
    #[serde(default)]
    pub mode: String,
    #[serde(default, rename = "targetTemplateId")]
    pub target_template_id: String,
    #[serde(default, rename = "targetRevision")]
    pub target_revision: i64,
    #[serde(default, rename = "requestedAt")]
    pub requested_at: String,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct GroupTemplateDeploy {
    #[serde(default, rename = "templateId")]
    pub template_id: String,
    #[serde(default)]
    pub revision: i64,
    #[serde(default)]
    pub rollout: Option<GroupTemplateRolloutActive>,
    #[serde(default, rename = "pendingRollout")]
    pub pending_rollout: Option<GroupTemplatePendingRollout>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct GroupTemplateDrift {
    #[serde(default)]
    pub detected: bool,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default, rename = "currentTemplateId")]
    pub current_template_id: String,
    #[serde(default, rename = "currentRevision")]
    pub current_revision: i64,
    #[serde(default, rename = "deployedTemplateId")]
    pub deployed_template_id: String,
    #[serde(default, rename = "deployedRevision")]
    pub deployed_revision: i64,
    #[serde(default, rename = "staleServerCount")]
    pub stale_server_count: i64,
    #[serde(default, rename = "rolloutActive")]
    pub rollout_active: bool,
    #[serde(default, rename = "rolloutMode")]
    pub rollout_mode: Option<String>,
    #[serde(default, rename = "templateFileCount")]
    pub template_file_count: i64,
    #[serde(default, rename = "templateEmpty")]
    pub template_empty: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct TemplateManifestResponse {
    #[serde(rename = "templateId")]
    pub template_id: String,
    #[serde(default, rename = "templateName")]
    pub template_name: String,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub revision: i64,
    #[serde(default)]
    pub files: Vec<TemplateFileMeta>,
    #[serde(default, rename = "totalSize")]
    pub total_size: i64,
    #[serde(default)]
    pub checksum: Option<String>,
    #[serde(default, rename = "entryPointJar")]
    pub entry_point_jar: Option<String>,
    #[serde(default, rename = "generatedAt")]
    pub generated_at: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct BlockingStandaloneServer {
    #[serde(default, rename = "serverId", alias = "id")]
    pub server_id: String,
    #[serde(default, rename = "serverName", alias = "name")]
    pub server_name: String,
    #[serde(default)]
    pub status: String,
    #[serde(default, rename = "currentPlayers", alias = "players")]
    pub current_players: i64,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct NodeDrainStatus {
    #[serde(default, rename = "nodeId")]
    pub node_id: String,
    #[serde(default, rename = "nodeName")]
    pub node_name: String,
    #[serde(default, rename = "isDraining")]
    pub is_draining: bool,
    #[serde(default)]
    pub phase: String,
    #[serde(default, rename = "remainingServers")]
    pub remaining_servers: i64,
    #[serde(default, rename = "remainingPlayers")]
    pub remaining_players: i64,
    #[serde(default, rename = "blockingStandalone")]
    pub blocking_standalone: Vec<BlockingStandaloneServer>,
    #[serde(default, rename = "drainStartedAt")]
    pub drain_started_at: Option<Value>,
    #[serde(default, rename = "drainReason")]
    pub drain_reason: Option<Value>,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ServerLifecycleRequest {
    #[serde(rename = "gracefulDrain")]
    pub graceful_drain: bool,
    #[serde(rename = "countdownSeconds", skip_serializing_if = "Option::is_none")]
    pub countdown_seconds: Option<u32>,
    #[serde(rename = "transferGroupId", skip_serializing_if = "Option::is_none")]
    pub transfer_group_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct PluginScope {
    pub mode: String,
    #[serde(default, rename = "groupTypes", skip_serializing_if = "Vec::is_empty")]
    pub group_types: Vec<String>,
    #[serde(default, rename = "groupIds", skip_serializing_if = "Vec::is_empty")]
    pub group_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(default, rename = "serverIds", skip_serializing_if = "Vec::is_empty")]
    pub server_ids: Vec<String>,
    #[serde(
        default,
        rename = "excludeGroupIds",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub exclude_group_ids: Vec<String>,
    #[serde(default, rename = "excludeTags", skip_serializing_if = "Vec::is_empty")]
    pub exclude_tags: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PluginPinRequest {
    pub version: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct PluginRollbackRequest {
    #[serde(rename = "targetVersion", skip_serializing_if = "Option::is_none")]
    pub target_version: Option<String>,
    #[serde(rename = "rolloutAffectedGroups")]
    pub rollout_affected_groups: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct PluginInventoryEntry {
    #[serde(default)]
    pub filename: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub sha256: String,
    #[serde(default, rename = "sizeBytes")]
    pub size_bytes: i64,
    #[serde(default, rename = "expectedVersion")]
    pub expected_version: Option<String>,
    #[serde(default)]
    pub drifted: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct PluginInventoryServer {
    #[serde(default, rename = "serverId")]
    pub server_id: String,
    #[serde(default, rename = "serverName")]
    pub server_name: String,
    #[serde(default, rename = "nodeId")]
    pub node_id: String,
    #[serde(default)]
    pub plugins: Vec<PluginInventoryEntry>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct PluginInventoryResponse {
    #[serde(default)]
    pub servers: Vec<PluginInventoryServer>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct SystemUpdateStatusNode {
    #[serde(default, rename = "nodeId")]
    pub node_id: String,
    #[serde(default, rename = "nodeName")]
    pub node_name: String,
    #[serde(default)]
    pub status: String,
    #[serde(default, rename = "currentVersion")]
    pub current_version: Option<String>,
    #[serde(default, rename = "latestVersion")]
    pub latest_version: Option<String>,
    #[serde(default, rename = "updateAvailable")]
    pub update_available: bool,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct SystemUpdateStatusResponse {
    #[serde(default, rename = "currentVersion")]
    pub current_version: Option<String>,
    #[serde(default, rename = "latestVersion")]
    pub latest_version: Option<String>,
    #[serde(default, rename = "updateAvailable")]
    pub update_available: bool,
    #[serde(default)]
    pub channel: Option<String>,
    #[serde(default)]
    pub nodes: Vec<SystemUpdateStatusNode>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TriggerUpdateRequest {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
    #[serde(rename = "targetVersion", skip_serializing_if = "Option::is_none")]
    pub target_version: Option<String>,
    #[serde(rename = "drainFirst", skip_serializing_if = "Option::is_none")]
    pub drain_first: Option<bool>,
    #[serde(rename = "dryRun", skip_serializing_if = "Option::is_none")]
    pub dry_run: Option<bool>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct NotificationChannel {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default, rename = "type")]
    pub channel_type: String,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default, rename = "urlMasked")]
    pub url_masked: Option<String>,
    #[serde(default, rename = "hasSecret")]
    pub has_secret: bool,
    #[serde(default)]
    pub events: Vec<String>,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default, rename = "minSeverity")]
    pub min_severity: Option<String>,
    #[serde(default, rename = "cooldownSec")]
    pub cooldown_sec: Option<i64>,
    #[serde(default, rename = "createdAt")]
    pub created_at: Option<String>,
}

impl NotificationChannel {
    /// Returns a copy with raw webhook URLs scrubbed so secret tokens are never exposed.
    pub fn redacted(&self) -> Self {
        let mut copy = self.clone();
        if let Some(raw_url) = copy.url.as_deref() {
            let masked = crate::error::redact_webhook_url(raw_url);
            if copy
                .url_masked
                .as_deref()
                .is_none_or(|s| s.trim().is_empty())
            {
                copy.url_masked = Some(masked.clone());
            }
            copy.url = Some(masked);
        }
        if let Some(masked) = copy.url_masked.as_deref() {
            copy.url_masked = Some(crate::error::redact_secrets(masked));
        }
        copy
    }
}

#[derive(Clone, Serialize)]
pub struct CreateNotificationChannelRequest {
    pub name: String,
    #[serde(rename = "type")]
    pub channel_type: String,
    pub url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub secret: Option<String>,
    pub events: Vec<String>,
    pub enabled: bool,
    #[serde(rename = "minSeverity", skip_serializing_if = "Option::is_none")]
    pub min_severity: Option<String>,
    #[serde(rename = "cooldownSec", skip_serializing_if = "Option::is_none")]
    pub cooldown_sec: Option<i64>,
}

impl fmt::Debug for CreateNotificationChannelRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CreateNotificationChannelRequest")
            .field("name", &self.name)
            .field("channel_type", &self.channel_type)
            .field("url", &"[REDACTED]")
            .field("secret", &self.secret.as_ref().map(|_| "[REDACTED]"))
            .field("events", &self.events)
            .field("enabled", &self.enabled)
            .field("min_severity", &self.min_severity)
            .field("cooldown_sec", &self.cooldown_sec)
            .finish()
    }
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct NotificationTestResult {
    #[serde(default)]
    pub delivered: bool,
    #[serde(default, rename = "statusCode")]
    pub status_code: Option<i64>,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct NotificationDelivery {
    #[serde(default)]
    pub id: String,
    #[serde(default, rename = "channelId")]
    pub channel_id: String,
    #[serde(default, rename = "channelName")]
    pub channel_name: Option<String>,
    #[serde(default)]
    pub event: String,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub delivered: Option<bool>,
    #[serde(default, rename = "statusCode")]
    pub status_code: Option<i64>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default, rename = "createdAt")]
    pub created_at: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct ScheduledTask {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default, rename = "cronExpr")]
    pub cron_expr: String,
    #[serde(default)]
    pub timezone: String,
    #[serde(default, rename = "targetType")]
    pub target_type: String,
    #[serde(default, rename = "targetId")]
    pub target_id: Option<String>,
    #[serde(default)]
    pub action: String,
    #[serde(default)]
    pub payload: Option<Value>,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default, rename = "nextRunAt")]
    pub next_run_at: Option<String>,
    #[serde(default, rename = "lastRunAt")]
    pub last_run_at: Option<String>,
    #[serde(default, rename = "lastStatus")]
    pub last_status: Option<String>,
    #[serde(default, rename = "lastError")]
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CreateScheduledTaskRequest {
    pub name: String,
    #[serde(rename = "cronExpr")]
    pub cron_expr: String,
    pub timezone: String,
    #[serde(rename = "targetType")]
    pub target_type: String,
    #[serde(rename = "targetId", skip_serializing_if = "Option::is_none")]
    pub target_id: Option<String>,
    pub action: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub payload: Option<Value>,
    pub enabled: bool,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct ScheduledTaskRun {
    #[serde(default)]
    pub id: String,
    #[serde(default, rename = "taskId")]
    pub task_id: Option<String>,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default, rename = "startedAt")]
    pub started_at: Option<String>,
    #[serde(default, rename = "completedAt")]
    pub completed_at: Option<String>,
    #[serde(default, rename = "durationMs")]
    pub duration_ms: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct PanelSubscribeRequest {
    #[serde(rename = "serverIds", skip_serializing_if = "Vec::is_empty")]
    pub server_ids: Vec<String>,
    #[serde(rename = "nodeIds", skip_serializing_if = "Vec::is_empty")]
    pub node_ids: Vec<String>,
    #[serde(rename = "includeJobs")]
    pub include_jobs: bool,
    #[serde(rename = "includeAllJobs")]
    pub include_all_jobs: bool,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct StreamServerStats {
    #[serde(default, rename = "serverId")]
    pub server_id: String,
    #[serde(default)]
    pub cpu: f64,
    #[serde(default)]
    pub memory: i64,
    #[serde(default, rename = "memoryMax")]
    pub memory_max: i64,
    #[serde(default)]
    pub tps: Option<f64>,
    #[serde(default)]
    pub players: i64,
    #[serde(default)]
    pub uptime: i64,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct StreamServerStatusEvent {
    #[serde(default, rename = "serverId")]
    pub server_id: String,
    #[serde(default)]
    pub status: Option<Value>,
    #[serde(default)]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct StreamNodeResources {
    #[serde(default)]
    pub cpu: f64,
    #[serde(default)]
    pub memory: i64,
    #[serde(default)]
    pub disk: i64,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct StreamNodeHeartbeat {
    #[serde(default, rename = "nodeId")]
    pub node_id: String,
    #[serde(default)]
    pub status: Option<Value>,
    #[serde(default)]
    pub resources: Option<StreamNodeResources>,
    #[serde(default, rename = "allocatedResources")]
    pub allocated_resources: Option<StreamNodeResources>,
    #[serde(default, rename = "runningServers")]
    pub running_servers: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct StreamNodeStatusEvent {
    #[serde(default, rename = "nodeId")]
    pub node_id: String,
    #[serde(default)]
    pub status: Option<Value>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct StreamTemplateSyncProgress {
    #[serde(default, rename = "nodeId")]
    pub node_id: String,
    #[serde(default, rename = "templateId")]
    pub template_id: String,
    #[serde(default)]
    pub stage: Option<String>,
    #[serde(default)]
    pub progress: i32,
    #[serde(default)]
    pub message: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct StreamEntityRef {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub status: Option<Value>,
    #[serde(default, rename = "liveStatus")]
    pub live_status: Option<Value>,
    #[serde(default, rename = "nodeId")]
    pub node_id: Option<String>,
    #[serde(default, rename = "groupId")]
    pub group_id: Option<String>,
    #[serde(default, rename = "currentPlayers")]
    pub current_players: Option<i64>,
    #[serde(default, rename = "maxPlayers")]
    pub max_players: Option<i64>,
    #[serde(default)]
    pub memory: Option<i64>,
    #[serde(default, rename = "isDraining")]
    pub is_draining: Option<bool>,
    #[serde(default, rename = "isConnected")]
    pub is_connected: Option<bool>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct PanelEvent {
    #[serde(default, rename = "serverStatusChanged")]
    pub server_status_changed: Option<StreamServerStatusEvent>,
    #[serde(default, rename = "serverStats")]
    pub server_stats: Option<StreamServerStats>,
    #[serde(default, rename = "serverCreated")]
    pub server_created: Option<StreamEntityRef>,
    #[serde(default, rename = "serverUpdated")]
    pub server_updated: Option<StreamEntityRef>,
    #[serde(default, rename = "serverDeleted")]
    pub server_deleted: Option<String>,
    #[serde(default, rename = "nodeStatusChanged")]
    pub node_status_changed: Option<StreamNodeStatusEvent>,
    #[serde(default, rename = "nodeHeartbeat")]
    pub node_heartbeat: Option<StreamNodeHeartbeat>,
    #[serde(default, rename = "nodeConnected")]
    pub node_connected: Option<String>,
    #[serde(default, rename = "nodeDisconnected")]
    pub node_disconnected: Option<String>,
    #[serde(default, rename = "nodeUpdated")]
    pub node_updated: Option<StreamEntityRef>,
    #[serde(default, rename = "templateSyncProgress")]
    pub template_sync_progress: Option<StreamTemplateSyncProgress>,
    #[serde(default, rename = "groupCreated")]
    pub group_created: Option<StreamEntityRef>,
    #[serde(default, rename = "groupUpdated")]
    pub group_updated: Option<StreamEntityRef>,
    #[serde(default, rename = "groupDeleted")]
    pub group_deleted: Option<String>,
    #[serde(default)]
    pub error: Option<RpcErrorDetail>,
}

pub fn normalize_proto_server_status(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            trimmed
                .strip_prefix("SERVER_STATUS_")
                .unwrap_or(trimmed)
                .to_ascii_lowercase()
        }
        Some(Value::Number(n)) => match n.as_u64() {
            Some(1) => "stopped".to_string(),
            Some(2) => "starting".to_string(),
            Some(3) => "running".to_string(),
            Some(4) => "stopping".to_string(),
            Some(5) => "crashed".to_string(),
            Some(6) => "restarting".to_string(),
            Some(7) => "error".to_string(),
            Some(8) => "provisioning".to_string(),
            _ => "stopped".to_string(),
        },
        _ => "unknown".to_string(),
    }
}

pub fn normalize_proto_node_status(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            trimmed
                .strip_prefix("NODE_LIVE_STATUS_")
                .or_else(|| trimmed.strip_prefix("PERSISTED_NODE_STATUS_"))
                .unwrap_or(trimmed)
                .to_ascii_lowercase()
        }
        Some(Value::Number(n)) => match n.as_u64() {
            Some(1) => "online".to_string(),
            Some(2) => "offline".to_string(),
            Some(3) => "maintenance".to_string(),
            Some(4) => "error".to_string(),
            _ => "offline".to_string(),
        },
        _ => "offline".to_string(),
    }
}

#[cfg(test)]
#[path = "types.tests.rs"]
mod tests;
