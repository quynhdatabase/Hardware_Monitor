//! Windows backend: disk activity and GPU usage through PDH counters
//! (the same data source Task Manager uses), GPU names through DXGI.

mod dxgi;
mod pdh;

use std::collections::BTreeMap;

use crate::metrics::{DiskSample, GpuSample, Volume};

struct DiskCounters {
    idle: pdh::Counter,
    read: pdh::Counter,
    write: pdh::Counter,
    response: Option<pdh::Counter>,
}

struct GpuCounters {
    engine: pdh::Counter,
    dedicated: Option<pdh::Counter>,
    shared: Option<pdh::Counter>,
}

pub struct Backend {
    // Counters must be dropped before the query that owns them.
    disk: Option<DiskCounters>,
    gpu: Option<GpuCounters>,
    query: Option<pdh::Query>,
    adapters: Vec<dxgi::Adapter>,
}

impl Backend {
    pub fn new() -> Self {
        let query = pdh::Query::open();
        let (disk, gpu) = match &query {
            Some(q) => {
                let disk = (|| {
                    Some(DiskCounters {
                        idle: q.add(r"\PhysicalDisk(*)\% Idle Time")?,
                        read: q.add(r"\PhysicalDisk(*)\Disk Read Bytes/sec")?,
                        write: q.add(r"\PhysicalDisk(*)\Disk Write Bytes/sec")?,
                        response: q.add(r"\PhysicalDisk(*)\Avg. Disk sec/Transfer"),
                    })
                })();
                let gpu = q
                    .add(r"\GPU Engine(*)\Utilization Percentage")
                    .map(|engine| GpuCounters {
                        engine,
                        dedicated: q.add(r"\GPU Adapter Memory(*)\Dedicated Usage"),
                        shared: q.add(r"\GPU Adapter Memory(*)\Shared Usage"),
                    });
                // Prime rate counters so the first real sample has data.
                q.collect();
                (disk, gpu)
            }
            None => (None, None),
        };

        Self {
            disk,
            gpu,
            query,
            adapters: dxgi::adapters(),
        }
    }

    /// Called first on every tick (disks before GPUs), so it also
    /// collects the shared PDH query.
    pub fn sample_disks(&mut self, volumes: &[Volume]) -> Vec<DiskSample> {
        if let Some(q) = &self.query {
            q.collect();
        }
        let Some(c) = &self.disk else {
            return Vec::new();
        };

        let idle = to_map(c.idle.values());
        let read = to_map(c.read.values());
        let write = to_map(c.write.values());
        let response = c.response.as_ref().map(|r| to_map(r.values())).unwrap_or_default();

        let mut disks: Vec<DiskSample> = idle
            .iter()
            .filter(|(inst, _)| inst.as_str() != "_Total")
            .map(|(inst, idle_pct)| {
                let (index, letters) = parse_physical_disk(inst);
                let vols: Vec<Volume> = volumes
                    .iter()
                    .filter(|v| {
                        letters
                            .iter()
                            .any(|l| v.mount_point.to_uppercase().starts_with(l.as_str()))
                    })
                    .cloned()
                    .collect();
                let kind = vols
                    .first()
                    .map(|v| v.kind.clone())
                    .unwrap_or_else(|| "Unknown".into());
                let name = if letters.is_empty() {
                    format!("Disk {index}")
                } else {
                    format!("Disk {index} ({})", letters.join(" "))
                };
                DiskSample {
                    id: format!("disk{index}"),
                    name,
                    kind,
                    active_percent: (100.0 - idle_pct).clamp(0.0, 100.0),
                    read_bytes_per_sec: read.get(inst).copied().unwrap_or(0.0),
                    write_bytes_per_sec: write.get(inst).copied().unwrap_or(0.0),
                    avg_response_ms: response.get(inst).map(|s| s * 1000.0),
                    volumes: vols,
                }
            })
            .collect();
        disks.sort_by_key(|d| d.id.trim_start_matches("disk").parse::<u32>().unwrap_or(u32::MAX));
        disks
    }

    pub fn sample_gpus(&mut self) -> Vec<GpuSample> {
        let Some(c) = &self.gpu else {
            return Vec::new();
        };

        // luid -> engine type -> summed utilization across processes.
        let mut engines: BTreeMap<String, BTreeMap<String, f64>> = BTreeMap::new();
        for (inst, value) in c.engine.values() {
            if let Some((luid, engtype)) = parse_engine_instance(&inst) {
                *engines.entry(luid).or_default().entry(engtype).or_default() += value;
            }
        }
        let dedicated = sum_by_luid(c.dedicated.as_ref());
        let shared = sum_by_luid(c.shared.as_ref());

        // Prefer the DXGI adapter list; fall back to whatever PDH reports.
        let mut luids: Vec<String> = self.adapters.iter().map(|a| a.luid.clone()).collect();
        if luids.is_empty() {
            luids = engines.keys().cloned().collect();
        }

        luids
            .iter()
            .enumerate()
            .map(|(i, luid)| {
                let adapter = self.adapters.iter().find(|a| &a.luid == luid);
                let mut eng: Vec<(String, f64)> = engines
                    .get(luid)
                    .map(|m| m.iter().map(|(k, v)| (k.clone(), v.min(100.0))).collect())
                    .unwrap_or_default();
                eng.sort_by(|a, b| a.0.cmp(&b.0));
                let usage = eng.iter().map(|(_, v)| *v).fold(0.0, f64::max);
                GpuSample {
                    id: format!("gpu{i}"),
                    name: adapter
                        .map(|a| a.name.clone())
                        .unwrap_or_else(|| format!("GPU {i}")),
                    usage,
                    engines: eng,
                    dedicated_used: dedicated.get(luid).copied().unwrap_or(0.0) as u64,
                    dedicated_total: adapter.map(|a| a.dedicated_memory).unwrap_or(0),
                    shared_used: shared.get(luid).copied().unwrap_or(0.0) as u64,
                    shared_total: adapter.map(|a| a.shared_memory).unwrap_or(0),
                }
            })
            .collect()
    }
}

fn to_map(values: Vec<(String, f64)>) -> BTreeMap<String, f64> {
    values.into_iter().collect()
}

fn sum_by_luid(counter: Option<&pdh::Counter>) -> BTreeMap<String, f64> {
    let mut out = BTreeMap::new();
    if let Some(c) = counter {
        for (inst, v) in c.values() {
            if let Some(luid) = parse_luid(&inst) {
                *out.entry(luid).or_default() += v;
            }
        }
    }
    out
}

/// `"0 C: D:"` -> `("0", ["C:", "D:"])`
fn parse_physical_disk(instance: &str) -> (String, Vec<String>) {
    let mut parts = instance.split_whitespace();
    let index = parts.next().unwrap_or("?").to_string();
    let letters = parts
        .filter(|p| p.ends_with(':'))
        .map(|p| p.to_uppercase())
        .collect();
    (index, letters)
}

/// Extracts `0x00000000_0x0000d1b5` from any instance containing `luid_...`.
fn parse_luid(instance: &str) -> Option<String> {
    let lower = instance.to_lowercase();
    let start = lower.find("luid_")? + "luid_".len();
    let rest = &lower[start..];
    // "0x00000000_0x0000d1b5" is 21 characters.
    let luid = rest.get(..21)?;
    (luid.starts_with("0x") && luid.as_bytes()[10] == b'_').then(|| luid.to_string())
}

/// `pid_1234_luid_0x00000000_0x0000D1B5_phys_0_eng_0_engtype_3D`
/// -> `("0x00000000_0x0000d1b5", "3D")`
fn parse_engine_instance(instance: &str) -> Option<(String, String)> {
    let luid = parse_luid(instance)?;
    let engtype = instance.rsplit_once("engtype_")?.1.to_string();
    Some((luid, if engtype.is_empty() { "Other".into() } else { engtype }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_disk_instance() {
        assert_eq!(
            parse_physical_disk("0 C: D:"),
            ("0".to_string(), vec!["C:".to_string(), "D:".to_string()])
        );
        assert_eq!(parse_physical_disk("1"), ("1".to_string(), vec![]));
    }

    #[test]
    fn parses_engine_instance() {
        assert_eq!(
            parse_engine_instance("pid_1234_luid_0x00000000_0x0000D1B5_phys_0_eng_0_engtype_3D"),
            Some(("0x00000000_0x0000d1b5".into(), "3D".into()))
        );
        assert_eq!(
            parse_engine_instance("pid_8_luid_0x00000000_0x0000D1B5_phys_0_eng_5_engtype_VideoDecode"),
            Some(("0x00000000_0x0000d1b5".into(), "VideoDecode".into()))
        );
        assert_eq!(parse_engine_instance("garbage"), None);
    }

    #[test]
    fn parses_adapter_memory_instance() {
        assert_eq!(
            parse_luid("luid_0x00000000_0x0000D1B5_phys_0"),
            Some(dxgi::format_luid(0, 0xD1B5))
        );
    }
}
