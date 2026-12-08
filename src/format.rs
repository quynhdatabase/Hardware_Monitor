//! Human-readable formatting helpers.

/// Bytes using binary units (KB = 1024 B), like Windows Task Manager.
pub fn bytes(b: f64) -> String {
    const UNITS: [&str; 6] = ["B", "KB", "MB", "GB", "TB", "PB"];
    let mut v = b.max(0.0);
    let mut i = 0;
    while v >= 1024.0 && i < UNITS.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{v:.0} {}", UNITS[i])
    } else if v >= 100.0 {
        format!("{v:.0} {}", UNITS[i])
    } else {
        format!("{v:.1} {}", UNITS[i])
    }
}

pub fn bytes_per_sec(b: f64) -> String {
    format!("{}/s", bytes(b))
}

/// Network throughput: input is bytes/s, output in bits/s (decimal units).
pub fn bits_per_sec(bytes_per_s: f64) -> String {
    const UNITS: [&str; 5] = ["bps", "Kbps", "Mbps", "Gbps", "Tbps"];
    let mut v = (bytes_per_s * 8.0).max(0.0);
    let mut i = 0;
    while v >= 1000.0 && i < UNITS.len() - 1 {
        v /= 1000.0;
        i += 1;
    }
    if i == 0 || v >= 100.0 {
        format!("{v:.0} {}", UNITS[i])
    } else {
        format!("{v:.1} {}", UNITS[i])
    }
}

pub fn percent(v: f64) -> String {
    format!("{v:.0}%")
}

pub fn uptime(secs: u64) -> String {
    let d = secs / 86_400;
    let h = (secs % 86_400) / 3600;
    let m = (secs % 3600) / 60;
    let s = secs % 60;
    format!("{d}:{h:02}:{m:02}:{s:02}")
}

pub fn mhz(v: u64) -> String {
    if v >= 1000 {
        format!("{:.2} GHz", v as f64 / 1000.0)
    } else {
        format!("{v} MHz")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_bytes() {
        assert_eq!(bytes(0.0), "0 B");
        assert_eq!(bytes(1536.0), "1.5 KB");
        assert_eq!(bytes(16.0 * 1024.0 * 1024.0 * 1024.0), "16.0 GB");
    }

    #[test]
    fn formats_bits() {
        assert_eq!(bits_per_sec(125.0), "1.0 Kbps");
        assert_eq!(bits_per_sec(12_500_000.0), "100 Mbps");
    }

    #[test]
    fn formats_uptime() {
        assert_eq!(uptime(90_061), "1:01:01:01");
    }
}
