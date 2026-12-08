//! Main window: device list on the left, detailed real-time charts on the right.

use std::sync::mpsc::Receiver;

use eframe::egui::{self, Color32, RichText, Ui};

use crate::capture::{self, Capture, Outcome};
use crate::format;
use crate::history::History;
use crate::metrics::{DiskSample, GpuSample, NetworkSample, Snapshot};
use crate::sampler;
use crate::widgets::{self, chart, colors, device_tile, stat, ChartLine};

#[derive(Clone, PartialEq, Eq)]
enum Selection {
    /// CPU, Memory, GPU and the main network adapter side by side.
    Overview,
    Cpu,
    Memory,
    Disk(String),
    Network(String),
    Gpu(String),
}

pub struct MonitorApp {
    rx: Receiver<Snapshot>,
    latest: Option<Snapshot>,
    history: History,
    selected: Selection,
    show_per_core: bool,
    capture: Capture,
    /// Screen rect of the chart area in the last frame (what gets saved).
    content_rect: egui::Rect,
}

// History keys.
fn k_disk(id: &str, m: &str) -> String {
    format!("disk:{id}:{m}")
}
fn k_net(name: &str, m: &str) -> String {
    format!("net:{name}:{m}")
}
fn k_gpu(id: &str, m: &str) -> String {
    format!("gpu:{id}:{m}")
}

fn gpu_title(g: &GpuSample) -> String {
    format!("GPU {}", g.id.trim_start_matches("gpu"))
}

/// The adapter carrying the most traffic since boot (usually the physical
/// Ethernet / Wi-Fi card, not a virtual switch).
fn primary_network(s: &Snapshot) -> Option<&NetworkSample> {
    s.networks.iter().max_by_key(|n| n.total_rx + n.total_tx)
}

impl MonitorApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        cc.egui_ctx.set_visuals(egui::Visuals::dark());
        Self {
            rx: sampler::spawn(cc.egui_ctx.clone()),
            latest: None,
            history: History::default(),
            selected: Selection::Overview,
            show_per_core: false,
            capture: Capture::default(),
            content_rect: egui::Rect::NOTHING,
        }
    }

    fn ingest(&mut self, s: Snapshot) {
        let h = &mut self.history;
        h.push("cpu", s.cpu.usage);
        for (i, v) in s.cpu.per_core.iter().enumerate() {
            h.push(format!("cpu:core{i}"), *v);
        }
        h.push("mem", s.memory.used_percent());
        let swap_pct = if s.memory.swap_total > 0 {
            s.memory.swap_used as f64 * 100.0 / s.memory.swap_total as f64
        } else {
            0.0
        };
        h.push("swap", swap_pct);

        for d in &s.disks {
            h.push(k_disk(&d.id, "active"), d.active_percent);
            h.push(k_disk(&d.id, "read"), d.read_bytes_per_sec);
            h.push(k_disk(&d.id, "write"), d.write_bytes_per_sec);
        }
        for n in &s.networks {
            h.push(k_net(&n.name, "rx"), n.rx_bytes_per_sec);
            h.push(k_net(&n.name, "tx"), n.tx_bytes_per_sec);
        }
        for g in &s.gpus {
            h.push(k_gpu(&g.id, "usage"), g.usage);
            h.push(k_gpu(&g.id, "dedicated"), g.dedicated_used as f64);
            h.push(k_gpu(&g.id, "shared"), g.shared_used as f64);
            for (eng, v) in &g.engines {
                h.push(k_gpu(&g.id, &format!("eng:{eng}")), *v);
            }
        }
        self.latest = Some(s);
    }

    fn sidebar(&mut self, ui: &mut Ui, s: &Snapshot) {
        let h = &self.history;
        let mut clicked: Option<Selection> = None;

        let overview = ui.add_sized(
            [ui.available_width(), 34.0],
            egui::SelectableLabel::new(
                self.selected == Selection::Overview,
                RichText::new("Overview").size(16.0).strong(),
            ),
        );
        if overview.clicked() {
            clicked = Some(Selection::Overview);
        }
        ui.add_space(4.0);

        let mut tile = |ui: &mut Ui, sel: Selection, title: &str, sub: String, key: &str, max: f64, color: Color32| {
            let r = device_tile(ui, self.selected == sel, title, &sub, h.get(key), max, color);
            if r.clicked() {
                clicked = Some(sel);
            }
        };

        tile(
            ui,
            Selection::Cpu,
            "CPU",
            format!("{}  {}", format::percent(s.cpu.usage), format::mhz(s.cpu.frequency_mhz)),
            "cpu",
            100.0,
            colors::CPU,
        );
        tile(
            ui,
            Selection::Memory,
            "Memory",
            format!(
                "{} / {} ({})",
                format::bytes(s.memory.used as f64),
                format::bytes(s.memory.total as f64),
                format::percent(s.memory.used_percent())
            ),
            "mem",
            100.0,
            colors::MEMORY,
        );
        for g in &s.gpus {
            tile(
                ui,
                Selection::Gpu(g.id.clone()),
                &gpu_title(g),
                format!("{}  {}", format::percent(g.usage), g.name),
                &k_gpu(&g.id, "usage"),
                100.0,
                colors::GPU,
            );
        }
        for d in &s.disks {
            tile(
                ui,
                Selection::Disk(d.id.clone()),
                &d.name,
                format!("{}  {}", format::percent(d.active_percent), d.kind),
                &k_disk(&d.id, "active"),
                100.0,
                colors::DISK,
            );
        }
        for n in &s.networks {
            let rx = k_net(&n.name, "rx");
            let tx = k_net(&n.name, "tx");
            let max = widgets::nice_ceiling(h.max_of(&[&rx, &tx]) * 1.1);
            tile(
                ui,
                Selection::Network(n.name.clone()),
                &n.name,
                format!(
                    "S: {}  R: {}",
                    format::bits_per_sec(n.tx_bytes_per_sec),
                    format::bits_per_sec(n.rx_bytes_per_sec)
                ),
                &rx,
                max,
                colors::NET_RX,
            );
        }
        if let Some(sel) = clicked {
            self.selected = sel;
        }
    }

    /// 2×2 grid: CPU, Memory / GPU, main network adapter.
    fn overview(&mut self, ui: &mut Ui, s: &Snapshot) {
        let h = &self.history;
        let gap = 12.0;
        let cell_h = ((ui.available_height() - gap) / 2.0).max(180.0);
        let mut clicked: Option<Selection> = None;

        let cpu_card = |ui: &mut Ui| {
            overview_card(
                ui,
                cell_h,
                "CPU",
                format::percent(s.cpu.usage),
                format!("{}  ·  {}", s.cpu.brand, format::mhz(s.cpu.frequency_mhz)),
                "ov_cpu",
                &[ChartLine { name: "CPU", data: h.get("cpu"), color: colors::CPU }],
                Some(100.0),
                format::percent,
            )
            .then_some(Selection::Cpu)
        };
        let mem_card = |ui: &mut Ui| {
            let m = &s.memory;
            overview_card(
                ui,
                cell_h,
                "Memory",
                format::percent(m.used_percent()),
                format!(
                    "{} / {} in use  ·  {} available",
                    format::bytes(m.used as f64),
                    format::bytes(m.total as f64),
                    format::bytes(m.available as f64)
                ),
                "ov_mem",
                &[ChartLine { name: "Memory", data: h.get("mem"), color: colors::MEMORY }],
                Some(100.0),
                format::percent,
            )
            .then_some(Selection::Memory)
        };
        let gpu_card = |ui: &mut Ui| match s.gpus.first() {
            Some(g) => {
                let key = k_gpu(&g.id, "usage");
                overview_card(
                    ui,
                    cell_h,
                    &format!("{}  {}", gpu_title(g), g.name),
                    format::percent(g.usage),
                    format!(
                        "VRAM {} / {}",
                        format::bytes(g.dedicated_used as f64),
                        format::bytes(g.dedicated_total as f64)
                    ),
                    "ov_gpu",
                    &[ChartLine { name: "GPU", data: h.get(&key), color: colors::GPU }],
                    Some(100.0),
                    format::percent,
                )
                .then(|| Selection::Gpu(g.id.clone()))
            }
            None => {
                empty_card(ui, cell_h, "GPU", "No GPU detected");
                None
            }
        };
        let net_card = |ui: &mut Ui| match primary_network(s) {
            Some(n) => {
                let (rk, tk) = (k_net(&n.name, "rx"), k_net(&n.name, "tx"));
                overview_card(
                    ui,
                    cell_h,
                    &n.name,
                    format!("R: {}", format::bits_per_sec(n.rx_bytes_per_sec)),
                    format!("S: {}", format::bits_per_sec(n.tx_bytes_per_sec)),
                    "ov_net",
                    &[
                        ChartLine { name: "Receive", data: h.get(&rk), color: colors::NET_RX },
                        ChartLine { name: "Send", data: h.get(&tk), color: colors::NET_TX },
                    ],
                    None,
                    format::bits_per_sec,
                )
                .then(|| Selection::Network(n.name.clone()))
            }
            None => {
                empty_card(ui, cell_h, "Network", "No active network adapter");
                None
            }
        };

        ui.spacing_mut().item_spacing = egui::vec2(gap, gap);
        ui.columns(2, |c| {
            clicked = clicked.take().or(cpu_card(&mut c[0])).or(gpu_card(&mut c[0]));
            clicked = clicked.take().or(mem_card(&mut c[1])).or(net_card(&mut c[1]));
        });

        if let Some(sel) = clicked {
            self.selected = sel;
        }
    }

    fn header(ui: &mut Ui, title: &str, subtitle: &str) {
        ui.horizontal(|ui| {
            ui.heading(RichText::new(title).size(26.0).strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new(subtitle).size(15.0));
            });
        });
        ui.add_space(6.0);
    }

    fn cpu_view(&mut self, ui: &mut Ui, s: &Snapshot) {
        let cpu = &s.cpu;
        Self::header(ui, "CPU", &cpu.brand);

        ui.horizontal(|ui| {
            ui.label(RichText::new("% Utilization (60 s)").weak());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.checkbox(&mut self.show_per_core, "Show logical processors");
            });
        });

        if self.show_per_core && !cpu.per_core.is_empty() {
            let n = cpu.per_core.len();
            let cols = (n as f32).sqrt().ceil().max(1.0) as usize;
            let rows = n.div_ceil(cols);
            let gap = 6.0;
            let width = ui.available_width();
            let cell_w = (width - gap * (cols as f32 - 1.0)) / cols as f32;
            let cell_h = ((300.0 - gap * (rows as f32 - 1.0)) / rows as f32).clamp(28.0, 90.0);
            egui::Grid::new("cores")
                .spacing([gap, gap])
                .show(ui, |ui| {
                    for i in 0..n {
                        let (rect, resp) = ui.allocate_exact_size(
                            egui::vec2(cell_w, cell_h),
                            egui::Sense::hover(),
                        );
                        let key = format!("cpu:core{i}");
                        widgets::paint_sparkline(ui, rect, self.history.get(&key), 100.0, colors::CPU);
                        resp.on_hover_text(format!(
                            "CPU {i}: {}",
                            format::percent(cpu.per_core[i])
                        ));
                        if (i + 1) % cols == 0 {
                            ui.end_row();
                        }
                    }
                });
        } else {
            chart(
                ui,
                "cpu_chart",
                300.0,
                &[ChartLine { name: "CPU", data: self.history.get("cpu"), color: colors::CPU }],
                Some(100.0),
                format::percent,
            );
        }

        ui.add_space(12.0);
        egui::Grid::new("cpu_stats").spacing([36.0, 10.0]).show(ui, |ui| {
            stat(ui, "Utilization", format::percent(cpu.usage));
            stat(ui, "Speed", format::mhz(cpu.frequency_mhz));
            stat(ui, "Processes", cpu.processes.to_string());
            stat(ui, "Up time", format::uptime(cpu.uptime_secs));
            ui.end_row();
            stat(
                ui,
                "Cores",
                cpu.physical_cores.map(|c| c.to_string()).unwrap_or_else(|| "-".into()),
            );
            stat(ui, "Logical processors", cpu.logical_cores.to_string());
            ui.end_row();
        });
    }

    fn memory_view(&self, ui: &mut Ui, s: &Snapshot) {
        let m = &s.memory;
        Self::header(ui, "Memory", &format!("{} total", format::bytes(m.total as f64)));
        ui.label(RichText::new("Memory usage (60 s)").weak());
        chart(
            ui,
            "mem_chart",
            260.0,
            &[ChartLine { name: "Memory", data: self.history.get("mem"), color: colors::MEMORY }],
            Some(100.0),
            format::percent,
        );

        ui.add_space(8.0);
        ui.label(RichText::new("Memory composition").weak());
        let bar = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(egui::vec2(bar, 22.0), egui::Sense::hover());
        let used_w = (m.used_percent() / 100.0) as f32 * rect.width();
        ui.painter().rect_filled(rect, 2.0, ui.visuals().extreme_bg_color);
        ui.painter().rect_filled(
            egui::Rect::from_min_size(rect.min, egui::vec2(used_w, rect.height())),
            2.0,
            colors::MEMORY.gamma_multiply(0.7),
        );

        if m.swap_total > 0 {
            ui.add_space(8.0);
            ui.label(RichText::new("Swap / page file usage (60 s)").weak());
            chart(
                ui,
                "swap_chart",
                110.0,
                &[ChartLine { name: "Swap", data: self.history.get("swap"), color: colors::SWAP }],
                Some(100.0),
                format::percent,
            );
        }

        ui.add_space(12.0);
        egui::Grid::new("mem_stats").spacing([36.0, 10.0]).show(ui, |ui| {
            stat(ui, "In use", format::bytes(m.used as f64));
            stat(ui, "Available", format::bytes(m.available as f64));
            stat(ui, "Total", format::bytes(m.total as f64));
            stat(ui, "Usage", format::percent(m.used_percent()));
            ui.end_row();
            stat(
                ui,
                "Swap used",
                format!(
                    "{} / {}",
                    format::bytes(m.swap_used as f64),
                    format::bytes(m.swap_total as f64)
                ),
            );
            ui.end_row();
        });
    }

    fn disk_view(&self, ui: &mut Ui, d: &DiskSample) {
        Self::header(ui, &d.name, &d.kind);
        ui.label(RichText::new("Active time (60 s)").weak());
        chart(
            ui,
            "disk_active",
            200.0,
            &[ChartLine {
                name: "Active time",
                data: self.history.get(&k_disk(&d.id, "active")),
                color: colors::DISK,
            }],
            Some(100.0),
            format::percent,
        );
        ui.add_space(6.0);
        ui.label(RichText::new("Disk transfer rate (60 s)").weak());
        let (rk, wk) = (k_disk(&d.id, "read"), k_disk(&d.id, "write"));
        chart(
            ui,
            "disk_rate",
            160.0,
            &[
                ChartLine { name: "Read", data: self.history.get(&rk), color: colors::DISK },
                ChartLine { name: "Write", data: self.history.get(&wk), color: colors::DISK_WRITE },
            ],
            None,
            format::bytes_per_sec,
        );

        ui.add_space(12.0);
        egui::Grid::new("disk_stats").spacing([36.0, 10.0]).show(ui, |ui| {
            stat(ui, "Active time", format::percent(d.active_percent));
            stat(
                ui,
                "Average response time",
                d.avg_response_ms
                    .map(|v| format!("{v:.1} ms"))
                    .unwrap_or_else(|| "-".into()),
            );
            stat(ui, "Read speed", format::bytes_per_sec(d.read_bytes_per_sec));
            stat(ui, "Write speed", format::bytes_per_sec(d.write_bytes_per_sec));
            ui.end_row();
            stat(ui, "Capacity", format::bytes(d.capacity() as f64));
            stat(ui, "Type", d.kind.clone());
            ui.end_row();
        });

        if !d.volumes.is_empty() {
            ui.add_space(10.0);
            ui.label(RichText::new("Volumes").weak());
            egui::Grid::new("volumes").striped(true).spacing([24.0, 4.0]).show(ui, |ui| {
                for v in &d.volumes {
                    ui.label(&v.mount_point);
                    ui.label(&v.file_system);
                    ui.label(format!(
                        "{} free of {}",
                        format::bytes(v.available as f64),
                        format::bytes(v.total as f64)
                    ));
                    ui.end_row();
                }
            });
        }
    }

    fn network_view(&self, ui: &mut Ui, n: &NetworkSample) {
        Self::header(ui, &n.name, "Network adapter");
        ui.label(RichText::new("Throughput (60 s)").weak());
        let (rk, tk) = (k_net(&n.name, "rx"), k_net(&n.name, "tx"));
        chart(
            ui,
            "net_chart",
            300.0,
            &[
                ChartLine { name: "Receive", data: self.history.get(&rk), color: colors::NET_RX },
                ChartLine { name: "Send", data: self.history.get(&tk), color: colors::NET_TX },
            ],
            None,
            format::bits_per_sec,
        );

        ui.add_space(12.0);
        egui::Grid::new("net_stats").spacing([36.0, 10.0]).show(ui, |ui| {
            stat(ui, "Send", format::bits_per_sec(n.tx_bytes_per_sec));
            stat(ui, "Receive", format::bits_per_sec(n.rx_bytes_per_sec));
            stat(ui, "Total sent", format::bytes(n.total_tx as f64));
            stat(ui, "Total received", format::bytes(n.total_rx as f64));
            ui.end_row();
            stat(ui, "MAC address", n.mac.clone());
            ui.end_row();
        });
        if !n.addresses.is_empty() {
            ui.add_space(8.0);
            ui.label(RichText::new("IP addresses").weak());
            for a in &n.addresses {
                ui.label(a);
            }
        }
    }

    fn gpu_view(&self, ui: &mut Ui, g: &GpuSample) {
        Self::header(ui, &format!("GPU {}", g.id.trim_start_matches("gpu")), &g.name);
        ui.label(RichText::new("Utilization (60 s)").weak());
        chart(
            ui,
            "gpu_chart",
            200.0,
            &[ChartLine {
                name: "GPU",
                data: self.history.get(&k_gpu(&g.id, "usage")),
                color: colors::GPU,
            }],
            Some(100.0),
            format::percent,
        );

        // Small charts for the busiest engine types (like Task Manager).
        let mut engines: Vec<&(String, f64)> = g.engines.iter().collect();
        engines.sort_by(|a, b| {
            let pri = |n: &str| ["3D", "Copy", "VideoDecode", "VideoEncode"]
                .iter()
                .position(|p| *p == n)
                .unwrap_or(99);
            pri(&a.0).cmp(&pri(&b.0)).then(a.0.cmp(&b.0))
        });
        if !engines.is_empty() {
            ui.add_space(6.0);
            let shown = engines.len().min(4);
            let gap = 8.0;
            let w = (ui.available_width() - gap * (shown as f32 - 1.0)) / shown as f32;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for (name, v) in engines.iter().take(shown).map(|e| (&e.0, e.1)) {
                    ui.vertical(|ui| {
                        ui.set_width(w);
                        ui.label(RichText::new(format!("{name}  {}", format::percent(v))).small());
                        let (rect, _) =
                            ui.allocate_exact_size(egui::vec2(w, 70.0), egui::Sense::hover());
                        let key = k_gpu(&g.id, &format!("eng:{name}"));
                        widgets::paint_sparkline(ui, rect, self.history.get(&key), 100.0, colors::GPU);
                    });
                }
            });
        }

        if g.dedicated_total > 0 {
            ui.add_space(8.0);
            ui.label(RichText::new("Dedicated GPU memory usage (60 s)").weak());
            chart(
                ui,
                "gpu_mem",
                110.0,
                &[ChartLine {
                    name: "Dedicated",
                    data: self.history.get(&k_gpu(&g.id, "dedicated")),
                    color: colors::GPU,
                }],
                Some(g.dedicated_total as f64),
                format::bytes,
            );
        }

        ui.add_space(12.0);
        egui::Grid::new("gpu_stats").spacing([36.0, 10.0]).show(ui, |ui| {
            stat(ui, "Utilization", format::percent(g.usage));
            stat(
                ui,
                "Dedicated GPU memory",
                format!(
                    "{} / {}",
                    format::bytes(g.dedicated_used as f64),
                    format::bytes(g.dedicated_total as f64)
                ),
            );
            stat(
                ui,
                "Shared GPU memory",
                format!(
                    "{} / {}",
                    format::bytes(g.shared_used as f64),
                    format::bytes(g.shared_total as f64)
                ),
            );
            ui.end_row();
        });
    }
}

impl MonitorApp {
    /// "Save chart" button (also Ctrl+S) plus the result of the last save.
    fn capture_controls(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        // bottom_up layout: items are listed bottom first.
        if let Some((outcome, at)) = &self.capture.last {
            if at.elapsed().as_secs() < 8 {
                match outcome {
                    Outcome::Saved(path) => {
                        let name = path.file_name().unwrap_or_default().to_string_lossy();
                        if ui
                            .link(RichText::new(format!("Saved {name}")).small())
                            .on_hover_text(format!("{}\nClick to show in folder", path.display()))
                            .clicked()
                        {
                            capture::reveal(path);
                        }
                    }
                    Outcome::Failed(e) => {
                        ui.label(RichText::new(format!("Save failed: {e}")).small().color(Color32::LIGHT_RED));
                    }
                }
                ctx.request_repaint_after(std::time::Duration::from_secs(1));
            }
        }

        let shortcut = egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::S);
        let pressed = ctx.input_mut(|i| i.consume_shortcut(&shortcut));
        let button = ui
            .add_enabled(
                !self.capture.busy(),
                egui::Button::new(RichText::new("Save chart").size(15.0))
                    .min_size(egui::vec2(ui.available_width(), 32.0)),
            )
            .on_hover_text(format!(
                "Save the charts on screen as PNG (Ctrl+S)\n{}",
                capture::output_dir().display()
            ));
        if (button.clicked() || pressed) && self.content_rect.is_positive() {
            self.capture.request(ctx, self.content_rect);
        }
    }
}

fn card_frame(ui: &Ui) -> egui::Frame {
    egui::Frame::group(ui.style())
        .fill(ui.visuals().faint_bg_color)
        .inner_margin(egui::Margin::same(10))
}

/// One cell of the overview grid. Returns true when "Details" is clicked.
#[allow(clippy::too_many_arguments)]
fn overview_card(
    ui: &mut Ui,
    height: f32,
    title: &str,
    value: String,
    subtitle: String,
    chart_id: &str,
    lines: &[ChartLine<'_>],
    y_max: Option<f64>,
    fmt: fn(f64) -> String,
) -> bool {
    let mut clicked = false;
    card_frame(ui).show(ui, |ui| {
        // Frame margins (2×10) + stroke are outside the content height.
        let inner_h = height - 22.0;
        ui.set_height(inner_h);
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.add(egui::Label::new(RichText::new(title).size(17.0).strong()).truncate());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                clicked = ui.link("Details ›").clicked();
                ui.label(RichText::new(value).size(20.0).strong());
            });
        });
        ui.add(egui::Label::new(RichText::new(subtitle).weak()).truncate());
        ui.add_space(4.0);
        let chart_h = (ui.available_height() - 4.0).max(60.0);
        chart(ui, chart_id, chart_h, lines, y_max, fmt);
    });
    clicked
}

fn empty_card(ui: &mut Ui, height: f32, title: &str, message: &str) {
    card_frame(ui).show(ui, |ui| {
        ui.set_height(height - 22.0);
        ui.set_width(ui.available_width());
        ui.label(RichText::new(title).size(17.0).strong());
        ui.centered_and_justified(|ui| ui.label(RichText::new(message).weak()));
    });
}

impl eframe::App for MonitorApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        while let Ok(s) = self.rx.try_recv() {
            self.ingest(s);
        }
        self.capture.poll(ctx);

        let Some(snapshot) = self.latest.clone() else {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.centered_and_justified(|ui| {
                    ui.spinner();
                    ui.label("Collecting hardware data…");
                });
            });
            return;
        };

        // If the selected device disappeared (e.g. USB NIC unplugged), go back to the overview.
        let exists = match &self.selected {
            Selection::Overview | Selection::Cpu | Selection::Memory => true,
            Selection::Disk(id) => snapshot.disks.iter().any(|d| &d.id == id),
            Selection::Network(n) => snapshot.networks.iter().any(|x| &x.name == n),
            Selection::Gpu(id) => snapshot.gpus.iter().any(|g| &g.id == id),
        };
        if !exists {
            self.selected = Selection::Overview;
        }

        egui::SidePanel::left("devices")
            .resizable(false)
            .exact_width(270.0)
            .show(ctx, |ui| {
                ui.add_space(6.0);
                // Save button pinned to the bottom; the device list fills the rest.
                ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                    ui.add_space(4.0);
                    self.capture_controls(ui, ctx);
                    ui.separator();
                    ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                        egui::ScrollArea::vertical().show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            self.sidebar(ui, &snapshot);
                        });
                    });
                });
            });

        let central = egui::CentralPanel::default().show(ctx, |ui| {
            if self.selected == Selection::Overview {
                // Fills the panel exactly, so no scroll area.
                self.overview(ui, &snapshot);
                return;
            }
            egui::ScrollArea::vertical().show(ui, |ui| match self.selected.clone() {
                Selection::Overview => {}
                Selection::Cpu => self.cpu_view(ui, &snapshot),
                Selection::Memory => self.memory_view(ui, &snapshot),
                Selection::Disk(id) => {
                    if let Some(d) = snapshot.disks.iter().find(|d| d.id == id) {
                        self.disk_view(ui, d);
                    }
                }
                Selection::Network(name) => {
                    if let Some(n) = snapshot.networks.iter().find(|n| n.name == name) {
                        self.network_view(ui, n);
                    }
                }
                Selection::Gpu(id) => {
                    if let Some(g) = snapshot.gpus.iter().find(|g| g.id == id) {
                        self.gpu_view(ui, g);
                    }
                }
            });
        });
        self.content_rect = central.response.rect;
    }
}
