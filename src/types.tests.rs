use super::{
    AelionPluginsResponse, AeroRotateTokensResponse, AeroTransferRequest, ApiErrorEnvelope,
    AuditLogList, ConsoleCommandResult, ConsoleLine, CreateNodeRequest, CreateNodeResources,
    CreateServerRequest, CreatedApiKeyInfo, CustomPluginSource, CustomPluginSourceUpsertRequest,
    CustomPluginSourcesResponse, DaemonHealthResult, DetailedHealth, FileContentResponse,
    GroupNodeSelector, GroupScalingConfig, JobCleanupResult, LoginRequest, LoginResponse, Node,
    NodeRegistrationToken, ProxyChildrenResponse, PublicHealth, Server, ServerBackup,
    ServerFileEntry, ServerGroup, SetupStatus, StreamLogEntry, SystemLogEntry, Template,
    TemplateFilesResult,
};
use serde_json::json;

fn sample_server(status: &str, live_status: Option<&str>) -> Server {
    serde_json::from_value(json!({
        "id": "srv_1",
        "name": "Lobby",
        "status": status,
        "liveStatus": live_status,
        "createdAt": "2026-05-01T10:00:00Z"
    }))
    .unwrap()
}

fn sample_node(
    status: Option<&str>,
    live_status: Option<&str>,
    is_connected: Option<bool>,
) -> Node {
    serde_json::from_value(json!({
        "id": "node_1",
        "name": "Node 1",
        "status": status,
        "liveStatus": live_status,
        "isConnected": is_connected,
        "createdAt": "2026-05-01T10:00:00Z"
    }))
    .unwrap()
}

#[test]
fn server_effective_status_prefers_live_status_over_persisted() {
    let with_live = sample_server("stopped", Some("running"));
    assert_eq!(with_live.effective_status(), "running");

    let without_live = sample_server("starting", None);
    assert_eq!(without_live.effective_status(), "starting");
}

#[test]
fn node_effective_status_handles_precedence_and_empty_strings() {
    assert_eq!(
        sample_node(Some("offline"), Some("online"), Some(false)).effective_status(),
        "online"
    );
    assert_eq!(
        sample_node(Some("maintenance"), Some(""), Some(false)).effective_status(),
        "maintenance"
    );
    assert_eq!(
        sample_node(Some(""), None, Some(true)).effective_status(),
        "online"
    );
    assert_eq!(
        sample_node(None, None, Some(false)).effective_status(),
        "offline"
    );
    assert_eq!(sample_node(None, None, None).effective_status(), "offline");
}

#[test]
fn typify_schema_types_enforce_contract_and_reject_unknown_fields() {
    let envelope: ApiErrorEnvelope = serde_json::from_value(json!({
        "success": false,
        "error": {
            "code": "FORBIDDEN",
            "message": "Denied",
            "details": { "scope": "servers.write" }
        }
    }))
    .unwrap();
    assert!(!envelope.success);
    assert_eq!(envelope.error.code, "FORBIDDEN");
    assert_eq!(envelope.error.message, "Denied");

    assert!(serde_json::from_value::<ApiErrorEnvelope>(json!({
        "success": false,
        "error": { "code": "ERR", "message": "x" },
        "extra": true
    }))
    .is_err());

    let req = LoginRequest {
        username: "operator".to_string(),
        password: "demo-password".to_string(),
    };
    let encoded = serde_json::to_value(&req).unwrap();
    assert_eq!(encoded["username"], "operator");

    let health: PublicHealth = serde_json::from_value(json!({
        "status": "ok",
        "timestamp": "2026-05-01T10:00:00Z"
    }))
    .unwrap();
    assert_eq!(health.status, "ok");
}

#[test]
fn sensitive_response_types_redact_secrets_in_debug_output() {
    let login: LoginResponse = serde_json::from_value(json!({
        "accessToken": "super-secret-jwt-value",
        "refreshToken": "super-secret-refresh-value",
        "twoFactorToken": "super-secret-2fa-value",
        "recoveryKey": "super-secret-recovery-value"
    }))
    .unwrap();
    let login_dbg = format!("{:?}", login);
    assert!(!login_dbg.contains("super-secret-jwt-value"));
    assert!(!login_dbg.contains("super-secret-refresh-value"));
    assert!(!login_dbg.contains("super-secret-2fa-value"));
    assert!(!login_dbg.contains("super-secret-recovery-value"));
    assert!(login_dbg.contains("[REDACTED]"));

    let empty_login: LoginResponse = serde_json::from_value(json!({})).unwrap();
    assert!(!format!("{:?}", empty_login).contains("[REDACTED]"));

    let node_token = NodeRegistrationToken {
        token: "reg-secret-999".to_string(),
        expires_at: Some("2026-05-02T00:00:00Z".to_string()),
        instructions: None,
    };
    let node_dbg = format!("{:?}", node_token);
    assert!(!node_dbg.contains("reg-secret-999"));
    assert!(node_dbg.contains("[REDACTED]"));

    let api_key = CreatedApiKeyInfo {
        id: "key_1".to_string(),
        name: "ci".to_string(),
        key: "ak_live_secret_value".to_string(),
        key_prefix: "ak_live".to_string(),
        permissions: vec!["servers.read".to_string()],
        expires_at: None,
        last_used_at: None,
        created_at: "2026-05-01T00:00:00Z".to_string(),
    };
    let key_dbg = format!("{:?}", api_key);
    assert!(!key_dbg.contains("ak_live_secret_value"));
    assert!(key_dbg.contains("[REDACTED]"));
}

#[test]
fn request_structs_skip_empty_optional_fields_on_serialization() {
    let create_srv = CreateServerRequest {
        name: "survival-1".to_string(),
        node_id: None,
        software: Some("paper".to_string()),
        version: None,
        port: None,
        memory: Some(2048),
        disk: None,
        cores: None,
        max_players: None,
        template_id: None,
        proxy_mode: None,
        java_path: None,
        jvm_args: vec![],
        server_args: vec![],
        auto_start: None,
        auto_start_on_boot: None,
        restart_on_crash: None,
    };
    let srv_json = serde_json::to_value(&create_srv).unwrap();
    assert_eq!(srv_json["name"], "survival-1");
    assert_eq!(srv_json["software"], "paper");
    assert!(srv_json.get("nodeId").is_none());
    assert!(srv_json.get("jvmArgs").is_none());

    let create_node = CreateNodeRequest {
        name: "eu-1".to_string(),
        hostname: "eu-1.example.com".to_string(),
        resources: CreateNodeResources {
            memory: 8192,
            disk: 51200,
        },
        location: None,
        tags: vec![],
    };
    let node_json = serde_json::to_value(&create_node).unwrap();
    assert!(node_json.get("location").is_none());
    assert!(node_json.get("tags").is_none());

    let transfer = AeroTransferRequest {
        uuid: "00000000-0000-0000-0000-000000000001".to_string(),
        proxy_server_name: Some("lobby-1".to_string()),
        server_id: None,
        server_name: None,
        group_id: None,
        group_name: None,
    };
    let transfer_json = serde_json::to_value(&transfer).unwrap();
    assert_eq!(transfer_json["proxyServerName"], "lobby-1");
    assert!(transfer_json.get("serverId").is_none());
}

#[test]
fn serde_aliases_defaults_and_flattened_fields_deserialize_cleanly() {
    let log_entry: SystemLogEntry = serde_json::from_value(json!({
        "id": "log_1",
        "source": "panel",
        "level": "error",
        "message": "boom",
        "stack": "at main.rs:1",
        "timestamp": "2026-05-01T10:00:00Z"
    }))
    .unwrap();
    assert_eq!(log_entry.stack_trace.as_deref(), Some("at main.rs:1"));

    let cleanup: JobCleanupResult = serde_json::from_value(json!({ "deleted": 7 })).unwrap();
    assert_eq!(cleanup.count, 7);

    let daemon_health: DaemonHealthResult = serde_json::from_value(json!({
        "healthy": true,
        "checks": { "disk": "ok" },
        "latencyMs": 12
    }))
    .unwrap();
    assert!(daemon_health.healthy);
    assert_eq!(daemon_health.extra.get("latencyMs"), Some(&json!(12)));

    let scaling: GroupScalingConfig = serde_json::from_value(json!({})).unwrap();
    assert!(!scaling.enabled);
    assert_eq!(scaling.min_instances, 0);

    let selector = GroupNodeSelector::default();
    assert_eq!(serde_json::to_value(&selector).unwrap(), json!({}));

    let _: ConsoleCommandResult = serde_json::from_value(json!({})).unwrap();
    let _: ProxyChildrenResponse = serde_json::from_value(json!({})).unwrap();
    let _: DetailedHealth = serde_json::from_value(json!({ "status": "ok" })).unwrap();
    let _: Template = serde_json::from_value(json!({ "id": "t1", "name": "Base" })).unwrap();
    let _: TemplateFilesResult = serde_json::from_value(json!({})).unwrap();
    let _: ServerGroup = serde_json::from_value(json!({ "id": "g1", "name": "Lobby" })).unwrap();
    let _: ServerFileEntry = serde_json::from_value(json!({})).unwrap();
    let _: FileContentResponse = serde_json::from_value(json!({})).unwrap();
    let _: SetupStatus =
        serde_json::from_value(json!({ "setupRequired": false, "adminExists": true })).unwrap();
    let _: AuditLogList = serde_json::from_value(json!({})).unwrap();
    let _: ServerBackup = serde_json::from_value(json!({})).unwrap();
    let _: AelionPluginsResponse = serde_json::from_value(json!({})).unwrap();
    let _: CustomPluginSourcesResponse = serde_json::from_value(json!({})).unwrap();
    let _: AeroRotateTokensResponse = serde_json::from_value(json!({})).unwrap();
}

#[test]
fn streaming_and_custom_plugin_types_normalize_enums_and_redact_secrets() {
    for (raw, expected) in [
        (json!("CONSOLE_LINE_STDOUT"), "stdout"),
        (json!("CONSOLE_LINE_STDERR"), "stderr"),
        (json!("CONSOLE_LINE_SYSTEM"), "system"),
        (json!("CONSOLE_LINE_COMMAND"), "command"),
        (json!(1), "stdout"),
        (json!(2), "stderr"),
        (json!(3), "system"),
        (json!(4), "command"),
        (json!(null), "stdout"),
    ] {
        let line: ConsoleLine = serde_json::from_value(json!({
            "serverId": "srv_1",
            "type": raw,
            "content": "hello"
        }))
        .unwrap();
        assert_eq!(line.normalized_type(), expected);
    }

    let str_log: StreamLogEntry = serde_json::from_value(json!({
        "id": "l1",
        "source": "LOG_SOURCE_DAEMON",
        "level": "LOG_LEVEL_ERROR",
        "message": "oops",
        "timestamp": "2026-05-01T12:00:00Z"
    }))
    .unwrap();
    let converted = str_log.into_system_log_entry();
    assert_eq!(converted.source, "daemon");
    assert_eq!(converted.level, "error");

    for (num, expected_level) in [
        (1, "debug"),
        (2, "info"),
        (3, "warn"),
        (4, "error"),
        (5, "fatal"),
        (99, "info"),
    ] {
        let entry: StreamLogEntry = serde_json::from_value(json!({
            "level": num,
            "source": num
        }))
        .unwrap();
        assert_eq!(entry.normalized_level(), expected_level);
    }
    for (num, expected_src) in [
        (1, "backend"),
        (2, "daemon"),
        (3, "database"),
        (4, "api"),
        (5, "rpc"),
        (6, "client"),
        (7, "node"),
        (8, "server"),
        (9, "jobs"),
        (10, "system"),
        (0, "system"),
    ] {
        let entry: StreamLogEntry = serde_json::from_value(json!({ "source": num })).unwrap();
        assert_eq!(entry.normalized_source(), expected_src);
    }
    let default_log: StreamLogEntry = serde_json::from_value(json!({})).unwrap();
    assert_eq!(default_log.normalized_level(), "info");
    assert_eq!(default_log.normalized_source(), "system");

    let gh_src: CustomPluginSource = serde_json::from_value(json!({
        "id": "p1",
        "provider": "",
        "githubRepo": "org/repo"
    }))
    .unwrap();
    assert_eq!(gh_src.effective_provider(), "github");
    assert_eq!(gh_src.display_target(), "org/repo");

    let fj_src: CustomPluginSource = serde_json::from_value(json!({
        "id": "p2",
        "provider": "forgejo",
        "baseUrl": "https://git.example.com/",
        "repo": "team/plug"
    }))
    .unwrap();
    assert_eq!(fj_src.display_target(), "https://git.example.com/team/plug");

    let fj_base_only: CustomPluginSource = serde_json::from_value(json!({
        "id": "p2b",
        "provider": "forgejo",
        "baseUrl": "https://git.example.com"
    }))
    .unwrap();
    assert_eq!(fj_base_only.display_target(), "https://git.example.com");

    let fj_repo_only: CustomPluginSource = serde_json::from_value(json!({
        "id": "p2c",
        "provider": "forgejo",
        "repo": "team/plug"
    }))
    .unwrap();
    assert_eq!(fj_repo_only.display_target(), "team/plug");

    let mvn_src: CustomPluginSource = serde_json::from_value(json!({
        "id": "p3",
        "provider": "maven",
        "mavenRepoUrl": "https://maven.example.com/releases",
        "groupId": "com.example"
    }))
    .unwrap();
    assert_eq!(
        mvn_src.display_target(),
        "com.example (https://maven.example.com/releases)"
    );

    let mvn_url_only: CustomPluginSource = serde_json::from_value(json!({
        "id": "p3b",
        "provider": "maven",
        "mavenRepoUrl": "https://maven.example.com/releases"
    }))
    .unwrap();
    assert_eq!(
        mvn_url_only.display_target(),
        "https://maven.example.com/releases"
    );

    let mvn_group_only: CustomPluginSource = serde_json::from_value(json!({
        "id": "p3c",
        "provider": "maven",
        "groupId": "com.example"
    }))
    .unwrap();
    assert_eq!(mvn_group_only.display_target(), "com.example");

    let upsert = CustomPluginSourceUpsertRequest {
        id: "mvn-1".to_string(),
        display_name: "Maven 1".to_string(),
        provider: "maven".to_string(),
        github_repo: None,
        base_url: None,
        repo: None,
        maven_repo_url: Some("https://maven.example.com/private".to_string()),
        group_id: Some("com.example".to_string()),
        artifacts: std::collections::BTreeMap::new(),
        classifier: None,
        pinned_version: None,
        username_env: None,
        username: Some("secret-maven-user".to_string()),
        token_env: None,
        token: Some("secret-maven-pat".to_string()),
        clear_token: None,
        clear_username: None,
        softwares: vec!["PAPER".to_string()],
        asset_prefixes: std::collections::BTreeMap::new(),
        cleanup_prefix: std::collections::BTreeMap::new(),
        enabled: true,
        auto_install: false,
    };
    let dbg = format!("{:?}", upsert);
    assert!(!dbg.contains("secret-maven-user"));
    assert!(!dbg.contains("secret-maven-pat"));
    assert!(dbg.contains("[REDACTED]"));

    let display = upsert.redacted_for_display();
    assert_eq!(display["username"], "[REDACTED]");
    assert_eq!(display["token"], "[REDACTED]");
}

#[test]
fn normalize_proto_status_helpers_cover_strings_and_numbers() {
    use super::{
        normalize_proto_node_status, normalize_proto_server_status,
        CreateNotificationChannelRequest,
    };

    assert_eq!(
        normalize_proto_server_status(Some(&serde_json::json!("SERVER_STATUS_RUNNING"))),
        "running"
    );
    assert_eq!(
        normalize_proto_server_status(Some(&serde_json::json!(1))),
        "stopped"
    );
    assert_eq!(
        normalize_proto_server_status(Some(&serde_json::json!(2))),
        "starting"
    );
    assert_eq!(
        normalize_proto_server_status(Some(&serde_json::json!(3))),
        "running"
    );
    assert_eq!(
        normalize_proto_server_status(Some(&serde_json::json!(4))),
        "stopping"
    );
    assert_eq!(
        normalize_proto_server_status(Some(&serde_json::json!(5))),
        "crashed"
    );
    assert_eq!(
        normalize_proto_server_status(Some(&serde_json::json!(6))),
        "restarting"
    );
    assert_eq!(
        normalize_proto_server_status(Some(&serde_json::json!(7))),
        "error"
    );
    assert_eq!(
        normalize_proto_server_status(Some(&serde_json::json!(8))),
        "provisioning"
    );
    assert_eq!(normalize_proto_server_status(None), "unknown");

    assert_eq!(
        normalize_proto_node_status(Some(&serde_json::json!("NODE_LIVE_STATUS_ONLINE"))),
        "online"
    );
    assert_eq!(
        normalize_proto_node_status(Some(&serde_json::json!(
            "PERSISTED_NODE_STATUS_MAINTENANCE"
        ))),
        "maintenance"
    );
    assert_eq!(
        normalize_proto_node_status(Some(&serde_json::json!(1))),
        "online"
    );
    assert_eq!(
        normalize_proto_node_status(Some(&serde_json::json!(2))),
        "offline"
    );
    assert_eq!(
        normalize_proto_node_status(Some(&serde_json::json!(3))),
        "maintenance"
    );
    assert_eq!(
        normalize_proto_node_status(Some(&serde_json::json!(4))),
        "error"
    );
    assert_eq!(normalize_proto_node_status(None), "offline");

    let req = CreateNotificationChannelRequest {
        name: "ops".to_string(),
        channel_type: "webhook".to_string(),
        url: "https://hooks.example.com/secret".to_string(),
        secret: Some("hmac-secret".to_string()),
        events: vec![],
        enabled: true,
        min_severity: None,
        cooldown_sec: None,
    };
    let dbg = format!("{:?}", req);
    assert!(!dbg.contains("hmac-secret"));
    assert!(!dbg.contains("hooks.example.com"));
}

#[test]
fn server_update_unit_request_serialization_and_redaction() {
    use super::UpdateServerRequest;
    use std::collections::BTreeMap;

    let empty = UpdateServerRequest::default();
    assert!(empty.is_empty());
    assert_eq!(serde_json::to_value(&empty).unwrap(), json!({}));

    let mut env = BTreeMap::new();
    env.insert("REGION".to_string(), "eu-west".to_string());
    env.insert("DB_PASS".to_string(), "top-secret-password".to_string());

    let req = UpdateServerRequest {
        name: Some("Lobby-2".to_string()),
        proxy_mode: Some(true),
        memory: Some(4096),
        disk: Some(20480),
        cores: Some(4.0),
        max_players: Some(150),
        auto_start: Some(true),
        auto_start_on_boot: Some(false),
        restart_on_crash: Some(true),
        max_restarts: Some(3),
        jvm_args: Some(vec!["-XX:+UseG1GC".to_string()]),
        server_args: Some(vec!["nogui".to_string()]),
        environment: Some(env),
    };
    assert!(!req.is_empty());

    let serialized = serde_json::to_value(&req).unwrap();
    assert_eq!(
        serialized,
        json!({
            "name": "Lobby-2",
            "proxyMode": true,
            "memory": 4096,
            "disk": 20480,
            "cores": 4.0,
            "maxPlayers": 150,
            "autoStart": true,
            "autoStartOnBoot": false,
            "restartOnCrash": true,
            "maxRestarts": 3,
            "jvmArgs": ["-XX:+UseG1GC"],
            "serverArgs": ["nogui"],
            "environment": {
                "DB_PASS": "top-secret-password",
                "REGION": "eu-west"
            }
        })
    );

    let partial = UpdateServerRequest {
        memory: Some(4096),
        cores: Some(2.5),
        ..Default::default()
    };
    assert_eq!(
        serde_json::to_value(&partial).unwrap(),
        json!({
            "memory": 4096,
            "cores": 2.5
        })
    );

    let dbg = format!("{:?}", req);
    assert!(dbg.contains("REGION"));
    assert!(dbg.contains("DB_PASS"));
    assert!(!dbg.contains("top-secret-password"));
}
