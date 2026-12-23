use crate::cli::{CommandContext, GlobalArgs};
use crate::config::{AuthKind, Config};
use crate::utils::init_output;
use serde_json::{json, Value};
use std::env;
use std::path::{Path, PathBuf};
use std::sync::Once;

static INIT_OUTPUT: Once = Once::new();

fn read_env(name: &str) -> Option<String> {
    env::var(name)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

pub(crate) fn init_test_output() {
    INIT_OUTPUT.call_once(|| {
        init_output(GlobalArgs {
            json: true,
            quiet: true,
            no_color: true,
            ..Default::default()
        });
    });
}

pub(crate) fn test_context(host: String, config_path: PathBuf) -> CommandContext {
    CommandContext::new(GlobalArgs {
        host: Some(host),
        config: Some(config_path),
        json: true,
        quiet: true,
        no_color: true,
        ..Default::default()
    })
}

pub(crate) fn confirmed_test_context(host: String, config_path: PathBuf) -> CommandContext {
    CommandContext::new(GlobalArgs {
        host: Some(host),
        config: Some(config_path),
        json: true,
        quiet: true,
        no_color: true,
        yes: true,
        ..Default::default()
    })
}

pub(crate) fn dry_run_test_context(host: String, config_path: PathBuf) -> CommandContext {
    CommandContext::new(GlobalArgs {
        host: Some(host),
        config: Some(config_path),
        json: true,
        quiet: true,
        no_color: true,
        dry_run: true,
        ..Default::default()
    })
}

pub(crate) fn live_backend_url() -> Option<String> {
    read_env("AELION_CLI_TEST_BACKEND_URL")
}

pub(crate) fn live_backend_jwt_token() -> Option<String> {
    read_env("AELION_CLI_TEST_JWT")
}

pub(crate) fn live_backend_api_key() -> Option<String> {
    read_env("AELION_CLI_TEST_API_KEY")
}

pub(crate) fn live_backend_username() -> Option<String> {
    read_env("AELION_CLI_TEST_USERNAME")
}

pub(crate) fn live_backend_password() -> Option<String> {
    read_env("AELION_CLI_TEST_PASSWORD")
}

pub(crate) fn save_authenticated_config(
    config_path: &Path,
    host: &str,
    auth_kind: AuthKind,
    token: &str,
) {
    let mut config = Config::default();
    config.set_host(host).unwrap();
    config.set_auth_kind(auth_kind);
    config.token = Some(token.to_string());
    config.refresh_token = (auth_kind == AuthKind::Jwt).then(|| "stub-refresh-token".to_string());
    config.user_id = Some("user_cli".to_string());
    config.username = Some("cli".to_string());
    config.save_with_path(Some(config_path)).unwrap();
}

pub(crate) fn cleanup_config(path: &Path) {
    if let Ok(mut config) = Config::load_with_path(Some(path)) {
        let _ = config.clear_with_path(Some(path));
    }
}

pub(crate) fn success_envelope(data: Value) -> Value {
    json!({
        "success": true,
        "data": data,
    })
}

pub(crate) fn cli_user_fixture() -> Value {
    json!({
        "id": "user_cli",
        "username": "cli",
        "email": "cli@example.com",
        "firstName": "CLI",
        "lastName": "User",
        "avatarUrl": null,
        "role": "viewer",
        "roleDetails": {
            "id": "role_viewer",
            "slug": "viewer",
            "name": "Viewer",
            "color": "#6b7280",
            "hierarchy": 0
        },
        "permissions": ["servers.read", "nodes.read"],
        "createdAt": "2026-05-01T10:00:00Z",
        "updatedAt": "2026-05-01T12:00:00Z",
        "lastLogin": "2026-05-01T12:00:00Z",
        "isActive": true,
        "twoFactorEnabled": false
    })
}

pub(crate) fn session_fixture(id: &str) -> Value {
    json!({
        "id": id,
        "deviceName": "AEcli",
        "ipAddress": "127.0.0.1",
        "lastUsedAt": "2026-05-01T12:00:00Z",
        "createdAt": "2026-05-01T10:00:00Z",
        "expiresAt": "2026-05-02T10:00:00Z"
    })
}

pub(crate) fn server_fixture(id: &str) -> Value {
    json!({
        "id": id,
        "name": "Lobby",
        "groupId": "group_1",
        "group": {
            "id": "group_1",
            "name": "Default"
        },
        "nodeId": "node_1",
        "type": "paper",
        "status": "online",
        "managementType": "standalone",
        "currentPlayers": 3,
        "maxPlayers": 20,
        "memory": 2048,
        "disk": 10240,
        "cores": 2,
        "port": 25565,
        "templateId": null,
        "javaPath": null,
        "jvmArgs": [],
        "serverArgs": [],
        "environment": null,
        "autoStart": true,
        "restartOnCrash": true,
        "maxRestarts": 3,
        "startedAt": "2026-05-01T12:00:00Z",
        "stoppedAt": null,
        "createdAt": "2026-05-01T10:00:00Z",
        "updatedAt": "2026-05-01T12:00:00Z"
    })
}

pub(crate) fn node_fixture(id: &str) -> Value {
    json!({
        "id": id,
        "name": "Node Alpha",
        "hostname": "node-alpha.local",
        "status": "online",
        "location": "lab",
        "port": 7001,
        "tags": ["primary"],
        "resources": {
            "cpuCores": 4,
            "memory": 8192,
            "disk": 51200
        },
        "allocatedResources": {
            "cpu": 2,
            "memory": 2048,
            "disk": 10240
        },
        "isConnected": true,
        "heartbeatCount": 10,
        "missedHeartbeats": 0,
        "lastHeartbeat": "2026-05-01T12:00:00Z",
        "createdAt": "2026-05-01T10:00:00Z",
        "updatedAt": "2026-05-01T12:00:00Z",
        "maxAllocatableRam": 8192,
        "maxAllocatableDisk": 51200,
        "maxAllocatableCores": 4,
        "reservedRam": 512,
        "reservedDisk": 2048,
        "reservedCores": 1
    })
}

pub(crate) fn job_fixture(id: &str) -> Value {
    json!({
        "id": id,
        "type": "server.deploy",
        "status": "processing",
        "priority": 5,
        "payload": {
            "serverId": "srv_1",
            "templateId": "tpl_1"
        },
        "result": null,
        "error": null,
        "resourceType": "server",
        "resourceId": "srv_1",
        "progress": 42,
        "createdAt": "2026-05-01T10:00:00Z",
        "startedAt": "2026-05-01T10:05:00Z",
        "completedAt": null,
        "createdBy": "user_cli",
        "attempts": 1,
        "maxAttempts": 3,
        "queueName": "default",
        "cancelRequestedAt": null,
        "cancelRequestedBy": null
    })
}
