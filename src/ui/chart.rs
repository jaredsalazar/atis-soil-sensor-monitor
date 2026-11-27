use eframe::egui::{self, Color32, RichText};
use std::time::{Duration, Instant};

use crate::{
    app::{Annotation, ChartRange, ChartValue, Sensor, Threshold},
    ui::theme,
};

pub(super) struct GraphInteraction {
    pub(super) pointer: Option<egui::Pos2>,
    pub(super) right_clicked: bool,
    pub(super) time: Option<Instant>,
}

pub(super) fn draw_trend(
    ui: &mut egui::Ui,
    sensors: &[Sensor],
    value: ChartValue,
    range: ChartRange,
    annotations: &[Annotation],
    thresholds: &[Threshold],
    show_annotation_help: bool,
) -> GraphInteraction {
    let now = Instant::now();
    let window = range.seconds().map(Duration::from_secs);
    let earliest_sample = sensors
        .iter()
        .filter(|sensor| sensor.selected)
        .flat_map(|sensor| sensor.history.iter().map(|sample| sample.at))
        .min();
    let start = window
        .and_then(|duration| now.checked_sub(duration))
        .or(earliest_sample)
        .unwrap_or_else(|| now.checked_sub(Duration::from_secs(120)).unwrap_or(now));
    let span = now
        .saturating_duration_since(start)
        .max(Duration::from_secs(1));
    let series: Vec<(String, Color32, Vec<(f32, f32)>)> = sensors
        .iter()
        .filter(|sensor| sensor.selected)
        .map(|sensor| {
            let all_points: Vec<(f32, f32)> = sensor
                .history
                .iter()
                .filter(|sample| sample.at >= start)
                .map(|sample| {
                    let x = sample.at.saturating_duration_since(start).as_secs_f32()
                        / span.as_secs_f32();
                    let y = match value {
                        ChartValue::Moisture => sample.moisture,
                        ChartValue::Temperature => sample.temperature,
                        ChartValue::Ec => sample.ec as f32,
                    };
                    (x, y)
                })
                .collect();
            let stride = all_points.len().div_ceil(2_000).max(1);
            let mut points: Vec<_> = all_points.iter().step_by(stride).copied().collect();
            if let Some(last) = all_points.last() {
                if points.last() != Some(last) {
                    points.push(*last);
                }
            }
            (sensor.name.clone(), sensor.color, points)
        })
        .filter(|(_, _, points)| points.len() > 1)
        .collect();

    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(ui.available_width().max(320.0), 300.0),
        egui::Sense::click(),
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
    }

    let active_thresholds: Vec<_> = thresholds
        .iter()
        .filter(|threshold| threshold.visible && threshold.measurement == value)
        .collect();
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for (_, _, points) in &series {
        for (_, y) in points {
            min_y = min_y.min(*y);
            max_y = max_y.max(*y);
        }
    }
    for threshold in &active_thresholds {
        min_y = min_y.min(threshold.value);
        max_y = max_y.max(threshold.value);
    }
    if !min_y.is_finite() || !max_y.is_finite() {
        min_y = 0.0;
        max_y = 1.0;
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
    for threshold in &active_thresholds {
        let y = plot.bottom() - ((threshold.value - min_y) / (max_y - min_y)) * plot.height();
        painter.line_segment(
            [egui::pos2(plot.left(), y), egui::pos2(plot.right(), y)],
            egui::Stroke::new(1.5_f32, threshold.color),
        );
        painter.text(
            egui::pos2(plot.right() - 4.0, y - 3.0),
            egui::Align2::RIGHT_BOTTOM,
            format!(
                "{} · {}",
                threshold.label,
                formatted_value(value, threshold.value)
            ),
            egui::FontId::proportional(theme::FONT_SMALL),
            threshold.color,
        );
    }
    for annotation in annotations
        .iter()
        .filter(|annotation| annotation.at >= start)
    {
        let normalized_x =
            annotation.at.saturating_duration_since(start).as_secs_f32() / span.as_secs_f32();
        if (0.0..=1.0).contains(&normalized_x) {
            let graph_x = egui::lerp(plot.left()..=plot.right(), normalized_x);
            painter.line_segment(
                [
                    egui::pos2(graph_x, plot.top()),
                    egui::pos2(graph_x, plot.bottom()),
                ],
                egui::Stroke::new(1.5_f32, annotation.color),
            );
            for (_, sensor_color, points) in &series {
                if let Some((_, reading)) = nearest_point(points, normalized_x) {
                    let y = plot.bottom() - ((reading - min_y) / (max_y - min_y)) * plot.height();
                    let point = egui::pos2(graph_x, y);
                    painter.circle_filled(point, 4.5, *sensor_color);
                    painter.circle_stroke(point, 5.5, egui::Stroke::new(1.5_f32, Color32::WHITE));
                }
            }
        }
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
        ago_label(span),
        egui::FontId::proportional(theme::FONT_SMALL),
        theme::muted_text(),
    );
    painter.text(
        egui::pos2(plot.center().x, plot.bottom() + 4.0),
        egui::Align2::CENTER_TOP,
        ago_label(span / 2),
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
    let scrub_pos = response.hover_pos().filter(|pos| plot.contains(*pos));
    let scrub_x = scrub_pos.map(|pos| ((pos.x - plot.left()) / plot.width()).clamp(0.0, 1.0));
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
    if let Some(x) = scrub_x {
        let cursor_x = egui::lerp(plot.left()..=plot.right(), x);
        painter.line_segment(
            [
                egui::pos2(cursor_x, plot.top()),
                egui::pos2(cursor_x, plot.bottom()),
            ],
            egui::Stroke::new(1.5_f32, theme::deep_green()),
        );
        for (_, color, points) in &series {
            if let Some(point) = nearest_point(points, x) {
                let point_pos = egui::pos2(
                    egui::lerp(plot.left()..=plot.right(), point.0.clamp(0.0, 1.0)),
                    plot.bottom() - ((point.1 - min_y) / (max_y - min_y)) * plot.height(),
                );
                painter.circle_filled(point_pos, 4.0, *color);
                painter.circle_stroke(point_pos, 5.5, egui::Stroke::new(1.5_f32, Color32::WHITE));
            }
        }
    }
    ui.horizontal_wrapped(|ui| {
        for (name, color, _) in &series {
            ui.label(RichText::new(format!("● {name}")).color(*color));
        }
    });
    if show_annotation_help {
        if let Some(pointer) = scrub_pos {
            let help_rect = egui::Rect::from_min_size(
                pointer + egui::vec2(12.0, 12.0),
                egui::vec2(155.0, 26.0),
            );
            painter.rect_filled(help_rect, theme::CORNER_RADIUS, Color32::WHITE);
            painter.text(
                help_rect.center(),
                egui::Align2::CENTER_CENTER,
                "Right Click to annotate",
                egui::FontId::proportional(theme::FONT_SMALL),
                theme::deep_green(),
            );
        }
    }
    if let (Some(pointer), Some(x)) = (scrub_pos, scrub_x) {
        let nearby_annotations: Vec<_> = annotations
            .iter()
            .filter(|annotation| annotation.at >= start && annotation.at <= now)
            .filter(|annotation| {
                let annotation_x = annotation.at.saturating_duration_since(start).as_secs_f32()
                    / span.as_secs_f32();
                (annotation_x - x).abs() * plot.width() <= 12.0
            })
            .collect();
        let tip_width = 220.0;
        let tip_height =
            (32.0 + series.len() as f32 * 22.0 + nearby_annotations.len() as f32 * 36.0)
                .min(rect.height() - 12.0);
        let tip_x = if pointer.x + tip_width + 12.0 <= rect.right() {
            pointer.x + 10.0
        } else {
            pointer.x - tip_width - 10.0
        }
        .clamp(
            rect.left() + 4.0,
            (rect.right() - tip_width - 4.0).max(rect.left() + 4.0),
        );
        let tip_y = if pointer.y + tip_height + 12.0 <= rect.bottom() {
            pointer.y + 10.0
        } else {
            pointer.y - tip_height - 10.0
        }
        .clamp(
            rect.top() + 4.0,
            (rect.bottom() - tip_height - 4.0).max(rect.top() + 4.0),
        );
        let age = Duration::from_secs_f32(span.as_secs_f32() * (1.0 - x));
        egui::Area::new(egui::Id::new("trend_scrub_readout"))
            .order(egui::Order::Foreground)
            .fixed_pos(egui::pos2(tip_x, tip_y))
            .interactable(false)
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_width(tip_width);
                    ui.strong(format!("{} ago", ago_label(age)));
                    egui::ScrollArea::vertical()
                        .max_height((rect.height() - 24.0).max(80.0))
                        .show(ui, |ui| {
                            for (name, color, points) in &series {
                                if let Some((_, reading_value)) = nearest_point(points, x) {
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new("●").color(*color));
                                        ui.label(name);
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                let reading = match value {
                                                    ChartValue::Ec => {
                                                        format!("{reading_value:.0} µS/cm")
                                                    }
                                                    ChartValue::Moisture => {
                                                        format!("{reading_value:.1} %")
                                                    }
                                                    ChartValue::Temperature => {
                                                        format!("{reading_value:.1} °C")
                                                    }
                                                };
                                                ui.strong(reading);
                                            },
                                        );
                                    });
                                }
                            }
                            if !nearby_annotations.is_empty() {
                                ui.separator();
                                for annotation in &nearby_annotations {
                                    ui.label(
                                        RichText::new(format!(
                                            "{}: {}",
                                            annotation.category, annotation.note
                                        ))
                                        .color(annotation.color),
                                    );
                                }
                            }
                        });
                });
            });
    }
    GraphInteraction {
        pointer: scrub_pos,
        right_clicked: response.secondary_clicked(),
        time: scrub_x.map(|x| start + Duration::from_secs_f32(span.as_secs_f32() * x)),
    }
}

fn nearest_point(points: &[(f32, f32)], target_x: f32) -> Option<(f32, f32)> {
    points.iter().copied().min_by(|left, right| {
        (left.0 - target_x)
            .abs()
            .total_cmp(&(right.0 - target_x).abs())
    })
}

fn formatted_value(value: ChartValue, reading: f32) -> String {
    match value {
        ChartValue::Moisture => format!("{reading:.1} %"),
        ChartValue::Temperature => format!("{reading:.1} °C"),
        ChartValue::Ec => format!("{reading:.0} µS/cm"),
    }
}

fn ago_label(duration: Duration) -> String {
    let seconds = duration.as_secs();
    if seconds >= 3_600 {
        format!("{} hr ago", (seconds + 1_800) / 3_600)
    } else if seconds >= 60 {
        format!("{} min ago", (seconds + 30) / 60)
    } else {
        format!("{seconds} sec ago")
    }
}
