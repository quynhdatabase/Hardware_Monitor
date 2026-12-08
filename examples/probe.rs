// Prints a few samples to the console (debug helper, no GUI).
#[path = "../src/metrics.rs"]
mod metrics;
#[path = "../src/platform/mod.rs"]
mod platform;

fn main() {
    let mut c = metrics::Collector::new();
    for _ in 0..3 {
        std::thread::sleep(std::time::Duration::from_secs(1));
        let s = c.sample();
        println!("CPU {:.1}% {} MHz cores={} procs={} | MEM {:.1}%", s.cpu.usage, s.cpu.frequency_mhz, s.cpu.logical_cores, s.cpu.processes, s.memory.used_percent());
        for d in &s.disks { println!("  {} [{}] active={:.1}% r={:.0} w={:.0} resp={:?} cap={}", d.name, d.kind, d.active_percent, d.read_bytes_per_sec, d.write_bytes_per_sec, d.avg_response_ms, d.capacity()); }
        for n in &s.networks { println!("  NET {} rx={:.0} tx={:.0}", n.name, n.rx_bytes_per_sec, n.tx_bytes_per_sec); }
        for g in &s.gpus { println!("  GPU {} {:.1}% ded={}/{} engines={:?}", g.name, g.usage, g.dedicated_used, g.dedicated_total, g.engines); }
    }
}
