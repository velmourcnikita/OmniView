use crate::healthcore::protocol::TelemetryPayload;
use sysinfo::{Disks, System};

const MB: u64 = 1024 * 1024;
const GB: f64 = 1024.0 * 1024.0 * 1024.0;

/// Collects local CPU, RAM and disk metrics for an agent or self-check.
/// Uses only sysinfo, without background services or external tools.
pub fn local_snapshot(node_id: &str, room: &str) -> Result<TelemetryPayload, String> {
    let mut system = System::new_all();
    system.refresh_cpu_usage();
    system.refresh_cpu_frequency();
    system.refresh_memory();
    let cpus = system.cpus();
    let cpu_freq_mhz = if cpus.is_empty() {
        0
    } else {
        cpus.iter().map(|c| c.frequency()).sum::<u64>() / cpus.len() as u64
    };
    let uptime_secs = System::uptime();
    let total_mb = system.total_memory() / MB;
    let used_mb = (system.used_memory() / MB).min(total_mb);
    let disks = Disks::new_with_refreshed_list();
    let free_bytes: u128 = disks
        .iter()
        .filter(|d| d.total_space() > 0)
        .map(|d| d.available_space() as u128)
        .sum();
    let hostname = System::host_name().unwrap_or_else(|| node_id.to_string());
    Ok(TelemetryPayload {
        node_id: node_id.to_string(),
        hostname: if hostname.is_empty() {
            node_id.to_string()
        } else {
            hostname
        },
        room: room.to_string(),
        arch: std::env::consts::ARCH.to_string(),
        os_version: System::os_version().unwrap_or_default(),
        cpu_usage: system.global_cpu_usage(),
        cpu_freq_mhz,
        uptime_secs,
        ram_total_mb: total_mb.max(1),
        ram_used_mb: used_mb,
        disk_free_gb: (free_bytes as f64 / GB).min(1_000_000.0),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_snapshot_produces_valid_payload() {
        let payload = local_snapshot("selftest-local", "101").unwrap();
        assert!(payload.validate().is_ok(), "{payload:?}");
        assert_eq!(payload.node_id, "selftest-local");
        assert!(payload.ram_total_mb >= 1);
        assert!(payload.uptime_secs > 0);
    }
}
