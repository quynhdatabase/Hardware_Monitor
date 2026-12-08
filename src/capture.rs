//! Saves the chart area of the window to `hw_cap_YYYYMMDD_HHMMSS.png`.
//!
//! PNG with fast deflate: lossless (sharp chart lines, no JPEG artifacts),
//! small for flat UI graphics, and encoded in a few milliseconds. Encoding
//! runs on a background thread so the UI never stalls.

use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::Instant;

use eframe::egui::{self, ColorImage, Rect};

/// Result of one save, reported back to the UI.
pub enum Outcome {
    Saved(PathBuf),
    Failed(String),
}

pub struct Capture {
    /// Screen area to keep when the screenshot arrives.
    pending: Option<Rect>,
    tx: Sender<Outcome>,
    rx: Receiver<Outcome>,
    /// Last outcome and when it arrived (for the status line).
    pub last: Option<(Outcome, Instant)>,
}

impl Default for Capture {
    fn default() -> Self {
        let (tx, rx) = channel();
        Self { pending: None, tx, rx, last: None }
    }
}

impl Capture {
    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }

    /// Asks egui for a screenshot of the next frame; `area` is cropped from it.
    pub fn request(&mut self, ctx: &egui::Context, area: Rect) {
        if self.pending.is_none() {
            self.pending = Some(area);
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
        }
    }

    /// Call once per frame: picks up the screenshot and finished saves.
    pub fn poll(&mut self, ctx: &egui::Context) {
        if let Some(area) = self.pending {
            let shot = ctx.input(|i| {
                i.raw.events.iter().find_map(|e| match e {
                    egui::Event::Screenshot { image, .. } => Some(image.clone()),
                    _ => None,
                })
            });
            if let Some(image) = shot {
                self.pending = None;
                let ppp = ctx.pixels_per_point();
                let tx = self.tx.clone();
                let ctx = ctx.clone();
                std::thread::spawn(move || {
                    let outcome = match save(&image, area, ppp) {
                        Ok(p) => Outcome::Saved(p),
                        Err(e) => Outcome::Failed(e),
                    };
                    let _ = tx.send(outcome);
                    ctx.request_repaint();
                });
            }
        }
        while let Ok(o) = self.rx.try_recv() {
            self.last = Some((o, Instant::now()));
        }
    }
}

fn save(image: &Arc<ColorImage>, area: Rect, ppp: f32) -> Result<PathBuf, String> {
    let img = image.region(&area, Some(ppp));
    let [w, h] = img.size;
    if w == 0 || h == 0 {
        return Err("empty capture area".into());
    }
    let rgb: Vec<u8> = img.pixels.iter().flat_map(|c| [c.r(), c.g(), c.b()]).collect();

    let dir = output_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let path = unique_path(&dir, &file_stem(chrono::Local::now()));

    let file = File::create(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut enc = png::Encoder::new(BufWriter::new(file), w as u32, h as u32);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    enc.set_compression(png::Compression::Fast);
    let mut writer = enc.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(&rgb).map_err(|e| e.to_string())?;
    writer.finish().map_err(|e| e.to_string())?;
    Ok(path)
}

/// `hw_cap_YYYYMMDD_HHMMSS`
pub fn file_stem<Tz: chrono::TimeZone>(t: chrono::DateTime<Tz>) -> String
where
    Tz::Offset: std::fmt::Display,
{
    format!("hw_cap_{}", t.format("%Y%m%d_%H%M%S"))
}

/// Adds `_2`, `_3`… when several captures happen within the same second.
fn unique_path(dir: &Path, stem: &str) -> PathBuf {
    let mut path = dir.join(format!("{stem}.png"));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{stem}_{n}.png"));
        n += 1;
    }
    path
}

/// `<Pictures>/Hardware Monitor`, falling back to the current directory.
pub fn output_dir() -> PathBuf {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
    match home {
        Some(h) => PathBuf::from(h).join("Pictures").join("Hardware Monitor"),
        None => PathBuf::from("."),
    }
}

/// Opens the file manager with the saved file selected (Windows) or its folder.
pub fn reveal(path: &Path) {
    #[cfg(windows)]
    let _ = std::process::Command::new("explorer")
        .arg(format!("/select,{}", path.display()))
        .spawn();
    #[cfg(not(windows))]
    if let Some(dir) = path.parent() {
        let _ = std::process::Command::new("xdg-open").arg(dir).spawn();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn file_name_format() {
        let t = chrono::Utc.with_ymd_and_hms(2026, 12, 9, 7, 5, 3).unwrap();
        assert_eq!(file_stem(t), "hw_cap_20261209_070503");
    }
}
