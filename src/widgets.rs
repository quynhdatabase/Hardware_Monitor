//! Reusable drawing helpers: sidebar tiles, sparklines and line charts.

use eframe::egui::{
    self, pos2, vec2, Align2, Color32, CornerRadius, FontId, Rect, Response, Sense, Shape, Stroke,
    Ui,
};
use egui_plot::{Corner, Legend, Line, Plot, PlotPoints};

use crate::history::{Series, HISTORY_LEN};

pub mod colors {
    use eframe::egui::Color32;
    pub const CPU: Color32 = Color32::from_rgb(64, 156, 255);
    pub const MEMORY: Color32 = Color32::from_rgb(190, 110, 255);
    pub const DISK: Color32 = Color32::from_rgb(110, 200, 60);
    pub const DISK_WRITE: Color32 = Color32::from_rgb(230, 200, 60);
    pub const NET_RX: Color32 = Color32::from_rgb(255, 150, 50);
    pub const NET_TX: Color32 = Color32::from_rgb(255, 210, 120);
    pub const GPU: Color32 = Color32::from_rgb(40, 200, 180);
    pub const SWAP: Color32 = Color32::from_rgb(255, 120, 170);
}

fn with_alpha(c: Color32, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
}

/// Draws a small filled sparkline inside `rect`. Data is right-aligned so the
/// newest sample is always on the right edge.
pub fn paint_sparkline(ui: &Ui, rect: Rect, data: Option<&Series>, max: f64, color: Color32) {
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::same(2), ui.visuals().extreme_bg_color);
    painter.rect_stroke(
        rect,
        CornerRadius::same(2),
        Stroke::new(1.0_f32, with_alpha(color, 160)),
        egui::StrokeKind::Inside,
    );

    let Some(data) = data else { return };
    if data.len() < 2 || max <= 0.0 {
        return;
    }
    let step = rect.width() / (HISTORY_LEN - 1) as f32;
    let offset = (HISTORY_LEN - data.len()) as f32 * step;
    let points: Vec<egui::Pos2> = data
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let t = (v / max).clamp(0.0, 1.0) as f32;
            pos2(
                rect.left() + offset + i as f32 * step,
                rect.bottom() - t * (rect.height() - 2.0) - 1.0,
            )
        })
        .collect();

    // Fill as vertical quads (convex) under the line.
    let fill = with_alpha(color, 50);
    for w in points.windows(2) {
        painter.add(Shape::convex_polygon(
            vec![
                w[0],
                w[1],
                pos2(w[1].x, rect.bottom()),
                pos2(w[0].x, rect.bottom()),
            ],
            fill,
            Stroke::NONE,
        ));
    }
    painter.add(Shape::line(points, Stroke::new(1.2_f32, color)));
}

/// A clickable device entry in the sidebar.
pub fn device_tile(
    ui: &mut Ui,
    selected: bool,
    title: &str,
    subtitle: &str,
    data: Option<&Series>,
    max: f64,
    color: Color32,
) -> Response {
    let height = 62.0;
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());

    let visuals = ui.visuals();
    if selected {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(4), visuals.selection.bg_fill.gamma_multiply(0.45));
    } else if response.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(4), visuals.widgets.hovered.weak_bg_fill);
    }

    let spark = Rect::from_min_size(rect.min + vec2(8.0, 9.0), vec2(72.0, height - 18.0));
    paint_sparkline(ui, spark, data, max, color);

    let text_x = spark.right() + 10.0;
    let text_color = visuals.strong_text_color();
    let sub_color = if selected { visuals.text_color() } else { visuals.weak_text_color() };
    // Clip text so long adapter names do not overflow the sidebar.
    let text_rect = Rect::from_min_max(pos2(text_x, rect.top()), rect.max - vec2(8.0, 0.0));
    let painter = ui.painter_at(text_rect);
    painter.text(
        pos2(text_x, rect.top() + 14.0),
        Align2::LEFT_TOP,
        title,
        FontId::proportional(15.0),
        text_color,
    );
    painter.text(
        pos2(text_x, rect.top() + 34.0),
        Align2::LEFT_TOP,
        subtitle,
        FontId::proportional(12.0),
        sub_color,
    );
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(format!("{title}\n{subtitle}"))
}

/// One line on a [`chart`].
pub struct ChartLine<'a> {
    pub name: &'a str,
    pub data: Option<&'a Series>,
    pub color: Color32,
}

/// A 60-second line chart. `y_max = Some(..)` fixes the scale (percentages),
/// `None` auto-scales to the data.
pub fn chart(
    ui: &mut Ui,
    id: &str,
    height: f32,
    lines: &[ChartLine<'_>],
    y_max: Option<f64>,
    fmt: fn(f64) -> String,
) {
    let top = match y_max {
        Some(m) => m,
        None => {
            let data_max = lines
                .iter()
                .filter_map(|l| l.data)
                .flat_map(|d| d.iter().copied())
                .fold(0.0, f64::max);
            nice_ceiling(data_max * 1.1)
        }
    };

    let mut plot = Plot::new(id)
        .height(height)
        .allow_drag(false)
        .allow_zoom(false)
        .allow_scroll(false)
        .allow_boxed_zoom(false)
        .allow_double_click_reset(false)
        .include_x(-((HISTORY_LEN - 1) as f64))
        .include_x(0.0)
        .include_y(0.0)
        .include_y(top)
        .set_margin_fraction(vec2(0.0, 0.0))
        .x_axis_formatter(|mark, _| {
            if mark.value.abs() < 0.5 {
                "now".to_string()
            } else {
                format!("{:.0}s", mark.value)
            }
        })
        .y_axis_formatter(move |mark, _| fmt(mark.value))
        .y_axis_min_width(64.0)
        .label_formatter(move |name, value| {
            if name.is_empty() {
                String::new()
            } else {
                format!("{name}: {}\n{:.0}s", fmt(value.y), value.x)
            }
        });
    if lines.len() > 1 {
        plot = plot.legend(Legend::default().position(Corner::LeftTop));
    }

    let fill = lines.len() == 1;
    plot.show(ui, |p| {
        for l in lines {
            let Some(data) = l.data else { continue };
            let n = data.len() as f64;
            let points: PlotPoints = data
                .iter()
                .enumerate()
                .map(|(i, v)| [i as f64 - (n - 1.0), *v])
                .collect();
            let mut line = Line::new(points).name(l.name).color(l.color).width(1.6_f32);
            if fill {
                line = line.fill(0.0_f32);
            }
            p.line(line);
        }
    });
}

/// Rounds up to 1, 2 or 5 times a power of ten (minimum 1.0).
pub fn nice_ceiling(v: f64) -> f64 {
    if v <= 1.0 {
        return 1.0;
    }
    let mag = 10f64.powf(v.log10().floor());
    for m in [1.0, 2.0, 5.0, 10.0] {
        if v <= m * mag {
            return m * mag;
        }
    }
    10.0 * mag
}

/// Label/value pair in the details grid.
pub fn stat(ui: &mut Ui, label: &str, value: impl Into<String>) {
    ui.vertical(|ui| {
        ui.add(egui::Label::new(egui::RichText::new(label).small().weak()).extend());
        ui.add(egui::Label::new(egui::RichText::new(value.into()).size(17.0).strong()).extend());
    });
}

#[cfg(test)]
mod tests {
    use super::nice_ceiling;

    #[test]
    fn nice_ceiling_rounds_up() {
        assert_eq!(nice_ceiling(0.0), 1.0);
        assert_eq!(nice_ceiling(3.0), 5.0);
        assert_eq!(nice_ceiling(120.0), 200.0);
        assert_eq!(nice_ceiling(1000.0), 1000.0);
    }
}
