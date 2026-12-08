//! Cross-platform data model and the collector that fills it.
//!
//! CPU, memory and network come from `sysinfo` (works on Windows and Linux).
//! Disk I/O and GPU need OS-specific APIs and are delegated to
//! [`crate::platform::Backend`].

use std::time::Instant;

use sysinfo::{Disks, Networks, ProcessRefreshKind, ProcessesToUpdate, System};

use crate::platform;

#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub cpu: CpuSample,
    pub memory: MemorySample,
    pub disks: Vec<DiskSample>,
    pub networks: Vec<NetworkSample>,
    pub gpus: Vec<GpuSample>,
}

#[derive(Clone, Debug, Default)]
pub struct CpuSample {
    pub brand: String,
    /// Total utilization, 0..100.
    pub usage: f64,
    /// Utilization per logical processor, 0..100.
    pub per_core: Vec<f64>,
    /// Current frequency (MHz), averaged over logical processors.
    pub frequency_mhz: u64,
    pub logical_cores: usize,
    pub physical_cores: Option<usize>,
    pub processes: usize,
    pub uptime_secs: u64,
}

#[derive(Clone, Debug, Default)]
pub struct MemorySample {
    pub total: u64,
    pub used: u64,
    pub available: u64,
    pub swap_total: u64,
    pub swap_used: u64,
}

impl MemorySample {
    pub fn used_percent(&self) -> f64 {
        if self.total == 0 {
            0.0
        } else {
            self.used as f64 * 100.0 / self.total as f64
        }
    }
}

/// A logical volume (partition) as reported by sysinfo.
#[derive(Clone, Debug, Default)]
pub struct Volume {
    pub mount_point: String,
    pub file_system: String,
    pub kind: String,
    pub total: u64,
    pub available: u64,
}

#[derive(Clone, Debug, Default)]
pub struct DiskSample {
    /// Stable identifier (used as history key).
    pub id: String,
    /// Display name, e.g. "Disk 0 (C: D:)".
    pub name: String,
    /// "SSD", "HDD" or "Unknown".
    pub kind: String,
    /// Percentage of time the disk was busy, 0..100.
    pub active_percent: f64,
    pub read_bytes_per_sec: f64,
    pub write_bytes_per_sec: f64,
    /// Average response time in milliseconds, if known.
    pub avg_response_ms: Option<f64>,
    pub volumes: Vec<Volume>,
}

impl DiskSample {
    pub fn capacity(&self) -> u64 {
        self.volumes.iter().map(|v| v.total).sum()
    }
}

#[derive(Clone, Debug, Default)]
pub struct NetworkSample {
    pub name: String,
    pub rx_bytes_per_sec: f64,
    pub tx_bytes_per_sec: f64,
    pub total_rx: u64,
    pub total_tx: u64,
    pub mac: String,
    pub addresses: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct GpuSample {
    pub id: String,
    pub name: String,
    /// Overall utilization (busiest engine), 0..100.
    pub usage: f64,
    /// Utilization per engine type ("3D", "Copy", "VideoDecode", ...).
    pub engines: Vec<(String, f64)>,
    pub dedicated_used: u64,
    pub dedicated_total: u64,
    pub shared_used: u64,
    pub shared_total: u64,
}

/// Holds all long-lived handles needed for sampling. Lives on the sampler thread.
pub struct Collector {
    sys: System,
    networks: Networks,
    disks: Disks,
    backend: platform::Backend,
    last_sample: Instant,
    tick: u64,
    brand: String,
    physical_cores: Option<usize>,
}

impl Collector {
    pub fn new() -> Self {
        let mut sys = System::new();
        sys.refresh_cpu_all();
        sys.refresh_memory();
        let brand = sys
            .cpus()
            .first()
            .map(|c| c.brand().trim().to_string())
            .unwrap_or_default();
        let physical_cores = sys.physical_core_count();

        Self {
            sys,
            networks: Networks::new_with_refreshed_list(),
            disks: Disks::new_with_refreshed_list(),
            backend: platform::Backend::new(),
            last_sample: Instant::now(),
            tick: 0,
            brand,
            physical_cores,
        }
    }

    pub fn sample(&mut self) -> Snapshot {
        let now = Instant::now();
        let dt = now.duration_since(self.last_sample).as_secs_f64().max(0.001);
        self.last_sample = now;
        self.tick += 1;

        let cpu = self.sample_cpu();
        let memory = self.sample_memory();
        let networks = self.sample_networks(dt);

        // Volume sizes change slowly: refresh them every 10 s only.
        if self.tick % 10 == 1 {
            self.disks.refresh(true);
        }
        let volumes = self.volumes();
        let disks = self.backend.sample_disks(&volumes);
        let gpus = self.backend.sample_gpus();

        Snapshot {
            cpu,
            memory,
            disks,
            networks,
            gpus,
        }
    }

    fn sample_cpu(&mut self) -> CpuSample {
        self.sys.refresh_cpu_all();
        self.sys.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing(),
        );

        let cpus = self.sys.cpus();
        let per_core: Vec<f64> = cpus.iter().map(|c| c.cpu_usage() as f64).collect();
        let frequency_mhz = if cpus.is_empty() {
            0
        } else {
            cpus.iter().map(|c| c.frequency()).sum::<u64>() / cpus.len() as u64
        };

        CpuSample {
            brand: self.brand.clone(),
            usage: self.sys.global_cpu_usage() as f64,
            logical_cores: per_core.len(),
            per_core,
            frequency_mhz,
            physical_cores: self.physical_cores,
            processes: self.sys.processes().len(),
            uptime_secs: System::uptime(),
        }
    }

    fn sample_memory(&mut self) -> MemorySample {
        self.sys.refresh_memory();
        MemorySample {
            total: self.sys.total_memory(),
            used: self.sys.used_memory(),
            available: self.sys.available_memory(),
            swap_total: self.sys.total_swap(),
            swap_used: self.sys.used_swap(),
        }
    }

    fn sample_networks(&mut self, dt: f64) -> Vec<NetworkSample> {
        self.networks.refresh(true);
        let mut out: Vec<NetworkSample> = self
            .networks
            .iter()
            .filter(|(name, data)| {
                is_real_interface(name) && data.total_received() + data.total_transmitted() > 0
            })
            .map(|(name, data)| NetworkSample {
                name: name.clone(),
                rx_bytes_per_sec: data.received() as f64 / dt,
                tx_bytes_per_sec: data.transmitted() as f64 / dt,
                total_rx: data.total_received(),
                total_tx: data.total_transmitted(),
                mac: data.mac_address().to_string(),
                addresses: data
                    .ip_networks()
                    .iter()
                    .map(|n| format!("{}/{}", n.addr, n.prefix))
                    .collect(),
            })
            .collect();
        out.sort_by(|a, b| a.name.cmp(&b.name));
        out
    }

    fn volumes(&self) -> Vec<Volume> {
        self.disks
            .iter()
            .map(|d| Volume {
                mount_point: d.mount_point().to_string_lossy().into_owned(),
                file_system: d.file_system().to_string_lossy().into_owned(),
                kind: match d.kind() {
                    sysinfo::DiskKind::SSD => "SSD".into(),
                    sysinfo::DiskKind::HDD => "HDD".into(),
                    _ => "Unknown".into(),
                },
                total: d.total_space(),
                available: d.available_space(),
            })
            .collect()
    }
}

/// Filters out loopback and the many virtual "filter" adapters that
/// Windows exposes for each physical NIC.
fn is_real_interface(name: &str) -> bool {
    const SKIP: [&str; 10] = [
        "loopback",
        "-wfp",
        "-qos",
        "-npcap",
        "lightweight filter",
        "light-weight filter",
        "packet scheduler",
        "native wifi filter",
        "virtual wifi filter",
        "kernel debug",
    ];
    let lower = name.to_lowercase();
    lower != "lo" && !SKIP.iter().any(|s| lower.contains(s))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_virtual_interfaces() {
        assert!(is_real_interface("Ethernet"));
        assert!(is_real_interface("Wi-Fi"));
        assert!(is_real_interface("eth0"));
        assert!(!is_real_interface("lo"));
        assert!(!is_real_interface("Loopback Pseudo-Interface 1"));
        assert!(!is_real_interface("Ethernet-WFP Native MAC Layer LightWeight Filter-0000"));
        assert!(!is_real_interface("Ethernet-VirtualBox NDIS Light-Weight Filter-0000"));
    }
}
