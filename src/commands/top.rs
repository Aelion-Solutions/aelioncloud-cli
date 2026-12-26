use crate::api::{ApiClient, ConnectStream};
use crate::cli::{CommandContext, TopArgs};
use crate::error::{CliError, Result};
use crate::types::{
    normalize_proto_node_status, normalize_proto_server_status, Node, PanelEvent,
    PanelSubscribeRequest, Server, ServerGroup,
};
use crate::utils::{create_spinner, format_bytes, print_json};
use colored::Colorize;
use console::{Key, Term};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::io::{IsTerminal, Write};
use std::time::Duration;
use tokio::sync::mpsc;

const PANEL_SUBSCRIBE_PROCEDURE: &str = "/rpc/aelion.cloud.v2.PanelService/Subscribe";

pub(crate) trait PanelEventStream {
    fn next_event(&mut self) -> impl Future<Output = Result<Option<PanelEvent>>>;
}

impl PanelEventStream for ConnectStream {
    fn next_event(&mut self) -> impl Future<Output = Result<Option<PanelEvent>>> {
        self.next_message::<PanelEvent>()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum TopSort {
    #[default]
    Name,
    Status,
    Players,
    Cpu,
    Memory,
    Tps,
    Uptime,
}

impl TopSort {
    pub(crate) fn next(self) -> Self {
        match self {
            Self::Name => Self::Status,
            Self::Status => Self::Players,
            Self::Players => Self::Cpu,
            Self::Cpu => Self::Memory,
            Self::Memory => Self::Tps,
            Self::Tps => Self::Uptime,
            Self::Uptime => Self::Name,
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::Status => "status",
            Self::Players => "players",
            Self::Cpu => "cpu",
            Self::Memory => "ram",
            Self::Tps => "tps",
            Self::Uptime => "uptime",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TopKeyAction {
    Quit,
    CycleSort,
    StartFilter,
    FilterChar(char),
    FilterBackspace,
    FilterConfirm,
    FilterCancel,
    Refresh,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TopNodeRow {
    pub id: String,
    pub name: String,
    pub status: String,
    pub draining: bool,
    pub cpu_percent: Option<f64>,
    pub memory_total_mb: Option<f64>,
    pub memory_allocated_mb: Option<f64>,
    pub running_servers: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TopServerRow {
    pub id: String,
    pub name: String,
    pub node_id: Option<String>,
    pub group_id: Option<String>,
    pub group_name: String,
    pub status: String,
    pub players: i64,
    pub max_players: i64,
    pub cpu_percent: Option<f64>,
    pub memory_mb: Option<i64>,
    pub memory_max_mb: Option<i64>,
    pub tps: Option<f64>,
    pub uptime_sec: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TopFleetSummary {
    pub nodes_online: usize,
    pub nodes_total: usize,
    pub servers_running: usize,
    pub servers_total: usize,
    pub total_players: i64,
    pub max_players: i64,
    pub connection_status: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TopSnapshotOutput {
    pub summary: TopFleetSummary,
    pub nodes: Vec<TopNodeRow>,
    pub servers: Vec<TopServerRow>,
}

#[derive(Debug, Clone)]
pub(crate) struct TopState {
    pub node_filter: Option<String>,
    pub group_filter: Option<String>,
    pub nodes: BTreeMap<String, TopNodeRow>,
    pub servers: BTreeMap<String, TopServerRow>,
    pub group_names: HashMap<String, String>,
    pub sort: TopSort,
    pub filter_query: String,
    pub filter_mode: bool,
    pub connection_status: String,
    pub last_error: Option<String>,
}

impl TopState {
    pub(crate) fn from_snapshot(
        node_filter: Option<String>,
        group_filter: Option<String>,
        nodes: Vec<Node>,
        servers: Vec<Server>,
        groups: Vec<ServerGroup>,
        connection_status: &str,
    ) -> Self {
        let mut group_names = HashMap::new();
        for g in groups {
            group_names.insert(g.id, g.name);
        }

        let mut server_counts: HashMap<String, usize> = HashMap::new();
        let mut server_map = BTreeMap::new();
        for srv in servers {
            if let Some(ref nf) = node_filter {
                if srv.node_id.as_deref() != Some(nf.as_str()) {
                    continue;
                }
            }
            if let Some(ref gf) = group_filter {
                if srv.group_id.as_deref() != Some(gf.as_str()) {
                    continue;
                }
            }
            let status = srv.effective_status().to_ascii_lowercase();
            if status == "running" || status == "online" {
                if let Some(nid) = srv.node_id.as_ref() {
                    *server_counts.entry(nid.clone()).or_insert(0) += 1;
                }
            }
            let group_name = srv
                .group
                .as_ref()
                .map(|g| g.name.clone())
                .or_else(|| {
                    srv.group_id
                        .as_ref()
                        .and_then(|gid| group_names.get(gid).cloned())
                })
                .or_else(|| srv.group_id.clone())
                .unwrap_or_else(|| "-".to_string());
            server_map.insert(
                srv.id.clone(),
                TopServerRow {
                    id: srv.id,
                    name: srv.name,
                    node_id: srv.node_id,
                    group_id: srv.group_id,
                    group_name,
                    status,
                    players: srv.current_players.unwrap_or(0.0) as i64,
                    max_players: srv.max_players.unwrap_or(0.0) as i64,
                    cpu_percent: None,
                    memory_mb: None,
                    memory_max_mb: srv.memory.map(|m| m as i64),
                    tps: None,
                    uptime_sec: None,
                },
            );
        }

        let mut node_map = BTreeMap::new();
        for node in nodes {
            if let Some(ref nf) = node_filter {
                if node.id != *nf {
                    continue;
                }
            }
            let running = server_counts.get(&node.id).copied().unwrap_or(0);
            node_map.insert(
                node.id.clone(),
                TopNodeRow {
                    id: node.id.clone(),
                    name: node.name.clone(),
                    status: node.effective_status().to_ascii_lowercase(),
                    draining: node.is_draining.unwrap_or(false),
                    cpu_percent: node.resources.as_ref().and_then(|r| r.cpu),
                    memory_total_mb: node.resources.as_ref().and_then(|r| r.memory),
                    memory_allocated_mb: node.allocated_resources.as_ref().and_then(|r| r.memory),
                    running_servers: running,
                },
            );
        }

        Self {
            node_filter,
            group_filter,
            nodes: node_map,
            servers: server_map,
            group_names,
            sort: TopSort::Name,
            filter_query: String::new(),
            filter_mode: false,
            connection_status: connection_status.to_string(),
            last_error: None,
        }
    }

    pub(crate) fn apply_panel_event(&mut self, event: PanelEvent) {
        if let Some(err) = event.error {
            if !err.message.trim().is_empty() {
                self.last_error = Some(err.message);
            }
        }

        if let Some(stats) = event.server_stats {
            if let Some(row) = self.servers.get_mut(&stats.server_id) {
                row.cpu_percent = Some(stats.cpu);
                row.memory_mb = Some(stats.memory);
                if stats.memory_max > 0 {
                    row.memory_max_mb = Some(stats.memory_max);
                }
                if let Some(tps) = stats.tps {
                    row.tps = Some(tps);
                }
                row.players = stats.players;
                row.uptime_sec = Some(stats.uptime);
            }
        }

        if let Some(ev) = event.server_status_changed {
            if let Some(row) = self.servers.get_mut(&ev.server_id) {
                row.status = normalize_proto_server_status(ev.status.as_ref());
            }
        }

        if let Some(srv) = event.server_created.or(event.server_updated) {
            if !srv.id.is_empty() {
                let matches_node = self
                    .node_filter
                    .as_deref()
                    .is_none_or(|nf| srv.node_id.as_deref() == Some(nf));
                let matches_group = self
                    .group_filter
                    .as_deref()
                    .is_none_or(|gf| srv.group_id.as_deref() == Some(gf));
                if matches_node && matches_group {
                    let group_name = srv
                        .group_id
                        .as_ref()
                        .and_then(|gid| self.group_names.get(gid).cloned())
                        .or_else(|| srv.group_id.clone())
                        .unwrap_or_else(|| "-".to_string());
                    let status = normalize_proto_server_status(
                        srv.live_status.as_ref().or(srv.status.as_ref()),
                    );
                    let entry =
                        self.servers
                            .entry(srv.id.clone())
                            .or_insert_with(|| TopServerRow {
                                id: srv.id.clone(),
                                name: srv.name.clone(),
                                node_id: srv.node_id.clone(),
                                group_id: srv.group_id.clone(),
                                group_name: group_name.clone(),
                                status: status.clone(),
                                players: srv.current_players.unwrap_or(0),
                                max_players: srv.max_players.unwrap_or(0),
                                cpu_percent: None,
                                memory_mb: None,
                                memory_max_mb: srv.memory,
                                tps: None,
                                uptime_sec: None,
                            });
                    if !srv.name.is_empty() {
                        entry.name = srv.name;
                    }
                    if srv.node_id.is_some() {
                        entry.node_id = srv.node_id;
                    }
                    if srv.group_id.is_some() {
                        entry.group_id = srv.group_id;
                        entry.group_name = group_name;
                    }
                    if status != "unknown" {
                        entry.status = status;
                    }
                    if let Some(p) = srv.current_players {
                        entry.players = p;
                    }
                    if let Some(mp) = srv.max_players {
                        entry.max_players = mp;
                    }
                    if let Some(mem) = srv.memory {
                        entry.memory_max_mb = Some(mem);
                    }
                }
            }
        }

        if let Some(deleted_id) = event.server_deleted {
            self.servers.remove(&deleted_id);
        }

        if let Some(hb) = event.node_heartbeat {
            let matches_node = self
                .node_filter
                .as_deref()
                .is_none_or(|nf| hb.node_id == nf);
            if matches_node && !hb.node_id.is_empty() {
                let status = normalize_proto_node_status(hb.status.as_ref());
                let entry = self
                    .nodes
                    .entry(hb.node_id.clone())
                    .or_insert_with(|| TopNodeRow {
                        id: hb.node_id.clone(),
                        name: hb.node_id.clone(),
                        status: status.clone(),
                        draining: false,
                        cpu_percent: None,
                        memory_total_mb: None,
                        memory_allocated_mb: None,
                        running_servers: 0,
                    });
                entry.status = status;
                if let Some(res) = hb.resources {
                    entry.cpu_percent = Some(res.cpu);
                    if res.memory > 0 {
                        entry.memory_total_mb = Some(res.memory as f64);
                    }
                }
                if let Some(alloc) = hb.allocated_resources {
                    entry.memory_allocated_mb = Some(alloc.memory as f64);
                }
                entry.running_servers = hb.running_servers.len();
            }
        }

        if let Some(ev) = event.node_status_changed {
            if let Some(node) = self.nodes.get_mut(&ev.node_id) {
                node.status = normalize_proto_node_status(ev.status.as_ref());
            }
        }

        if let Some(node_id) = event.node_connected {
            if let Some(node) = self.nodes.get_mut(&node_id) {
                node.status = "online".to_string();
            }
        }

        if let Some(node_id) = event.node_disconnected {
            if let Some(node) = self.nodes.get_mut(&node_id) {
                node.status = "offline".to_string();
            }
        }

        if let Some(node) = event.node_updated {
            if let Some(existing) = self.nodes.get_mut(&node.id) {
                if !node.name.is_empty() {
                    existing.name = node.name;
                }
                if let Some(draining) = node.is_draining {
                    existing.draining = draining;
                }
                let st =
                    normalize_proto_node_status(node.live_status.as_ref().or(node.status.as_ref()));
                if st != "offline" || node.is_connected == Some(false) {
                    existing.status = st;
                }
            }
        }

        if let Some(grp) = event.group_created.or(event.group_updated) {
            if !grp.id.is_empty() && !grp.name.is_empty() {
                self.group_names.insert(grp.id.clone(), grp.name.clone());
                for srv in self.servers.values_mut() {
                    if srv.group_id.as_deref() == Some(grp.id.as_str()) {
                        srv.group_name = grp.name.clone();
                    }
                }
            }
        }

        if let Some(gid) = event.group_deleted {
            self.group_names.remove(&gid);
        }
    }

    /// Processes a keyboard action. Returns `true` if the TUI should quit.
    pub(crate) fn handle_key_action(&mut self, action: TopKeyAction) -> bool {
        match action {
            TopKeyAction::Quit => true,
            TopKeyAction::CycleSort => {
                self.sort = self.sort.next();
                false
            }
            TopKeyAction::StartFilter => {
                self.filter_mode = true;
                false
            }
            TopKeyAction::FilterChar(ch) => {
                if self.filter_mode {
                    self.filter_query.push(ch);
                }
                false
            }
            TopKeyAction::FilterBackspace => {
                if self.filter_mode {
                    self.filter_query.pop();
                }
                false
            }
            TopKeyAction::FilterConfirm => {
                self.filter_mode = false;
                false
            }
            TopKeyAction::FilterCancel => {
                self.filter_mode = false;
                self.filter_query.clear();
                false
            }
            TopKeyAction::Refresh => false,
        }
    }

    pub(crate) fn summary(&self) -> TopFleetSummary {
        let nodes_total = self.nodes.len();
        let nodes_online = self
            .nodes
            .values()
            .filter(|n| n.status.eq_ignore_ascii_case("online"))
            .count();
        let servers_total = self.servers.len();
        let servers_running = self
            .servers
            .values()
            .filter(|s| {
                s.status.eq_ignore_ascii_case("running") || s.status.eq_ignore_ascii_case("online")
            })
            .count();
        let total_players: i64 = self.servers.values().map(|s| s.players.max(0)).sum();
        let max_players: i64 = self.servers.values().map(|s| s.max_players.max(0)).sum();

        TopFleetSummary {
            nodes_online,
            nodes_total,
            servers_running,
            servers_total,
            total_players,
            max_players,
            connection_status: self.connection_status.clone(),
        }
    }

    pub(crate) fn filtered_sorted_servers(&self) -> Vec<&TopServerRow> {
        let needle = self.filter_query.trim().to_ascii_lowercase();
        let mut list: Vec<&TopServerRow> = self
            .servers
            .values()
            .filter(|s| {
                if needle.is_empty() {
                    return true;
                }
                s.name.to_ascii_lowercase().contains(&needle)
                    || s.id.to_ascii_lowercase().contains(&needle)
                    || s.group_name.to_ascii_lowercase().contains(&needle)
                    || s.status.to_ascii_lowercase().contains(&needle)
                    || s.node_id
                        .as_deref()
                        .is_some_and(|n| n.to_ascii_lowercase().contains(&needle))
            })
            .collect();

        match self.sort {
            TopSort::Name => list.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.cmp(&b.id))),
            TopSort::Status => {
                list.sort_by(|a, b| a.status.cmp(&b.status).then_with(|| a.name.cmp(&b.name)))
            }
            TopSort::Players => {
                list.sort_by(|a, b| b.players.cmp(&a.players).then_with(|| a.name.cmp(&b.name)))
            }
            TopSort::Cpu => list.sort_by(|a, b| {
                b.cpu_percent
                    .unwrap_or(-1.0)
                    .total_cmp(&a.cpu_percent.unwrap_or(-1.0))
                    .then_with(|| a.name.cmp(&b.name))
            }),
            TopSort::Memory => list.sort_by(|a, b| {
                b.memory_mb
                    .unwrap_or(-1)
                    .cmp(&a.memory_mb.unwrap_or(-1))
                    .then_with(|| a.name.cmp(&b.name))
            }),
            TopSort::Tps => list.sort_by(|a, b| {
                a.tps
                    .unwrap_or(99.0)
                    .total_cmp(&b.tps.unwrap_or(99.0))
                    .then_with(|| a.name.cmp(&b.name))
            }),
            TopSort::Uptime => list.sort_by(|a, b| {
                b.uptime_sec
                    .unwrap_or(-1)
                    .cmp(&a.uptime_sec.unwrap_or(-1))
                    .then_with(|| a.name.cmp(&b.name))
            }),
        }

        list
    }

    pub(crate) fn snapshot_output(&self) -> TopSnapshotOutput {
        TopSnapshotOutput {
            summary: self.summary(),
            nodes: self.nodes.values().cloned().collect(),
            servers: self
                .filtered_sorted_servers()
                .into_iter()
                .cloned()
                .collect(),
        }
    }
}

pub(crate) fn map_console_key(key: Key, filter_mode: bool) -> Option<TopKeyAction> {
    if filter_mode {
        return match key {
            Key::Enter => Some(TopKeyAction::FilterConfirm),
            Key::Escape => Some(TopKeyAction::FilterCancel),
            Key::Backspace => Some(TopKeyAction::FilterBackspace),
            Key::Char(c) if !c.is_control() => Some(TopKeyAction::FilterChar(c)),
            _ => None,
        };
    }

    match key {
        Key::Char('q') | Key::Char('Q') | Key::Escape => Some(TopKeyAction::Quit),
        Key::Char('/') => Some(TopKeyAction::StartFilter),
        Key::Char('s') | Key::Char('S') => Some(TopKeyAction::CycleSort),
        Key::Char('r') | Key::Char('R') => Some(TopKeyAction::Refresh),
        _ => None,
    }
}

pub(crate) fn format_uptime(seconds: Option<i64>) -> String {
    let Some(secs) = seconds.filter(|&s| s >= 0) else {
        return "-".to_string();
    };
    let days = secs / 86_400;
    let hours = (secs % 86_400) / 3_600;
    let mins = (secs % 3_600) / 60;
    let rem = secs % 60;
    if days > 0 {
        format!("{}d{}h", days, hours)
    } else if hours > 0 {
        format!("{}h{}m", hours, mins)
    } else if mins > 0 {
        format!("{}m{}s", mins, rem)
    } else {
        format!("{}s", rem)
    }
}

fn format_mb(mb: Option<f64>) -> String {
    match mb {
        Some(v) if v.is_finite() && v >= 0.0 => format_bytes((v * 1024.0 * 1024.0) as i64),
        _ => "-".to_string(),
    }
}

fn clip_str(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else if max <= 3 {
        s.chars().take(max).collect()
    } else {
        let mut out: String = s.chars().take(max - 3).collect();
        out.push_str("...");
        out
    }
}

pub(crate) fn render_dashboard(state: &TopState, max_rows: Option<usize>) -> String {
    let summary = state.summary();
    let mut out = String::new();

    // Fleet Summary Bar
    out.push_str(&format!(
        "{}  |  Nodes: {}/{} online  |  Servers: {}/{} running  |  Players: {}/{}  |  Stream: {}\n",
        "Aelion Cloud Fleet Monitor".cyan().bold(),
        summary.nodes_online,
        summary.nodes_total,
        summary.servers_running,
        summary.servers_total,
        summary.total_players,
        summary.max_players,
        summary.connection_status.to_uppercase(),
    ));
    if let Some(err) = &state.last_error {
        out.push_str(&format!("  {} {}\n", "WARN:".yellow().bold(), err));
    }
    out.push_str(&format!("{}\n", "-".repeat(92).bright_black()));

    // Nodes Panel
    out.push_str(&format!(
        "{}\n",
        format!("NODES ({})", state.nodes.len()).bold()
    ));
    out.push_str(&format!(
        "  {:<18} {:<11} {:<12} {:>7} {:>10} {:>10} {:>8}\n",
        "NAME", "STATUS", "STATE", "CPU", "RAM", "ALLOCATED", "SERVERS"
    ));
    if state.nodes.is_empty() {
        out.push_str("  (no nodes)\n");
    } else {
        for node in state.nodes.values() {
            let drain_state = if node.draining {
                "DRAINING"
            } else if node.status.eq_ignore_ascii_case("maintenance") {
                "MAINTENANCE"
            } else {
                "READY"
            };
            let cpu_str = node
                .cpu_percent
                .map(|c| format!("{:.1}%", c))
                .unwrap_or_else(|| "-".to_string());
            out.push_str(&format!(
                "  {:<18} {:<11} {:<12} {:>7} {:>10} {:>10} {:>8}\n",
                clip_str(&node.name, 18),
                node.status.to_uppercase(),
                drain_state,
                cpu_str,
                format_mb(node.memory_total_mb),
                format_mb(node.memory_allocated_mb),
                node.running_servers
            ));
        }
    }

    out.push_str(&format!("{}\n", "-".repeat(92).bright_black()));

    // Servers Table
    let servers = state.filtered_sorted_servers();
    let filter_badge = if state.filter_query.is_empty() {
        String::new()
    } else {
        format!(" [filter: '{}']", state.filter_query)
    };
    out.push_str(&format!(
        "{}\n",
        format!(
            "SERVERS ({} shown / {} total, sort: {}){}",
            servers.len(),
            state.servers.len(),
            state.sort.label(),
            filter_badge
        )
        .bold()
    ));
    out.push_str(&format!(
        "  {:<20} {:<14} {:<10} {:>9} {:>7} {:>12} {:>6} {:>8}\n",
        "NAME", "GROUP", "STATUS", "PLAYERS", "CPU", "RAM", "TPS", "UPTIME"
    ));

    if servers.is_empty() {
        out.push_str("  (no matching servers)\n");
    } else {
        let limit = max_rows.unwrap_or(servers.len()).max(1);
        for srv in servers.iter().take(limit) {
            let players = format!("{}/{}", srv.players, srv.max_players);
            let cpu = srv
                .cpu_percent
                .map(|c| format!("{:.1}%", c))
                .unwrap_or_else(|| "-".to_string());
            let ram = match (srv.memory_mb, srv.memory_max_mb) {
                (Some(used), Some(max)) if max > 0 => format!("{}/{}M", used, max),
                (Some(used), _) => format!("{}M", used),
                (None, Some(max)) if max > 0 => format!("-/{}M", max),
                _ => "-".to_string(),
            };
            let tps = srv
                .tps
                .map(|t| format!("{:.1}", t))
                .unwrap_or_else(|| "-".to_string());
            out.push_str(&format!(
                "  {:<20} {:<14} {:<10} {:>9} {:>7} {:>12} {:>6} {:>8}\n",
                clip_str(&srv.name, 20),
                clip_str(&srv.group_name, 14),
                srv.status.to_uppercase(),
                players,
                cpu,
                ram,
                tps,
                format_uptime(srv.uptime_sec)
            ));
        }
        if servers.len() > limit {
            out.push_str(&format!(
                "  ... and {} more server(s)\n",
                servers.len() - limit
            ));
        }
    }

    out.push_str(&format!("{}\n", "-".repeat(92).bright_black()));
    if state.filter_mode {
        out.push_str(&format!(
            "Filter: {}_  (Enter: apply, Esc: clear)\n",
            state.filter_query
        ));
    } else {
        out.push_str(&format!(
            "Keys: [/] filter  [s] sort ({})  [r] refresh  [q] quit\n",
            state.sort.label()
        ));
    }
    out
}

struct TerminalGuard {
    term: Term,
}

impl TerminalGuard {
    fn enter() -> Self {
        let term = Term::stdout();
        let _ = term.hide_cursor();
        let _ = write!(&term, "\x1b[?1049h\x1b[H");
        let _ = term.flush();
        Self { term }
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = write!(&self.term, "\x1b[?1049l");
        let _ = self.term.show_cursor();
        let _ = self.term.flush();
    }
}

async fn fetch_initial_snapshot(
    client: &ApiClient,
    args: &TopArgs,
    connection_status: &str,
) -> Result<TopState> {
    let nodes = client.get::<Vec<Node>>("/api/nodes").await?;
    let mut params = Vec::new();
    if let Some(node) = &args.node {
        params.push(("nodeId", node.clone()));
    }
    if let Some(group) = &args.group {
        params.push(("groupId", group.clone()));
    }
    let servers_path = if params.is_empty() {
        "/api/servers".to_string()
    } else {
        ApiClient::build_query_path("/api/servers", &params)?
    };
    let servers = client.get::<Vec<Server>>(&servers_path).await?;
    let groups = client
        .get::<Vec<ServerGroup>>("/api/groups")
        .await
        .unwrap_or_default();

    Ok(TopState::from_snapshot(
        args.node.clone(),
        args.group.clone(),
        nodes,
        servers,
        groups,
        connection_status,
    ))
}

pub async fn run(context: &CommandContext, args: &TopArgs) -> Result<()> {
    if args.interval < 100 || args.interval > 60_000 {
        return Err(CliError::Config(
            "--interval must be between 100 and 60000 ms".to_string(),
        ));
    }

    let config = context.require_auth()?;
    let client = ApiClient::new(config);
    let interactive = !args.once && !context.json_output() && std::io::stdout().is_terminal();

    let spinner = create_spinner(context.spinner_enabled(), "Loading fleet snapshot...");
    let snapshot_res = fetch_initial_snapshot(
        &client,
        args,
        if interactive {
            "connecting"
        } else {
            "snapshot"
        },
    )
    .await;
    spinner.finish_and_clear();
    let state = snapshot_res?;

    if !interactive {
        if context.json_output() {
            print_json(&state.snapshot_output());
        } else {
            let mut stdout = std::io::stdout();
            write!(stdout, "{}", render_dashboard(&state, None))?;
            stdout.flush()?;
        }
        return Ok(());
    }

    let subscribe_req = PanelSubscribeRequest {
        server_ids: state.servers.keys().cloned().collect(),
        node_ids: args.node.iter().cloned().collect(),
        include_jobs: false,
        include_all_jobs: false,
    };

    let stream = match client
        .open_connect_stream(PANEL_SUBSCRIBE_PROCEDURE, &subscribe_req)
        .await
    {
        Ok(s) => Some(s),
        Err(err) => {
            let mut degraded = state;
            degraded.connection_status = "disconnected".to_string();
            degraded.last_error = Some(err.to_string());
            let mut stdout = std::io::stdout();
            write!(stdout, "{}", render_dashboard(&degraded, None))?;
            stdout.flush()?;
            return Ok(());
        }
    };

    let (key_tx, key_rx) = mpsc::unbounded_channel::<Key>();
    let _reader_thread = std::thread::spawn(move || {
        let term = Term::stdout();
        while let Ok(key) = term.read_key() {
            if key_tx.send(key).is_err() {
                break;
            }
        }
    });

    let _guard = TerminalGuard::enter();
    let mut stdout = std::io::stdout();
    let mut live_state = state;
    live_state.connection_status = "live".to_string();

    if let Some(stream) = stream {
        run_top_loop(
            &client,
            args,
            &mut live_state,
            stream,
            key_rx,
            &mut stdout,
            true,
        )
        .await?;
    }

    Ok(())
}

pub(crate) async fn run_top_loop<S, W>(
    client: &ApiClient,
    args: &TopArgs,
    state: &mut TopState,
    mut stream: S,
    mut key_rx: mpsc::UnboundedReceiver<Key>,
    writer: &mut W,
    ansi_clear: bool,
) -> Result<()>
where
    S: PanelEventStream,
    W: Write,
{
    let mut ticker = tokio::time::interval(Duration::from_millis(args.interval));
    render_frame(state, writer, ansi_clear)?;

    loop {
        tokio::select! {
            event_res = stream.next_event() => {
                match event_res {
                    Ok(Some(event)) => {
                        state.apply_panel_event(event);
                        render_frame(state, writer, ansi_clear)?;
                    }
                    Ok(None) => {
                        state.connection_status = "disconnected".to_string();
                        render_frame(state, writer, ansi_clear)?;
                        break;
                    }
                    Err(err) => {
                        state.connection_status = "error".to_string();
                        state.last_error = Some(err.to_string());
                        render_frame(state, writer, ansi_clear)?;
                        break;
                    }
                }
            }
            maybe_key = key_rx.recv() => {
                let Some(key) = maybe_key else {
                    break;
                };
                if let Some(action) = map_console_key(key, state.filter_mode) {
                    if action == TopKeyAction::Refresh {
                        if let Ok(refreshed) = fetch_initial_snapshot(client, args, &state.connection_status).await {
                            state.nodes = refreshed.nodes;
                            state.servers = refreshed.servers;
                            state.group_names = refreshed.group_names;
                            state.last_error = None;
                        }
                    } else if state.handle_key_action(action) {
                        break;
                    }
                    render_frame(state, writer, ansi_clear)?;
                }
            }
            _ = ticker.tick() => {
                render_frame(state, writer, ansi_clear)?;
            }
        }
    }

    Ok(())
}

fn render_frame<W: Write>(state: &TopState, writer: &mut W, ansi_clear: bool) -> Result<()> {
    let max_rows = if ansi_clear {
        let (rows, _) = Term::stdout().size();
        let overhead = state.nodes.len() + 12;
        Some((rows as usize).saturating_sub(overhead).max(5))
    } else {
        None
    };
    if ansi_clear {
        write!(writer, "\x1b[H\x1b[2J")?;
    }
    write!(writer, "{}", render_dashboard(state, max_rows))?;
    writer.flush()?;
    Ok(())
}

#[cfg(test)]
#[path = "top.tests.rs"]
mod tests;
