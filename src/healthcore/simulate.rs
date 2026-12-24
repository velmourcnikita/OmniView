use crate::healthcore::{
    db::Db,
    protocol::{now, NodeState, OptimizationCommand, TelemetryPayload},
};
use std::{sync::Arc, thread, time::Duration};

const ROOMS: [&str; 4] = ["101", "102", "203", "204"];

struct SimNode {
    id: String,
    hostname: String,
    room: String,
    arch: &'static str,
    ram_total_mb: u64,
    ram_used_mb: u64,
    cpu_usage: f32,
    cpu_freq_mhz: u64,
    uptime_secs: u64,
    disk_free_gb: f64,
    profile: u8,
}

/// Deterministic school LAN simulator used by `--simulate-school`.
/// It only writes technical telemetry and optimization events to SQLite.
pub struct Simulator {
    db: Arc<Db>,
    nodes: Vec<SimNode>,
    tick: u64,
}

fn noise(seed: u64) -> u64 {
    let mut x = seed
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    x ^= x >> 33;
    x
}

impl Simulator {
    pub fn new(db: Arc<Db>, count: usize) -> Self {
        let mut nodes = Vec::with_capacity(count);
        for i in 0..count {
            let index = i + 1;
            let profile = match i % 9 {
                5 => 2,     // critical
                2 | 7 => 1, // warning
                _ => 0,     // ok
            };
            let ram_total_mb = if i % 4 == 0 { 4096 } else { 8192 };
            let ram_pct = match profile {
                2 => 88,
                1 => 72,
                _ => 40 + (i % 12) as u64,
            };
            let cpu_usage = match profile {
                2 => 84.0,
                1 => 56.0,
                _ => 10.0 + (i % 20) as f32,
            };
            let disk_free_gb = match profile {
                2 => 1.5 + (i % 3) as f64,
                1 => 6.0 + (i % 8) as f64,
                _ => 40.0 + (i % 50) as f64,
            };
            nodes.push(SimNode {
                id: format!("sim-pc-{index:02}"),
                hostname: format!("ПК-{index:02}"),
                room: ROOMS[(i / 5) % ROOMS.len()].to_string(),
                arch: if i % 3 == 0 { "x86" } else { "x64" },
                ram_total_mb,
                ram_used_mb: ram_total_mb * ram_pct / 100,
                cpu_usage,
                cpu_freq_mhz: 3400,
                uptime_secs: (3600 * (6 + (i * 7) % 30) + (i * 137) % 3600) as u64,
                disk_free_gb,
                profile,
            });
        }
        let sim = Self { db, nodes, tick: 0 };
        sim.seed_events();
        sim
    }

    fn seed_events(&self) {
        if self.nodes.is_empty() {
            return;
        }
        let samples: &[(usize, &str, &str, i64)] = &[
            (3, "clean_temp", "очищено 420 МБ временных файлов", 420),
            (11, "optimize_memory", "освобождено 680 МБ RAM", 680),
            (6, "clean_temp", "очищено 310 МБ временных файлов", 310),
            (8, "quality_profile", "экономный режим экрана (640px)", 0),
        ];
        for (index, kind, text, amount) in samples {
            let node = &self.nodes[*index % self.nodes.len()];
            let message = format!("{}: {text}", node.hostname);
            let _ = self
                .db
                .record_event_amount(&node.id, kind, &message, *amount);
        }
    }

    /// Publishes one telemetry snapshot for every simulated PC and executes
    /// commands queued since the previous tick.
    pub fn tick(&mut self) -> Result<(), String> {
        self.tick += 1;
        for (index, node) in self.nodes.iter_mut().enumerate() {
            let jitter = noise(self.tick * 7919 + index as u64 * 104729) % 1000;
            for command in self.db.take_commands(&node.id, &node.room)? {
                match command.command {
                    OptimizationCommand::CleanTemp => {
                        let freed = 180 + jitter % 540;
                        node.disk_free_gb =
                            (node.disk_free_gb + freed as f64 / 1024.0).min(10_000.0);
                        let message =
                            format!("{}: очищено {freed} МБ временных файлов", node.hostname);
                        self.db.record_event_amount(
                            &node.id,
                            "clean_temp",
                            &message,
                            freed as i64,
                        )?;
                    }
                    OptimizationCommand::OptimizeMemory => {
                        let before = node.ram_used_mb;
                        let keep = 58 + jitter % 18;
                        node.ram_used_mb = before * keep / 100;
                        let freed = before - node.ram_used_mb;
                        if freed > 0 {
                            let message = format!("{}: освобождено {freed} МБ RAM", node.hostname);
                            self.db.record_event_amount(
                                &node.id,
                                "optimize_memory",
                                &message,
                                freed as i64,
                            )?;
                        }
                    }
                    OptimizationCommand::SetQualityProfile { profile } => {
                        let label = if profile == "low" || profile == "eco" || profile == "640" {
                            "экономный режим экрана (640px)".to_string()
                        } else {
                            format!("профиль качества {profile}")
                        };
                        let message = format!("{}: {label}", node.hostname);
                        self.db
                            .record_event(&node.id, "quality_profile", &message)?;
                    }
                }
            }

            let base_cpu = match node.profile {
                2 => 84.0,
                1 => 56.0,
                _ => 14.0 + (index % 18) as f32,
            };
            node.cpu_usage = (base_cpu + (jitter % 13) as f32 - 6.0).clamp(1.0, 99.0);
            let base_freq = match node.profile {
                2 => 1400,
                1 => 2600,
                _ => 3400,
            };
            let spread = match node.profile {
                2 => 180,
                1 => 260,
                _ => 420,
            };
            let arch_penalty = if node.arch == "x86" { 400 } else { 0 };
            node.cpu_freq_mhz = base_freq + (jitter % spread) - arch_penalty;
            node.uptime_secs += 2;
            let target_ram = match node.profile {
                2 => 90,
                1 => 74,
                _ => 36 + (index % 16) as u64,
            } * node.ram_total_mb
                / 100;
            // Freed memory is gradually reclaimed by running lessons.
            node.ram_used_mb = ((node.ram_used_mb as f64 * 0.9) + (target_ram as f64 * 0.1))
                .round()
                .clamp(1.0, node.ram_total_mb as f64) as u64;

            let payload = TelemetryPayload {
                node_id: node.id.clone(),
                hostname: node.hostname.clone(),
                room: node.room.clone(),
                arch: node.arch.into(),
                os_version: "Windows 10".into(),
                cpu_usage: node.cpu_usage,
                cpu_freq_mhz: node.cpu_freq_mhz,
                uptime_secs: node.uptime_secs,
                ram_total_mb: node.ram_total_mb,
                ram_used_mb: node.ram_used_mb,
                disk_free_gb: node.disk_free_gb,
            };
            self.db
                .upsert_node(&NodeState::from_telemetry(&payload, now()))?;
        }
        Ok(())
    }

    /// Starts the background agent: publishes telemetry every two seconds.
    pub fn spawn(db: Arc<Db>, count: usize) {
        let mut sim = Self::new(Arc::clone(&db), count);
        if let Err(e) = sim.tick() {
            eprintln!("omniview-healthcore: simulator start failed: {e}");
            return;
        }
        thread::spawn(move || loop {
            thread::sleep(Duration::from_secs(2));
            if let Err(e) = sim.tick() {
                eprintln!("omniview-healthcore: simulator tick failed: {e}");
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn simulator_generates_telemetry_and_applies_commands() {
        let db = Arc::new(Db::open(Path::new(":memory:")).unwrap());
        let mut sim = Simulator::new(Arc::clone(&db), 8);
        sim.tick().unwrap();
        let nodes = db.nodes(None).unwrap();
        assert_eq!(nodes.len(), 8);
        assert_eq!(nodes[0].room, "101");
        assert_eq!(nodes[5].room, "102");
        assert!(nodes.iter().any(|n| n.arch == "x86"));
        assert!(nodes.iter().any(|n| n.arch == "x64"));
        assert!(nodes
            .iter()
            .all(|n| n.cpu_freq_mhz >= 1000 && n.uptime_secs > 0));
        let critical = nodes
            .iter()
            .find(|n| n.status == crate::healthcore::protocol::HealthStatus::Critical)
            .unwrap();
        assert!(critical.cpu_freq_mhz < 1800);
        assert_eq!(db.events(50).unwrap().len(), 4);

        let target = &nodes[0];
        let ram_before = target.ram_used_mb;
        let disk_before = target.disk_free_gb;
        db.enqueue_command(&target.id, &OptimizationCommand::CleanTemp)
            .unwrap();
        db.enqueue_command(&target.id, &OptimizationCommand::OptimizeMemory)
            .unwrap();
        db.enqueue_command(
            &target.id,
            &OptimizationCommand::SetQualityProfile {
                profile: "low".into(),
            },
        )
        .unwrap();
        sim.tick().unwrap();

        let updated = db.nodes(Some("101")).unwrap();
        let after = updated.iter().find(|n| n.id == target.id).unwrap();
        assert!(after.ram_used_mb < ram_before);
        assert!(after.disk_free_gb > disk_before);
        let (temp, ram) = db.freed_totals().unwrap();
        assert!(temp >= 420 + 180);
        assert!(ram >= 680);
        let events = db.events(50).unwrap();
        assert_eq!(events[0].event_type, "quality_profile");
        assert!(events[0].message.contains("640px"));
        assert_eq!(events[1].event_type, "optimize_memory");
        assert_eq!(events[2].event_type, "clean_temp");
    }
}
