use super::{
    format_uptime, map_console_key, render_dashboard, run, run_top_loop, PanelEventStream,
    TopKeyAction, TopSort, TopState,
};
use crate::api::ApiClient;
use crate::cli::{CommandContext, GlobalArgs, TopArgs};
use crate::commands::test_support::{
    cleanup_config, init_test_output, node_fixture, save_authenticated_config, server_fixture,
    success_envelope, test_context,
};
use crate::config::{AuthKind, Config};
use crate::error::{CliError, Result};
use crate::types::{
    Node, PanelEvent, RpcErrorDetail, Server, ServerGroup, StreamEntityRef, StreamNodeHeartbeat,
    StreamNodeResources, StreamNodeStatusEvent, StreamServerStats, StreamServerStatusEvent,
};
use console::Key;
use serde_json::json;
use std::collections::VecDeque;
use tempfile::tempdir;
use tokio::sync::mpsc;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn sample_nodes() -> Vec<Node> {
    vec![
        serde_json::from_value(node_fixture("node_1")).unwrap(),
        serde_json::from_value(json!({
            "id": "node_2",
            "name": "Node Beta",
            "hostname": "node-beta.local",
            "status": "maintenance",
            "isDraining": true,
            "resources": { "cpu": 42.5, "memory": 16384, "disk": 100000 },
            "allocatedResources": { "cpu": 4.0, "memory": 8192, "disk": 40000 },
            "createdAt": "2026-05-01T10:00:00Z"
        }))
        .unwrap(),
    ]
}

fn sample_servers() -> Vec<Server> {
    vec![
        serde_json::from_value(server_fixture("srv_1")).unwrap(),
        serde_json::from_value(json!({
            "id": "srv_2",
            "name": "Survival-1",
            "groupId": "grp_2",
            "nodeId": "node_2",
            "type": "paper",
            "status": "running",
            "currentPlayers": 12,
            "maxPlayers": 50,
            "memory": 4096,
            "createdAt": "2026-05-01T10:00:00Z"
        }))
        .unwrap(),
    ]
}

fn sample_groups() -> Vec<ServerGroup> {
    vec![serde_json::from_value(json!({
        "id": "grp_2",
        "name": "Survival",
        "type": "game",
        "templateId": "tpl_1",
        "status": "active",
        "mode": "dynamic",
        "servers": ["srv_2"],
        "createdAt": "2026-05-01T10:00:00Z"
    }))
    .unwrap()]
}

#[test]
fn top_state_snapshot_filtering_sorting_and_events() {
    let mut state = TopState::from_snapshot(
        None,
        None,
        sample_nodes(),
        sample_servers(),
        sample_groups(),
        "live",
    );

    let summary = state.summary();
    assert_eq!(summary.nodes_total, 2);
    assert_eq!(summary.nodes_online, 1);
    assert_eq!(summary.servers_total, 2);
    assert_eq!(summary.servers_running, 2);
    assert_eq!(summary.total_players, 15);
    assert_eq!(summary.max_players, 70);

    // Apply all PanelEvent variants
    state.apply_panel_event(PanelEvent {
        server_stats: Some(StreamServerStats {
            server_id: "srv_1".to_string(),
            cpu: 35.4,
            memory: 1024,
            memory_max: 2048,
            tps: Some(19.9),
            players: 8,
            uptime: 7265,
        }),
        ..Default::default()
    });
    state.apply_panel_event(PanelEvent {
        server_status_changed: Some(StreamServerStatusEvent {
            server_id: "srv_1".to_string(),
            status: Some(json!("SERVER_STATUS_RUNNING")),
            reason: None,
        }),
        ..Default::default()
    });
    state.apply_panel_event(PanelEvent {
        server_created: Some(StreamEntityRef {
            id: "srv_3".to_string(),
            name: "BedWars-1".to_string(),
            node_id: Some("node_1".to_string()),
            group_id: Some("grp_2".to_string()),
            status: Some(json!("running")),
            current_players: Some(25),
            max_players: Some(32),
            memory: Some(2048),
            ..Default::default()
        }),
        ..Default::default()
    });
    state.apply_panel_event(PanelEvent {
        node_heartbeat: Some(StreamNodeHeartbeat {
            node_id: "node_1".to_string(),
            status: Some(json!("NODE_LIVE_STATUS_ONLINE")),
            resources: Some(StreamNodeResources {
                cpu: 55.2,
                memory: 8192,
                disk: 50000,
            }),
            allocated_resources: Some(StreamNodeResources {
                cpu: 2.0,
                memory: 4096,
                disk: 20000,
            }),
            running_servers: vec!["srv_1".to_string(), "srv_3".to_string()],
        }),
        ..Default::default()
    });
    state.apply_panel_event(PanelEvent {
        node_status_changed: Some(StreamNodeStatusEvent {
            node_id: "node_2".to_string(),
            status: Some(json!(3)),
        }),
        ..Default::default()
    });
    state.apply_panel_event(PanelEvent {
        node_disconnected: Some("node_2".to_string()),
        ..Default::default()
    });
    state.apply_panel_event(PanelEvent {
        node_connected: Some("node_2".to_string()),
        ..Default::default()
    });
    state.apply_panel_event(PanelEvent {
        node_updated: Some(StreamEntityRef {
            id: "node_2".to_string(),
            name: "Node Beta Renamed".to_string(),
            is_draining: Some(true),
            status: Some(json!("maintenance")),
            ..Default::default()
        }),
        ..Default::default()
    });
    state.apply_panel_event(PanelEvent {
        group_updated: Some(StreamEntityRef {
            id: "grp_2".to_string(),
            name: "Survival-EU".to_string(),
            ..Default::default()
        }),
        ..Default::default()
    });
    state.apply_panel_event(PanelEvent {
        error: Some(RpcErrorDetail {
            code: "WARN".to_string(),
            message: "transient warning".to_string(),
        }),
        ..Default::default()
    });

    assert_eq!(state.servers.len(), 3);
    assert_eq!(state.servers["srv_2"].group_name, "Survival-EU");
    assert_eq!(state.nodes["node_2"].name, "Node Beta Renamed");
    assert_eq!(state.last_error.as_deref(), Some("transient warning"));

    // Cycle through every TopSort mode
    let mut sort = TopSort::Name;
    for _ in 0..7 {
        state.sort = sort;
        assert!(!state.filtered_sorted_servers().is_empty());
        assert!(!sort.label().is_empty());
        sort = sort.next();
    }
    assert_eq!(sort, TopSort::Name);

    // Filter mode key handling
    assert!(!state.handle_key_action(TopKeyAction::StartFilter));
    assert!(state.filter_mode);
    state.handle_key_action(TopKeyAction::FilterChar('s'));
    state.handle_key_action(TopKeyAction::FilterChar('u'));
    state.handle_key_action(TopKeyAction::FilterChar('x'));
    state.handle_key_action(TopKeyAction::FilterBackspace);
    state.handle_key_action(TopKeyAction::FilterConfirm);
    assert!(!state.filter_mode);
    assert_eq!(state.filter_query, "su");
    let filtered = state.filtered_sorted_servers();
    assert_eq!(filtered.len(), 2); // Survival-1 + BedWars-1 (group Survival-EU)

    let rendered = render_dashboard(&state, Some(1));
    assert!(rendered.contains("Aelion Cloud Fleet Monitor"));
    assert!(rendered.contains("Node Beta Renamed"));
    assert!(rendered.contains("DRAINING"));
    assert!(rendered.contains("... and 1 more server(s)"));

    state.handle_key_action(TopKeyAction::FilterCancel);
    assert!(state.filter_query.is_empty());
    assert!(!state.handle_key_action(TopKeyAction::CycleSort));
    assert!(!state.handle_key_action(TopKeyAction::Refresh));
    assert!(state.handle_key_action(TopKeyAction::Quit));

    // Delete server and group
    state.apply_panel_event(PanelEvent {
        server_deleted: Some("srv_3".to_string()),
        ..Default::default()
    });
    state.apply_panel_event(PanelEvent {
        group_deleted: Some("grp_2".to_string()),
        ..Default::default()
    });
    assert_eq!(state.servers.len(), 2);

    let snap = state.snapshot_output();
    assert_eq!(snap.nodes.len(), 2);
    assert_eq!(snap.servers.len(), 2);
}

#[test]
fn top_key_mapping_and_uptime_formatting() {
    assert_eq!(
        map_console_key(Key::Char('q'), false),
        Some(TopKeyAction::Quit)
    );
    assert_eq!(
        map_console_key(Key::Escape, false),
        Some(TopKeyAction::Quit)
    );
    assert_eq!(
        map_console_key(Key::Char('/'), false),
        Some(TopKeyAction::StartFilter)
    );
    assert_eq!(
        map_console_key(Key::Char('s'), false),
        Some(TopKeyAction::CycleSort)
    );
    assert_eq!(
        map_console_key(Key::Char('r'), false),
        Some(TopKeyAction::Refresh)
    );
    assert_eq!(map_console_key(Key::Char('x'), false), None);

    assert_eq!(
        map_console_key(Key::Enter, true),
        Some(TopKeyAction::FilterConfirm)
    );
    assert_eq!(
        map_console_key(Key::Escape, true),
        Some(TopKeyAction::FilterCancel)
    );
    assert_eq!(
        map_console_key(Key::Backspace, true),
        Some(TopKeyAction::FilterBackspace)
    );
    assert_eq!(
        map_console_key(Key::Char('a'), true),
        Some(TopKeyAction::FilterChar('a'))
    );
    assert_eq!(map_console_key(Key::ArrowUp, true), None);

    assert_eq!(format_uptime(None), "-");
    assert_eq!(format_uptime(Some(-5)), "-");
    assert_eq!(format_uptime(Some(42)), "42s");
    assert_eq!(format_uptime(Some(125)), "2m5s");
    assert_eq!(format_uptime(Some(7260)), "2h1m");
    assert_eq!(format_uptime(Some(90_000)), "1d1h");
}

struct FakePanelStream {
    items: VecDeque<Result<Option<PanelEvent>>>,
}

impl PanelEventStream for FakePanelStream {
    async fn next_event(&mut self) -> Result<Option<PanelEvent>> {
        self.items.pop_front().unwrap_or(Ok(None))
    }
}

#[tokio::test]
async fn run_top_loop_processes_events_and_quits_on_key() {
    let mut state = TopState::from_snapshot(
        None,
        None,
        sample_nodes(),
        sample_servers(),
        sample_groups(),
        "live",
    );
    let stream = FakePanelStream {
        items: VecDeque::from([
            Ok(Some(PanelEvent {
                server_stats: Some(StreamServerStats {
                    server_id: "srv_1".to_string(),
                    cpu: 12.0,
                    memory: 512,
                    memory_max: 2048,
                    tps: Some(20.0),
                    players: 5,
                    uptime: 60,
                }),
                ..Default::default()
            })),
            Ok(None),
        ]),
    };

    let (tx, rx) = mpsc::unbounded_channel();
    tx.send(Key::Char('s')).unwrap();
    tx.send(Key::Char('q')).unwrap();

    let mut cfg = Config::default();
    cfg.set_host("http://127.0.0.1:1").unwrap();
    let client = ApiClient::new(cfg);
    let args = TopArgs {
        interval: 500,
        once: false,
        ..Default::default()
    };
    let mut out = Vec::new();
    run_top_loop(&client, &args, &mut state, stream, rx, &mut out, false)
        .await
        .unwrap();
    let rendered = String::from_utf8(out).unwrap();
    assert!(rendered.contains("Aelion Cloud Fleet Monitor"));
}

#[tokio::test]
async fn run_top_loop_handles_stream_error_cleanly() {
    let mut state = TopState::from_snapshot(
        Some("node_1".to_string()),
        Some("group_1".to_string()),
        sample_nodes(),
        sample_servers(),
        sample_groups(),
        "live",
    );
    assert_eq!(state.nodes.len(), 1);
    assert_eq!(state.servers.len(), 1);

    let stream = FakePanelStream {
        items: VecDeque::from([Err(CliError::Network("stream closed".to_string()))]),
    };
    let (_tx, rx) = mpsc::unbounded_channel();
    let mut cfg = Config::default();
    cfg.set_host("http://127.0.0.1:1").unwrap();
    let client = ApiClient::new(cfg);
    let args = TopArgs {
        interval: 500,
        ..Default::default()
    };
    let mut out = Vec::new();
    run_top_loop(&client, &args, &mut state, stream, rx, &mut out, false)
        .await
        .unwrap();
    assert_eq!(state.connection_status, "error");
    assert!(state.last_error.is_some());
}

#[tokio::test]
async fn top_rejects_invalid_interval() {
    let dir = tempdir().unwrap();
    let ctx = test_context("http://127.0.0.1:1".to_string(), dir.path().join("c.json"));
    let err = run(
        &ctx,
        &TopArgs {
            interval: 50,
            once: true,
            ..Default::default()
        },
    )
    .await
    .unwrap_err();
    assert!(matches!(err, CliError::Config(_)));
}

#[tokio::test]
async fn top_once_snapshot_fetches_fleet_via_rest() {
    init_test_output();
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/api/nodes"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(success_envelope(json!([node_fixture("node_1")]))),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/servers"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(success_envelope(json!([server_fixture("srv_1")]))),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/groups"))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_envelope(json!([]))))
        .mount(&server)
        .await;

    let dir = tempdir().unwrap();
    let cfg_path = dir.path().join("config.json");
    save_authenticated_config(&cfg_path, &server.uri(), AuthKind::Jwt, "tok_top");

    let json_ctx = test_context(server.uri(), cfg_path.clone());
    run(
        &json_ctx,
        &TopArgs {
            node: Some("node_1".to_string()),
            group: Some("group_1".to_string()),
            interval: 1000,
            once: true,
        },
    )
    .await
    .unwrap();

    let human_ctx = CommandContext::new(GlobalArgs {
        host: Some(server.uri()),
        config: Some(cfg_path.clone()),
        json: false,
        quiet: true,
        no_color: true,
        ..Default::default()
    });
    run(
        &human_ctx,
        &TopArgs {
            interval: 1000,
            once: true,
            ..Default::default()
        },
    )
    .await
    .unwrap();

    cleanup_config(&cfg_path);
}
