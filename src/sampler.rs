//! Background thread that samples the hardware once per second.

use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use crate::metrics::{Collector, Snapshot};

pub const SAMPLE_INTERVAL: Duration = Duration::from_secs(1);

/// Starts the sampler thread. Every snapshot is sent to the returned
/// receiver and the UI is asked to repaint.
pub fn spawn(ctx: eframe::egui::Context) -> Receiver<Snapshot> {
    let (tx, rx) = mpsc::channel();
    thread::Builder::new()
        .name("hw-sampler".into())
        .spawn(move || {
            // Platform handles (PDH queries, ...) live on this thread only.
            let mut collector = Collector::new();
            let mut next = Instant::now() + SAMPLE_INTERVAL;
            loop {
                let now = Instant::now();
                if next > now {
                    thread::sleep(next - now);
                } else if now - next > SAMPLE_INTERVAL {
                    // We fell far behind (e.g. system sleep): resync.
                    next = now;
                }
                next += SAMPLE_INTERVAL;

                let snapshot = collector.sample();
                if tx.send(snapshot).is_err() {
                    break; // UI closed.
                }
                ctx.request_repaint();
            }
        })
        .expect("failed to spawn sampler thread");
    rx
}
