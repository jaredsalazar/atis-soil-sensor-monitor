use eframe::egui::{self, Color32, RichText};
use std::time::{Duration, Instant};

use crate::{
    app::{ChartValue, Sensor},
    ui::theme,
};

pub(super) fn draw_trend(ui: &mut egui::Ui, sensors: &[Sensor], value: ChartValue) {
    let now = Instant::now();
    let window = Duration::from_secs(120);
    let start = now.checked_sub(window).unwrap_or(now);
    let series: Vec<(String, Color32, Vec<(f32, f32)>)> = sensors
        .iter()
        .filter(|sensor| sensor.selected)
        .map(|sensor| {
            let points: Vec<(f32, f32)> = sensor
                .history
                .iter()
                .filter(|sample| sample.at >= start)
                .map(|sample| {
                    let x = sample.at.saturating_duration_since(start).as_secs_f32()
                        / window.as_secs_f32();
                    let y = match value {
                        ChartValue::Moisture => sample.moisture,
                        ChartValue::Temperature => sample.temperature,
                        ChartValue::Ec => sample.ec as f32,
                    };
                    (x, y)
                })
                .collect();
            (sensor.name.clone(), sensor.color, points)
        })
        .filter(|(_, _, points)| points.len() > 1)
        .collect();

    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width().max(320.0), 300.0),
        egui::Sense::hover(),
    );
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, theme::CORNER_RADIUS, theme::surface_subtle());
    if series.is_empty() {
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            "Waiting for enough readings to draw a trend…",
            egui::FontId::proportional(theme::FONT_BODY),
            theme::muted_text(),
        );
        return;
    }

    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for (_, _, points) in &series {
        for (_, y) in points {
            min_y = min_y.min(*y);
            max_y = max_y.max(*y);
        }
    }
    if (max_y - min_y).abs() < f32::EPSILON {
        min_y -= 0.5;
        max_y += 0.5;
    }
    let plot = rect.shrink2(egui::vec2(48.0, 18.0));
    for index in 0..=4 {
        let y = egui::lerp(plot.top()..=plot.bottom(), index as f32 / 4.0);
        painter.line_segment(
            [egui::pos2(plot.left(), y), egui::pos2(plot.right(), y)],
            egui::Stroke::new(1.0_f32, theme::border()),
        );
    }
    painter.text(
        egui::pos2(rect.left() + 5.0, plot.top()),
        egui::Align2::LEFT_TOP,
        format!("{max_y:.1}"),
        egui::FontId::proportional(theme::FONT_SMALL),
        theme::muted_text(),
    );
    painter.text(
        egui::pos2(rect.left() + 5.0, plot.bottom()),
        egui::Align2::LEFT_BOTTOM,
        format!("{min_y:.1}"),
        egui::FontId::proportional(theme::FONT_SMALL),
        theme::muted_text(),
    );
    painter.text(
        egui::pos2(plot.left(), plot.bottom() + 4.0),
        egui::Align2::LEFT_TOP,
        "2 min ago",
        egui::FontId::proportional(theme::FONT_SMALL),
        theme::muted_text(),
    );
    painter.text(
        egui::pos2(plot.center().x, plot.bottom() + 4.0),
        egui::Align2::CENTER_TOP,
        "1 min ago",
        egui::FontId::proportional(theme::FONT_SMALL),
        theme::muted_text(),
    );
    painter.text(
        egui::pos2(plot.right(), plot.bottom() + 4.0),
        egui::Align2::RIGHT_TOP,
        "Now",
        egui::FontId::proportional(theme::FONT_SMALL),
        theme::muted_text(),
    );
    for (_, color, points) in &series {
        for pair in points.windows(2) {
            let (x1, y1) = pair[0];
            let (x2, y2) = pair[1];
            let to_pos = |x: f32, y: f32| {
                egui::pos2(
                    egui::lerp(plot.left()..=plot.right(), x.clamp(0.0, 1.0)),
                    plot.bottom() - ((y - min_y) / (max_y - min_y)) * plot.height(),
                )
            };
            painter.line_segment(
                [to_pos(x1, y1), to_pos(x2, y2)],
                egui::Stroke::new(2.0_f32, *color),
            );
        }
    }
    ui.horizontal_wrapped(|ui| {
        for (name, color, _) in &series {
            ui.label(RichText::new(format!("● {name}")).color(*color));
        }
    });
}
