//! Pure-Rust lightweight system telemetry collector (CPU, RAM, uptime, top processes).
//! Zero C/CMake dependencies and `#![forbid(unsafe_code)]`.

#![forbid(unsafe_code)]

use orbidesk_proto::{ProcessStat, SystemMetrics};

/// Collect a lightweight snapshot of local host system metrics.
pub fn collect_system_metrics() -> SystemMetrics {
    #[cfg(target_os = "linux")]
    {
        collect_linux_metrics()
    }
    #[cfg(not(target_os = "linux"))]
    {
        SystemMetrics {
            cpu_pct: 0.0,
            mem_used_mb: 0,
            mem_total_mb: 0,
            uptime_secs: 0,
            top_processes: Vec::new(),
        }
    }
}

#[cfg(target_os = "linux")]
fn collect_linux_metrics() -> SystemMetrics {
    let mut mem_total_kb = 0u64;
    let mut mem_avail_kb = 0u64;
    if let Ok(meminfo) = std::fs::read_to_string("/proc/meminfo") {
        for line in meminfo.lines() {
            if let Some(rest) = line.strip_prefix("MemTotal:") {
                mem_total_kb = parse_kb(rest);
            } else if let Some(rest) = line.strip_prefix("MemAvailable:") {
                mem_avail_kb = parse_kb(rest);
            }
        }
    }
    let mem_total_mb = mem_total_kb / 1024;
    let mem_used_mb = mem_total_kb.saturating_sub(mem_avail_kb) / 1024;

    let uptime_secs = std::fs::read_to_string("/proc/uptime")
        .ok()
        .and_then(|s| s.split_whitespace().next()?.parse::<f64>().ok())
        .map(|v| v.max(0.0) as u64)
        .unwrap_or(0);

    let cpu_pct = std::fs::read_to_string("/proc/loadavg")
        .ok()
        .and_then(|s| s.split_whitespace().next()?.parse::<f32>().ok())
        .map(|load| (load * 25.0).clamp(0.0, 100.0))
        .unwrap_or(0.0);

    let mut top_processes = Vec::new();
    if let Ok(entries) = std::fs::read_dir("/proc") {
        for entry in entries.flatten().take(256) {
            let name = entry.file_name();
            let Some(pid_str) = name.to_str() else { continue };
            let Ok(pid) = pid_str.parse::<u32>() else { continue };
            let comm = std::fs::read_to_string(entry.path().join("comm"))
                .unwrap_or_default()
                .trim()
                .to_string();
            if comm.is_empty() {
                continue;
            }
            let rss_kb = std::fs::read_to_string(entry.path().join("status"))
                .ok()
                .and_then(|s| {
                    s.lines()
                        .find(|l| l.starts_with("VmRSS:"))
                        .map(|l| parse_kb(l.trim_start_matches("VmRSS:")))
                })
                .unwrap_or(0);
            top_processes.push(ProcessStat {
                pid,
                name: comm,
                mem_mb: rss_kb / 1024,
            });
        }
    }
    top_processes.sort_by_key(|a| std::cmp::Reverse(a.mem_mb));
    top_processes.truncate(8);

    SystemMetrics {
        cpu_pct,
        mem_used_mb,
        mem_total_mb,
        uptime_secs,
        top_processes,
    }
}

#[cfg(target_os = "linux")]
fn parse_kb(s: &str) -> u64 {
    s.split_whitespace()
        .next()
        .and_then(|n| n.parse::<u64>().ok())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collect_system_metrics_returns_bounded_snapshot() {
        let m = collect_system_metrics();
        assert!(m.cpu_pct >= 0.0 && m.cpu_pct <= 100.0);
        assert!(m.mem_used_mb <= m.mem_total_mb);
        assert!(m.top_processes.len() <= 8);
    }
}
