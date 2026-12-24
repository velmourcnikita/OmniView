use serde::{Deserialize, Serialize};
use std::{
    fmt,
    time::{SystemTime, UNIX_EPOCH},
};

/// A node counts as online if its last telemetry arrived within this window.
pub const ONLINE_WINDOW_SECS: i64 = 300;

/// Unix timestamp in seconds, shared by `last_seen` and `created_at` columns.
pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HealthStatus {
    Ok,
    Warning,
    Critical,
}

impl HealthStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Warning => "warning",
            Self::Critical => "critical",
        }
    }

    pub fn from_score(score: u8) -> Self {
        if score >= 75 {
            Self::Ok
        } else if score >= 45 {
            Self::Warning
        } else {
            Self::Critical
        }
    }

    pub fn parse(value: &str) -> Self {
        match value {
            "ok" => Self::Ok,
            "warning" => Self::Warning,
            _ => Self::Critical,
        }
    }
}

impl fmt::Display for HealthStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Deterministic score in 0..=100 based on CPU load, free RAM and free disk.
/// Penalties: CPU 0..40, RAM 0..30, disk 0..20.
pub fn health_score(cpu_usage: f32, ram_total_mb: u64, ram_used_mb: u64, disk_free_gb: f64) -> u8 {
    let cpu = if cpu_usage.is_finite() {
        cpu_usage.clamp(0.0, 100.0) as f64
    } else {
        0.0
    };
    let total = ram_total_mb.max(1);
    let used = ram_used_mb.min(total);
    let ram_free_pct = ((total - used) as f64 / total as f64) * 100.0;
    let disk = if disk_free_gb.is_finite() {
        disk_free_gb.clamp(0.0, 20.0)
    } else {
        0.0
    };
    let penalty = cpu * 0.4 + (40.0 - ram_free_pct).max(0.0) * 0.75 + (20.0 - disk);
    (100.0 - penalty).round().clamp(0.0, 100.0) as u8
}

pub fn evaluate_health(
    cpu_usage: f32,
    ram_total_mb: u64,
    ram_used_mb: u64,
    disk_free_gb: f64,
) -> (u8, HealthStatus) {
    let score = health_score(cpu_usage, ram_total_mb, ram_used_mb, disk_free_gb);
    (score, HealthStatus::from_score(score))
}

fn default_arch() -> String {
    std::env::consts::ARCH.to_string()
}

/// Metrics sent by an OmniView agent to `POST /api/telemetry`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TelemetryPayload {
    pub node_id: String,
    #[serde(default)]
    pub hostname: String,
    #[serde(default)]
    pub room: String,
    #[serde(default = "default_arch")]
    pub arch: String,
    #[serde(default)]
    pub os_version: String,
    pub cpu_usage: f32,
    #[serde(default)]
    pub cpu_freq_mhz: u64,
    #[serde(default)]
    pub uptime_secs: u64,
    pub ram_total_mb: u64,
    pub ram_used_mb: u64,
    pub disk_free_gb: f64,
}

impl TelemetryPayload {
    pub fn validate(&self) -> Result<(), String> {
        let id = self.node_id.trim();
        if id.is_empty() || id.len() > 128 {
            return Err("node_id must be 1..128 characters".into());
        }
        if self.hostname.len() > 128
            || self.room.len() > 64
            || self.arch.len() > 32
            || self.os_version.len() > 128
        {
            return Err("telemetry text field is too long".into());
        }
        if !self.cpu_usage.is_finite() || !(0.0..=100.0).contains(&self.cpu_usage) {
            return Err("cpu_usage must be a finite percentage in 0..=100".into());
        }
        if self.cpu_freq_mhz > 100_000 {
            return Err("cpu_freq_mhz must be <= 100000".into());
        }
        if self.uptime_secs > 4_000_000_000 {
            return Err("uptime_secs is out of range".into());
        }
        if self.ram_total_mb == 0 || self.ram_total_mb > 1_048_576 {
            return Err("ram_total_mb must be in 1..=1048576".into());
        }
        if self.ram_used_mb > self.ram_total_mb {
            return Err("ram_used_mb cannot exceed ram_total_mb".into());
        }
        if !self.disk_free_gb.is_finite() || !(0.0..=1_000_000.0).contains(&self.disk_free_gb) {
            return Err("disk_free_gb must be a finite non-negative number".into());
        }
        Ok(())
    }
}

/// Persisted representation of a school computer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NodeState {
    pub id: String,
    pub hostname: String,
    pub room: String,
    pub arch: String,
    pub os_version: String,
    pub cpu_usage: f32,
    #[serde(default)]
    pub cpu_freq_mhz: u64,
    #[serde(default)]
    pub uptime_secs: u64,
    pub ram_total_mb: u64,
    pub ram_used_mb: u64,
    pub disk_free_gb: f64,
    pub health_score: u8,
    pub status: HealthStatus,
    pub last_seen: i64,
}

impl NodeState {
    pub fn from_telemetry(payload: &TelemetryPayload, timestamp: i64) -> Self {
        let (health_score, status) = evaluate_health(
            payload.cpu_usage,
            payload.ram_total_mb,
            payload.ram_used_mb,
            payload.disk_free_gb,
        );
        Self {
            id: payload.node_id.trim().to_string(),
            hostname: if payload.hostname.trim().is_empty() {
                payload.node_id.trim().to_string()
            } else {
                payload.hostname.trim().to_string()
            },
            room: payload.room.trim().to_string(),
            arch: payload.arch.trim().to_string(),
            os_version: payload.os_version.trim().to_string(),
            cpu_usage: payload.cpu_usage,
            cpu_freq_mhz: payload.cpu_freq_mhz,
            uptime_secs: payload.uptime_secs,
            ram_total_mb: payload.ram_total_mb,
            ram_used_mb: payload.ram_used_mb,
            disk_free_gb: payload.disk_free_gb,
            health_score,
            status,
            last_seen: timestamp,
        }
    }
}

/// Stub optimization commands queued for agents.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "PascalCase")]
pub enum OptimizationCommand {
    CleanTemp,
    OptimizeMemory,
    SetQualityProfile { profile: String },
}

impl OptimizationCommand {
    pub fn from_json(value: &serde_json::Value) -> Result<Self, String> {
        match value {
            serde_json::Value::String(name) => match name.as_str() {
                "CleanTemp" | "clean_temp" => Ok(Self::CleanTemp),
                "OptimizeMemory" | "optimize_memory" => Ok(Self::OptimizeMemory),
                other => Err(format!("unknown command: {other}")),
            },
            serde_json::Value::Object(map) => {
                let mut object = value.clone();
                if map.get("type").and_then(|t| t.as_str()) == Some("SetQualityProfile")
                    && !map.contains_key("profile")
                {
                    if let Some(obj) = object.as_object_mut() {
                        obj.insert("profile".into(), serde_json::json!("balanced"));
                    }
                }
                serde_json::from_value(object).map_err(|e| e.to_string())
            }
            _ => Err("command must be a name or an object with a type field".into()),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct QueuedCommand {
    pub id: i64,
    pub node_id: String,
    pub command: OptimizationCommand,
    pub created_at: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HealthResponse {
    pub ok: bool,
    pub service: String,
    pub version: String,
    pub arch: String,
    pub nodes_total: usize,
    pub nodes_online: usize,
    pub average_health: u8,
    pub online_window_secs: i64,
    #[serde(default)]
    pub freed_temp_mb: i64,
    #[serde(default)]
    pub freed_ram_mb: i64,
    #[serde(default)]
    pub simulated: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TelemetryResponse {
    pub ok: bool,
    pub node: NodeState,
    pub commands: Vec<OptimizationCommand>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NodesResponse {
    pub ok: bool,
    pub nodes: Vec<NodeState>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CommandResponse {
    pub ok: bool,
    pub target: String,
    pub queued: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EventRecord {
    pub id: i64,
    pub node_id: String,
    pub event_type: String,
    pub message: String,
    pub created_at: i64,
    #[serde(default)]
    pub amount_mb: i64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn healthy_machine_scores_ok() {
        let (score, status) = evaluate_health(10.0, 8192, 3072, 120.0);
        assert_eq!(score, 96);
        assert_eq!(status, HealthStatus::Ok);
    }

    #[test]
    fn loaded_machine_scores_warning() {
        let (score, status) = evaluate_health(60.0, 8192, 6554, 10.0);
        assert_eq!(score, 51);
        assert_eq!(status, HealthStatus::Warning);
    }

    #[test]
    fn exhausted_machine_scores_critical() {
        let (score, status) = evaluate_health(95.0, 4096, 3892, 1.0);
        assert_eq!(score, 17);
        assert_eq!(status, HealthStatus::Critical);
    }

    #[test]
    fn score_is_clamped_and_deterministic() {
        assert_eq!(health_score(-10.0, 1000, 0, 100.0), 100);
        assert_eq!(health_score(500.0, 1000, 1000, 0.0), 10);
        assert_eq!(
            health_score(42.0, 4096, 2048, 30.0),
            health_score(42.0, 4096, 2048, 30.0)
        );
    }

    #[test]
    fn telemetry_payload_validates() {
        let good = TelemetryPayload {
            node_id: "pc-01".into(),
            hostname: "PC-01".into(),
            room: "101".into(),
            arch: "x86_64".into(),
            os_version: "Windows 10".into(),
            cpu_usage: 25.0,
            cpu_freq_mhz: 3200,
            uptime_secs: 86_400,
            ram_total_mb: 4096,
            ram_used_mb: 2048,
            disk_free_gb: 40.0,
        };
        assert!(good.validate().is_ok());
        let state = NodeState::from_telemetry(&good, 12345);
        assert_eq!(state.health_score, 90);
        assert_eq!(state.status, HealthStatus::Ok);
        assert_eq!(state.last_seen, 12345);

        let bad = TelemetryPayload {
            node_id: " ".into(),
            ..good
        };
        assert!(bad.validate().is_err());
    }

    #[test]
    fn command_json_roundtrip() {
        let cmd = OptimizationCommand::from_json(&serde_json::json!("CleanTemp")).unwrap();
        assert_eq!(cmd, OptimizationCommand::CleanTemp);
        let cmd = OptimizationCommand::from_json(&serde_json::json!({
            "type": "SetQualityProfile", "profile": "low"
        }))
        .unwrap();
        assert_eq!(
            serde_json::to_value(&cmd).unwrap(),
            serde_json::json!({"type":"SetQualityProfile","profile":"low"})
        );
        assert!(OptimizationCommand::from_json(&serde_json::json!("Unknown")).is_err());
    }
}
