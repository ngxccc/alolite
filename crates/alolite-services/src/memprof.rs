//! Feature-gated process memory profiling diagnostics (`memprof`).
//!
//! When compiled without `--features memprof`, all sampling entry points compile
//! to zero-overhead no-ops returning `None` so production builds incur no extra
//! allocations or syscalls.

use serde::{Deserialize, Serialize};

/// Point-in-time snapshot of process memory usage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemorySnapshot {
    /// Resident Set Size (Linux `VmRSS`, Windows `WorkingSetSize`) in bytes.
    pub rss_bytes: u64,
    /// Virtual / committed memory size (Linux `VmSize`, Windows `PagefileUsage`) in bytes.
    pub vms_bytes: u64,
    /// Unix epoch timestamp in milliseconds when the snapshot was captured.
    pub captured_at_ms: u64,
}

impl MemorySnapshot {
    /// Resident memory in mebibytes (`MiB`).
    pub fn rss_mib(&self) -> f64 {
        self.rss_bytes as f64 / (1024.0 * 1024.0)
    }

    /// Virtual/committed memory in mebibytes (`MiB`).
    pub fn vms_mib(&self) -> f64 {
        self.vms_bytes as f64 / (1024.0 * 1024.0)
    }
}

/// Summary comparing current, baseline, and peak RSS across a profiling session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryReport {
    pub baseline: MemorySnapshot,
    pub latest: MemorySnapshot,
    pub peak_rss_bytes: u64,
    pub sample_count: u64,
}

impl MemoryReport {
    /// Signed change in RSS bytes between `baseline` and `latest`.
    pub fn rss_delta_bytes(&self) -> i64 {
        self.latest.rss_bytes as i64 - self.baseline.rss_bytes as i64
    }

    /// Human-readable one-line summary for diagnostic logs.
    pub fn format_summary(&self) -> String {
        let delta_mib = self.rss_delta_bytes() as f64 / (1024.0 * 1024.0);
        let peak_mib = self.peak_rss_bytes as f64 / (1024.0 * 1024.0);
        format!(
            "rss={:.2}MiB (delta={:+.2}MiB, peak={:.2}MiB) vms={:.2}MiB samples={}",
            self.latest.rss_mib(),
            delta_mib,
            peak_mib,
            self.latest.vms_mib(),
            self.sample_count
        )
    }
}

/// Stateful tracker recording baseline, latest, and peak process RSS snapshots.
#[derive(Debug, Default, Clone)]
pub struct MemprofTracker {
    baseline: Option<MemorySnapshot>,
    latest: Option<MemorySnapshot>,
    peak_rss_bytes: u64,
    sample_count: u64,
}

impl MemprofTracker {
    pub fn new() -> Self {
        Self::default()
    }

    /// Record an explicit snapshot (useful for deterministic tests or external samplers).
    pub fn record(&mut self, snapshot: MemorySnapshot) {
        if self.baseline.is_none() {
            self.baseline = Some(snapshot);
        }
        self.latest = Some(snapshot);
        self.peak_rss_bytes = self.peak_rss_bytes.max(snapshot.rss_bytes);
        self.sample_count = self.sample_count.saturating_add(1);
    }

    /// Sample the current process memory (when `--features memprof` is enabled) and record it.
    pub fn sample_now(&mut self) -> Option<MemorySnapshot> {
        let snap = sample_process_memory()?;
        self.record(snap);
        Some(snap)
    }

    /// Build a [`MemoryReport`] if at least one sample has been recorded.
    pub fn report(&self) -> Option<MemoryReport> {
        Some(MemoryReport {
            baseline: self.baseline?,
            latest: self.latest?,
            peak_rss_bytes: self.peak_rss_bytes,
            sample_count: self.sample_count,
        })
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

/// Returns `true` when compiled with `--features memprof`.
#[inline]
pub const fn is_enabled() -> bool {
    cfg!(feature = "memprof")
}

/// Sample current process memory usage.
///
/// Returns `None` when compiled without `--features memprof` or on unsupported targets.
#[inline]
pub fn sample_process_memory() -> Option<MemorySnapshot> {
    #[cfg(feature = "memprof")]
    {
        sample_process_memory_impl()
    }
    #[cfg(not(feature = "memprof"))]
    {
        None
    }
}

/// Parse `VmRSS` and `VmSize` (in bytes) from Linux `/proc/self/status` text.
pub fn parse_proc_status_bytes(content: &str) -> Option<(u64, u64)> {
    let mut rss_kib: Option<u64> = None;
    let mut vms_kib: Option<u64> = None;

    for line in content.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            rss_kib = parse_kib_field(rest);
        } else if let Some(rest) = line.strip_prefix("VmSize:") {
            vms_kib = parse_kib_field(rest);
        }
        if rss_kib.is_some() && vms_kib.is_some() {
            break;
        }
    }

    let rss = rss_kib?.saturating_mul(1024);
    let vms = vms_kib.unwrap_or(0).saturating_mul(1024);
    Some((rss, vms))
}

fn parse_kib_field(raw: &str) -> Option<u64> {
    raw.split_whitespace().next()?.parse::<u64>().ok()
}

#[cfg(feature = "memprof")]
fn now_unix_ms() -> u64 {
    alolite_common::clock::now_ms()
}

#[cfg(all(feature = "memprof", target_os = "linux"))]
fn sample_process_memory_impl() -> Option<MemorySnapshot> {
    let content = std::fs::read_to_string("/proc/self/status").ok()?;
    let (rss_bytes, vms_bytes) = parse_proc_status_bytes(&content)?;
    Some(MemorySnapshot {
        rss_bytes,
        vms_bytes,
        captured_at_ms: now_unix_ms(),
    })
}

#[cfg(all(feature = "memprof", target_os = "windows"))]
fn sample_process_memory_impl() -> Option<MemorySnapshot> {
    use windows::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows::Win32::System::Threading::GetCurrentProcess;

    let mut counters = PROCESS_MEMORY_COUNTERS::default();
    let size = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
    counters.cb = size;

    // SAFETY: `GetCurrentProcess()` returns a valid pseudo-handle for the current process,
    // and `counters` is a properly sized, initialized `PROCESS_MEMORY_COUNTERS` struct.
    let ok = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, size).as_bool() };
    if !ok {
        return None;
    }

    Some(MemorySnapshot {
        rss_bytes: counters.WorkingSetSize as u64,
        vms_bytes: counters.PagefileUsage as u64,
        captured_at_ms: now_unix_ms(),
    })
}

#[cfg(all(
    feature = "memprof",
    not(any(target_os = "linux", target_os = "windows"))
))]
fn sample_process_memory_impl() -> Option<MemorySnapshot> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_proc_status_vm_rss_and_vm_size() {
        let sample = "\
Name:\talolite
VmPeak:\t  412000 kB
VmSize:\t  384000 kB
VmHWM:\t   96000 kB
VmRSS:\t   65536 kB
Threads:\t12
";
        let (rss, vms) = parse_proc_status_bytes(sample).expect("parsed status");
        assert_eq!(rss, 65536 * 1024);
        assert_eq!(vms, 384000 * 1024);
    }

    #[test]
    fn tracker_computes_delta_and_peak() {
        let mut tracker = MemprofTracker::new();
        assert!(tracker.report().is_none());

        tracker.record(MemorySnapshot {
            rss_bytes: 50 * 1024 * 1024,
            vms_bytes: 200 * 1024 * 1024,
            captured_at_ms: 1_000,
        });
        tracker.record(MemorySnapshot {
            rss_bytes: 80 * 1024 * 1024,
            vms_bytes: 240 * 1024 * 1024,
            captured_at_ms: 2_000,
        });
        tracker.record(MemorySnapshot {
            rss_bytes: 60 * 1024 * 1024,
            vms_bytes: 210 * 1024 * 1024,
            captured_at_ms: 3_000,
        });

        let report = tracker.report().expect("report available");
        assert_eq!(report.sample_count, 3);
        assert_eq!(report.peak_rss_bytes, 80 * 1024 * 1024);
        assert_eq!(report.rss_delta_bytes(), 10 * 1024 * 1024);
        let summary = report.format_summary();
        assert!(summary.contains("rss=60.00MiB"));
        assert!(summary.contains("peak=80.00MiB"));
        assert!(summary.contains("samples=3"));
    }

    #[test]
    fn feature_gate_controls_sampling() {
        #[cfg(feature = "memprof")]
        {
            assert!(is_enabled());
            #[cfg(any(target_os = "linux", target_os = "windows"))]
            {
                let snap = sample_process_memory().expect("live process memory snapshot");
                assert!(snap.rss_bytes > 0);
                assert!(snap.captured_at_ms > 0);
            }
        }
        #[cfg(not(feature = "memprof"))]
        {
            assert!(!is_enabled());
            assert!(sample_process_memory().is_none());
        }
    }
}
