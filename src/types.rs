use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize)]
pub struct LoginResponse {
    pub token: String,
    #[serde(rename = "refreshToken")]
    pub refresh_token: Option<String>,
    pub user: Option<User>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct User {
    pub id: String,
    pub username: String,
    pub email: Option<String>,
    pub role: Option<Role>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Role {
    pub name: String,
}

#[derive(Debug, Deserialize)]
pub struct Server {
    pub id: String,
    pub name: String,
    pub status: String,
    pub node: Option<Node>,
    #[serde(rename = "type")]
    pub server_type: Option<String>,
    pub version: Option<String>,
    #[serde(rename = "currentPlayers")]
    pub current_players: Option<i32>,
    #[serde(rename = "maxPlayers")]
    pub max_players: Option<i32>,
    pub memory: Option<i32>,
    pub port: Option<i32>,
    #[serde(rename = "createdAt")]
    pub created_at: String,
}

#[derive(Debug, Deserialize)]
pub struct Node {
    pub id: String,
    pub name: String,
    pub status: String,
    pub location: Option<String>,
    pub host: Option<String>,
    pub port: Option<i32>,
    #[serde(rename = "serverCount")]
    pub server_count: Option<i32>,
    #[serde(rename = "totalMemory")]
    pub total_memory: Option<i64>,
    #[serde(rename = "cpuCores")]
    pub cpu_cores: Option<i32>,
    #[serde(rename = "lastHeartbeat")]
    pub last_heartbeat: Option<String>,
    #[serde(rename = "createdAt")]
    pub created_at: String,
}

#[derive(Debug, Deserialize)]
pub struct NodeHealth {
    pub status: String,
    #[serde(rename = "cpuUsage")]
    pub cpu_usage: Option<f64>,
    #[serde(rename = "memoryUsage")]
    pub memory_usage: Option<f64>,
    #[serde(rename = "diskUsage")]
    pub disk_usage: Option<f64>,
    pub uptime: Option<i64>,
}

#[derive(Debug, Deserialize)]
pub struct Health {
    pub version: Option<String>,
    pub uptime: Option<i64>,
    pub database: Option<bool>,
    pub stats: Option<HealthStats>,
}

#[derive(Debug, Deserialize)]
pub struct HealthStats {
    pub servers: Option<i32>,
    pub nodes: Option<i32>,
    pub users: Option<i32>,
}

#[derive(Debug, Serialize)]
pub struct LoginRequest {
    pub username: String,
    pub password: String,
}
