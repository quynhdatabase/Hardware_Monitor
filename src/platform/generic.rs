//! Fallback backend for platforms without a dedicated implementation yet
//! (Linux support will replace this with /proc/diskstats + DRM/NVML).

use crate::metrics::{DiskSample, GpuSample, Volume};

pub struct Backend;

impl Backend {
    pub fn new() -> Self {
        Backend
    }

    /// Without I/O counters, show each volume as its own "disk" with
    /// capacity information only.
    pub fn sample_disks(&mut self, volumes: &[Volume]) -> Vec<DiskSample> {
        volumes
            .iter()
            .enumerate()
            .map(|(i, v)| DiskSample {
                id: format!("vol{i}"),
                name: format!("Disk {i} ({})", v.mount_point),
                kind: v.kind.clone(),
                volumes: vec![v.clone()],
                ..Default::default()
            })
            .collect()
    }

    pub fn sample_gpus(&mut self) -> Vec<GpuSample> {
        Vec::new()
    }
}
